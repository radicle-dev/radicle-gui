//! radicle-job's index of jobs by commit, kept in `jobs.db` in the COBs
//! directory of the profile, so that it outlives restarts and every httpd of
//! the profile shares it. When the index can't be used, httpd reads the root
//! of every job instead.

use std::collections::{BTreeMap, HashMap};
use std::ffi::c_int;
use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use radicle::git::Oid;
use radicle::identity::RepoId;
use radicle_job::index::JobIndex;
use radicle_job::JobId;
use sqlite as sql;
use sqlite::ffi;
use tokio::sync::OwnedMutexGuard;

use crate::api::error::Error;

/// An error of the job index database.
#[derive(Debug, thiserror::Error)]
pub enum JobDbError {
    /// The database failed.
    #[error("job index database: {0}")]
    Database(sql::Error),
    /// SQLite reports that the database file is corrupt. Deleting the file
    /// loses nothing, since everything in it is read from Git again.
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
    /// the index waits. Retrying the request can succeed.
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
    /// The `sha` of a row is the commit that the root change of its job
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
        // Changing the journal mode fails at once on a locked database,
        // whatever the busy timeout, so these statements are retried until
        // the timeout runs out. The busy timeout covers what follows.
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

/// The repositories whose job index this process has filled, with a lock
/// per repository that a lookup holds while it fills the index. Concurrent
/// first lookups of a repository thus read every job root once, not once
/// each.
#[derive(Default)]
pub struct JobFills(Arc<Mutex<HashMap<RepoId, Arc<Fill>>>>);

#[derive(Default)]
struct Fill {
    filled: AtomicBool,
    lock: Arc<tokio::sync::Mutex<()>>,
}

/// A permit to look up the jobs of a repository, see [`JobFills::permit`].
///
/// Dropping a permit whose index is not filled removes the entry of the
/// repository, so that requests for repositories that don't exist or aren't
/// public leave nothing behind, even when their client disconnects.
pub struct FillPermit {
    rid: RepoId,
    fills: Arc<Mutex<HashMap<RepoId, Arc<Fill>>>>,
    fill: Arc<Fill>,
    _guard: Option<OwnedMutexGuard<()>>,
}

impl Drop for FillPermit {
    fn drop(&mut self) {
        if self.fill.filled.load(Ordering::Acquire) {
            return;
        }
        let mut fills = self.fills.lock().unwrap_or_else(PoisonError::into_inner);
        if fills
            .get(&self.rid)
            .is_some_and(|fill| Arc::ptr_eq(fill, &self.fill))
        {
            fills.remove(&self.rid);
        }
    }
}

impl FillPermit {
    /// Marks the job index of the repository as filled, so that later
    /// lookups do not wait.
    pub fn filled(&self) {
        self.fill.filled.store(true, Ordering::Release);
    }
}

impl JobFills {
    /// How long a lookup waits for another to fill the index before it
    /// fails.
    const TIMEOUT: Duration = Duration::from_secs(10);

    /// Wait until no other lookup is filling the index of `rid`, or fail with
    /// [`Error::Busy`] after [`JobFills::TIMEOUT`]. Once the index is filled,
    /// lookups do not wait.
    #[allow(clippy::result_large_err)]
    pub async fn permit(&self, rid: RepoId) -> Result<FillPermit, Error> {
        let fill = self
            .0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .entry(rid)
            .or_default()
            .clone();
        if fill.filled.load(Ordering::Acquire) {
            return Ok(FillPermit {
                rid,
                fills: self.0.clone(),
                fill,
                _guard: None,
            });
        }
        let guard = tokio::time::timeout(Self::TIMEOUT, fill.lock.clone().lock_owned())
            .await
            .map_err(|_| Error::Busy)?;
        let guard = (!fill.filled.load(Ordering::Acquire)).then_some(guard);

        Ok(FillPermit {
            rid,
            fills: self.0.clone(),
            fill,
            _guard: guard,
        })
    }

    /// Whether the index of `rid` is filled, or `None` if `rid` has no entry.
    #[cfg(test)]
    pub fn is_filled(&self, rid: RepoId) -> Option<bool> {
        let fills = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        fills
            .get(&rid)
            .map(|fill| fill.filled.load(Ordering::Acquire))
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
    use std::sync::Arc;
    use std::time::Duration;

    use radicle_job::index::JobIndex as _;

    use super::{JobDb, JobDbError, JobFills};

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

    #[tokio::test]
    async fn one_lookup_fills_the_index_while_the_others_wait() {
        let fills = Arc::new(JobFills::default());
        let rid = RID.parse().unwrap();
        let waits = |fills: Arc<JobFills>| async move {
            tokio::time::timeout(Duration::from_millis(50), fills.permit(rid))
                .await
                .is_err()
        };

        let first = fills.permit(rid).await.unwrap();
        assert!(waits(fills.clone()).await);

        // A lookup that fails to fill the index leaves no entry behind.
        drop(first);
        assert_eq!(fills.is_filled(rid), None);

        let first = fills.permit(rid).await.unwrap();
        first.filled();
        let _second = fills.permit(rid).await.unwrap();
        drop(first);
        assert_eq!(fills.is_filled(rid), Some(true));
        assert!(!waits(fills.clone()).await);
    }

    #[tokio::test]
    async fn a_failed_lookup_keeps_the_entry_of_a_later_one() {
        let fills = Arc::new(JobFills::default());
        let rid = RID.parse().unwrap();

        let first = fills.permit(rid).await.unwrap();
        let waiter = tokio::spawn({
            let fills = fills.clone();
            async move { fills.permit(rid).await.unwrap() }
        });
        tokio::time::sleep(Duration::from_millis(50)).await;
        drop(first);
        let second = waiter.await.unwrap();

        // `second` holds the lock of the removed entry, `third` a new one.
        let third = fills.permit(rid).await.unwrap();
        drop(second);
        assert_eq!(fills.is_filled(rid), Some(false));
        third.filled();
        assert_eq!(fills.is_filled(rid), Some(true));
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
