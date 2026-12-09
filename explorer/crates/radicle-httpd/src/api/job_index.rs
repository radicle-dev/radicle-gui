//! radicle-job's index of jobs by commit, kept in `jobs.db` in the COBs
//! directory of the profile, so that it outlives restarts and is shared by
//! every httpd of the profile. Without it, httpd looks up jobs as
//! radicle-job does with no index.

use std::collections::BTreeMap;
use std::ffi::c_int;
use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::thread;
use std::time::{Duration, Instant};

use radicle::git::Oid;
use radicle::identity::RepoId;
use radicle_job::index::JobIndex;
use radicle_job::JobId;
use sqlite as sql;
use sqlite::ffi;

/// An error of the job index database.
#[derive(Debug, thiserror::Error)]
pub enum JobDbError {
    /// The database failed.
    #[error("job index database: {0}")]
    Database(sql::Error),
    /// SQLite reports that the database file is corrupt. The file holds
    /// nothing that is not read from Git again.
    #[error(
        "job index '{}' is corrupt: {err}; delete the file, it is rebuilt on the next request",
        path.display()
    )]
    Corrupt { path: PathBuf, err: sql::Error },
    /// The database was written by a newer httpd.
    #[error("job index has schema version {found}, but version {supported} is the newest known")]
    Newer { found: i64, supported: i64 },
}

impl From<sql::Error> for JobDbError {
    fn from(err: sql::Error) -> Self {
        Self::Database(err)
    }
}

impl JobDbError {
    /// Whether other connections held the database locked for longer than
    /// the index waits. The same request can succeed later.
    pub fn is_busy(&self) -> bool {
        self.is_code(&[ffi::SQLITE_BUSY])
    }

    /// Whether the primary result code of a database error is one of `codes`.
    fn is_code(&self, codes: &[c_int]) -> bool {
        match self {
            Self::Database(err) => err
                .code
                .is_some_and(|code| codes.contains(&((code & 0xff) as c_int))),
            _ => false,
        }
    }
}

/// A connection to `jobs.db`.
///
/// Opening an up-to-date database takes no write lock, so a connection can be
/// opened for every request.
pub struct JobDb {
    db: sql::Connection,
    path: PathBuf,
}

impl JobDb {
    const FILE: &'static str = "jobs.db";

    /// How long each step waits for the locks of other connections.
    const TIMEOUT: Duration = Duration::from_secs(6);

    /// The statements that take the schema from one version to the next.
    ///
    /// The `sha` of a row is the commit that the root change of the job
    /// requests.
    const MIGRATIONS: &'static [&'static str] = &["CREATE TABLE jobs (
            repo TEXT NOT NULL,
            id TEXT NOT NULL,
            sha TEXT NOT NULL,
            PRIMARY KEY (repo, id)
        ) STRICT, WITHOUT ROWID;"];

    /// Opens the index in `cobs`, the COBs directory of a profile, creating
    /// and migrating it as needed.
    pub fn open(cobs: impl AsRef<Path>) -> Result<Self, JobDbError> {
        let path = cobs.as_ref().join(Self::FILE);
        let db = sql::Connection::open(&path).map_err(|err| corrupt(&path, err.into()))?;
        let mut index = Self { db, path };
        index.prepare().map_err(|err| corrupt(&index.path, err))?;

        Ok(index)
    }

    fn prepare(&mut self) -> Result<(), JobDbError> {
        // Without a busy timeout, a locked database fails a statement at
        // once. Changing the journal mode does so whatever the timeout, so
        // the statements are tried again until the timeout instead, and the
        // busy timeout is set for what follows them.
        let deadline = Instant::now() + Self::TIMEOUT;
        loop {
            match self.configure() {
                Err(err) if err.is_busy() && Instant::now() < deadline => {
                    thread::sleep(Duration::from_millis(10));
                }
                result => break result?,
            }
        }
        self.db
            .set_busy_timeout(Self::TIMEOUT.as_millis() as usize)?;

        Ok(())
    }

    fn configure(&self) -> Result<(), JobDbError> {
        // The setting is that of the connection, not of the database.
        self.db.execute("PRAGMA synchronous = NORMAL")?;
        self.migrate()
    }

    /// Migrates the schema to the newest version.
    fn migrate(&self) -> Result<(), JobDbError> {
        let newest = Self::MIGRATIONS.len() as i64;
        // A negative version is not one that httpd has written.
        let pending = |version: i64| match version.max(0) {
            found if found > newest => Err(JobDbError::Newer {
                found,
                supported: newest,
            }),
            version => Ok(version as usize),
        };
        if pending(self.user_version()?)? == Self::MIGRATIONS.len() {
            return Ok(());
        }
        // The journal mode is stored in the database.
        self.db.execute("PRAGMA journal_mode = WAL")?;
        transaction(&self.db, |db| {
            // Another connection may have migrated since the check above.
            for version in pending(self.user_version()?)?..Self::MIGRATIONS.len() {
                db.execute(Self::MIGRATIONS[version])?;
                db.execute(format!("PRAGMA user_version = {}", version + 1))?;
            }
            Ok(())
        })
    }

    fn user_version(&self) -> Result<i64, JobDbError> {
        let mut stmt = self.db.prepare("PRAGMA user_version")?;
        stmt.next()?;

        Ok(stmt.read::<i64, _>(0)?)
    }

    /// The commit of every indexed job of `repo`.
    fn rows(&self, repo: RepoId) -> Result<BTreeMap<JobId, Oid>, JobDbError> {
        let repo = repo.to_string();
        let mut stmt = self
            .db
            .prepare("SELECT id, sha FROM jobs WHERE repo = ?1")?;
        stmt.bind((1, repo.as_str()))?;
        let mut commits = BTreeMap::new();
        for row in stmt.into_iter() {
            let row = row?;
            let (id, sha) = (
                row.try_read::<&str, _>("id")?,
                row.try_read::<&str, _>("sha")?,
            );
            match (JobId::from_str(id), Oid::from_str(sha)) {
                (Ok(id), Ok(sha)) => {
                    commits.insert(id, sha);
                }
                _ => tracing::debug!(
                    "Ignoring the invalid row of job '{id}' with commit '{sha}' in '{repo}'"
                ),
            }
        }

        Ok(commits)
    }

    fn write(
        &self,
        repo: RepoId,
        new: &BTreeMap<JobId, Oid>,
        gone: &[JobId],
    ) -> Result<(), JobDbError> {
        let repo = repo.to_string();
        transaction(&self.db, |db| {
            let mut insert =
                db.prepare("INSERT OR IGNORE INTO jobs (repo, id, sha) VALUES (?1, ?2, ?3)")?;
            for (id, commit) in new {
                insert.reset()?;
                insert.bind((1, repo.as_str()))?;
                insert.bind((2, id.to_string().as_str()))?;
                insert.bind((3, commit.to_string().as_str()))?;
                insert.next()?;
            }
            let mut delete = db.prepare("DELETE FROM jobs WHERE repo = ?1 AND id = ?2")?;
            for id in gone {
                delete.reset()?;
                delete.bind((1, repo.as_str()))?;
                delete.bind((2, id.to_string().as_str()))?;
                delete.next()?;
            }
            Ok(())
        })
    }
}

impl JobIndex for JobDb {
    type IndexError = JobDbError;

    fn commits(&mut self, repo: RepoId) -> Result<BTreeMap<JobId, Oid>, Self::IndexError> {
        self.rows(repo).map_err(|err| corrupt(&self.path, err))
    }

    /// Writes the rows of `new` and removes those of `gone`, in one
    /// transaction.
    fn update(
        &mut self,
        repo: RepoId,
        new: &BTreeMap<JobId, Oid>,
        gone: &[JobId],
    ) -> Result<(), Self::IndexError> {
        self.write(repo, new, gone)
            .map_err(|err| corrupt(&self.path, err))
    }
}

/// Turns the error of a corrupt database into [`JobDbError::Corrupt`].
fn corrupt(path: &Path, err: JobDbError) -> JobDbError {
    if err.is_code(&[ffi::SQLITE_CORRUPT, ffi::SQLITE_NOTADB]) {
        if let JobDbError::Database(err) = err {
            return JobDbError::Corrupt {
                path: path.to_path_buf(),
                err,
            };
        }
    }
    err
}

/// Runs `f` in a write transaction, taking the write lock up front so that
/// two connections cannot deadlock upgrading theirs.
fn transaction<T>(
    db: &sql::Connection,
    f: impl FnOnce(&sql::Connection) -> Result<T, JobDbError>,
) -> Result<T, JobDbError> {
    db.execute("BEGIN IMMEDIATE")?;
    let result = f(db).and_then(|value| {
        db.execute("COMMIT")?;
        Ok(value)
    });
    if result.is_err() {
        let _ = db.execute("ROLLBACK");
    }

    result
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use radicle_job::index::JobIndex as _;

    use super::{JobDb, JobDbError};

    const RID: &str = "rad:z42hL2jL4XNk6K8oHQaSWfMgCL7ji";

    #[test]
    fn open_does_not_wait_for_a_writer() {
        let tmp = tempfile::tempdir().unwrap();
        let writer = JobDb::open(tmp.path()).unwrap();
        writer.db.execute("BEGIN IMMEDIATE").unwrap();

        let mut reader = JobDb::open(tmp.path()).unwrap();
        assert!(reader.commits(RID.parse().unwrap()).unwrap().is_empty());
    }

    #[test]
    fn concurrent_first_opens_succeed() {
        for _ in 0..50 {
            let tmp = tempfile::tempdir().unwrap();
            std::thread::scope(|scope| {
                let opens = (0..4)
                    .map(|_| scope.spawn(|| JobDb::open(tmp.path()).map(drop)))
                    .collect::<Vec<_>>();
                for open in opens {
                    open.join().unwrap().unwrap();
                }
            });
        }
    }

    #[test]
    fn rejects_a_newer_schema() {
        let tmp = tempfile::tempdir().unwrap();
        let index = JobDb::open(tmp.path()).unwrap();
        index.db.execute("PRAGMA user_version = 99").unwrap();

        assert!(matches!(
            JobDb::open(tmp.path()),
            Err(JobDbError::Newer { found: 99, .. })
        ));
    }

    #[test]
    fn reports_a_corrupt_database() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join(JobDb::FILE);
        std::fs::write(&file, [0xff; 8192]).unwrap();

        assert!(matches!(
            JobDb::open(tmp.path()),
            Err(JobDbError::Corrupt { path, .. }) if path == file
        ));
    }
}
