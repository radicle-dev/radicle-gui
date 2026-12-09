use std::collections::BTreeMap;
use std::convert::Infallible;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};

use radicle::cob::store::access::ReadOnly;
use radicle::git::Oid;
use radicle::identity;
use radicle::storage::ReadStorage;
use radicle::storage::git::Repository;
use radicle_job::index::JobIndex;
use radicle_job::{JobId, Jobs as JobsStore};

use crate::cobs::job;
use crate::error::Error;
use crate::traits::Profile;

/// radicle-job's index of jobs by commit: the commit of every job, by
/// repository. Kept in memory for the life of the app; the first lookup on a
/// repository fills it.
///
/// A row depends only on the root change of a job, whose hash is the job id,
/// so one index serves every profile of the process.
static INDEX: Mutex<BTreeMap<identity::RepoId, BTreeMap<JobId, Oid>>> = Mutex::new(BTreeMap::new());

/// The [`JobIndex`] in [`INDEX`]. Each call holds the lock only while it
/// runs, so a lookup does not wait while another reads job roots.
struct MemoryIndex;

impl JobIndex for MemoryIndex {
    type IndexError = Infallible;

    fn commits(
        &mut self,
        repo: identity::RepoId,
    ) -> Result<BTreeMap<JobId, Oid>, Self::IndexError> {
        let index = INDEX.lock().unwrap_or_else(PoisonError::into_inner);
        Ok(index.get(&repo).cloned().unwrap_or_default())
    }

    fn update(
        &mut self,
        repo: identity::RepoId,
        new: &BTreeMap<JobId, Oid>,
        gone: &[JobId],
    ) -> Result<(), Self::IndexError> {
        let mut index = INDEX.lock().unwrap_or_else(PoisonError::into_inner);
        let commits = index.entry(repo).or_default();
        commits.extend(new);
        for id in gone {
            commits.remove(id);
        }
        Ok(())
    }
}

/// The repositories of the latest job lookups, by storage, most recent last.
/// They stay open because a new handle loads the object database on its
/// first read, which takes 20 to 60 ms.
static REPOSITORIES: Mutex<Vec<(PathBuf, identity::RepoId, Shared)>> = Mutex::new(Vec::new());

type Shared = Arc<Mutex<Repository>>;

/// How many repositories [`REPOSITORIES`] keeps open.
const OPEN_REPOSITORIES: usize = 4;

/// The handle of `rid` in [`REPOSITORIES`], opened if it is not there.
fn repository(profile: &radicle::Profile, rid: identity::RepoId) -> Result<Shared, Error> {
    let storage = profile.storage.path().to_path_buf();
    let mut repos = REPOSITORIES.lock().unwrap_or_else(PoisonError::into_inner);
    let entry = match repos
        .iter()
        .position(|(path, id, _)| *path == storage && *id == rid)
    {
        Some(i) => repos.remove(i),
        None => (
            storage,
            rid,
            Arc::new(Mutex::new(profile.storage.repository(rid)?)),
        ),
    };
    let repo = entry.2.clone();
    repos.push(entry);
    if repos.len() > OPEN_REPOSITORIES {
        repos.remove(0);
    }

    Ok(repo)
}

pub trait Jobs: Profile {
    /// The jobs with runs of each of `commits`, in the same order.
    fn jobs_by_commits(
        &self,
        rid: identity::RepoId,
        commits: Vec<Oid>,
    ) -> Result<Vec<Vec<job::Job>>, Error> {
        let profile = self.profile();
        let repo = repository(&profile, rid)?;
        let repo = repo.lock().unwrap_or_else(PoisonError::into_inner);
        let aliases = &profile.aliases();

        let jobs = JobsStore::open(&*repo, ReadOnly)?;
        let indexed = jobs.indexed(&mut MemoryIndex)?;

        commits
            .iter()
            .map(|commit| {
                Ok(indexed
                    .find_by_commit(*commit)?
                    .into_iter()
                    .filter(|(_, job)| !job.runs().is_empty())
                    .map(|(id, job)| job::Job::new(id, &job, aliases))
                    .collect())
            })
            .collect()
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod test {
    use std::convert::Infallible;
    use std::path::Path;

    use radicle::cob::store::access::{ReadOnly, WriteAs};
    use radicle::cob::{self, Contents, Create, Entry, Evaluate, Version};
    use radicle::crypto::{Seed, SigningKey};
    use radicle::git::Oid;
    use radicle::identity::RepoId;
    use radicle::storage::ReadStorage;
    use radicle::test::fixtures;
    use radicle_job::{JobId, Jobs as JobsStore, TYPENAME};

    use crate::traits::job::Jobs;
    use crate::{AppState, test};

    /// Accepts any contents, to write a job that the job store can't load.
    struct Raw;

    impl<R> Evaluate<R> for Raw {
        type Error = Infallible;

        fn init(_: &Entry, _: &R) -> Result<Self, Self::Error> {
            Ok(Raw)
        }

        fn apply<'a, I: Iterator<Item = (&'a Oid, &'a Entry)>>(
            &mut self,
            _: &Entry,
            _: I,
            _: &R,
        ) -> Result<(), Self::Error> {
            Ok(())
        }
    }

    fn setup(tmp: &Path) -> (radicle::Profile, RepoId, Oid, JobId) {
        let profile = test::profile(&tmp.join("home"), [0xff; 32]);
        let signer = SigningKey::from_seed(Seed::new([0xff; 32]));
        let (rid, _, _, head) =
            fixtures::project(tmp.join("working"), &profile.storage, &signer).unwrap();
        let repo = profile.storage.repository(rid).unwrap();

        let mut jobs = JobsStore::open(&repo, WriteAs::new(&signer)).unwrap();
        let mut job = jobs.create(head.into()).unwrap();
        job.run(
            serde_json::from_str("\"67e55044-10b1-426f-9247-bb680e5fe0c8\"").unwrap(),
            "https://ci.example/1".parse().unwrap(),
        )
        .unwrap();
        let id = job.id;

        cob::create::<Raw, _>(
            &repo,
            &signer,
            None,
            vec![],
            &profile.public_key,
            Create {
                contents: Contents::new(b"not a job action".to_vec()),
                type_name: TYPENAME.clone(),
                message: "Broken job".to_string(),
                embeds: vec![],
                version: Version::default(),
            },
        )
        .unwrap();

        (profile, rid, head.into(), id)
    }

    fn ids(jobs: Vec<Vec<crate::cobs::job::Job>>) -> Vec<Vec<JobId>> {
        jobs.iter()
            .map(|jobs| jobs.iter().map(|job| job.job_id).collect())
            .collect()
    }

    #[test]
    fn jobs_by_commits_skips_refs_that_are_not_commits() {
        let tmp = tempfile::tempdir().unwrap();
        let (profile, rid, head, id) = setup(tmp.path());
        let other = "e8c676b9e3b42308dc9d218b70faa5408f8e58ca".parse().unwrap();

        let repo = profile.storage.repository(rid).unwrap();
        let blob = repo.backend.blob(b"not a commit").unwrap();
        let name = radicle::git::refs::storage::cob(&profile.public_key, &TYPENAME, &blob.into());
        repo.backend
            .reference(name.as_str(), blob, true, "Not a commit")
            .unwrap();
        assert!(JobsStore::open(&repo, ReadOnly).unwrap().all().is_err());

        let state = AppState { profile };
        let listed = state.jobs_by_commits(rid, vec![other, head]).unwrap();
        assert_eq!(ids(listed), vec![vec![], vec![id]]);
    }

    #[test]
    fn jobs_by_commits_finds_jobs_added_after_the_first_lookup() {
        let tmp = tempfile::tempdir().unwrap();
        let (profile, rid, head, id) = setup(tmp.path());
        let state = AppState {
            profile: profile.clone(),
        };
        assert_eq!(
            ids(state.jobs_by_commits(rid, vec![head]).unwrap()),
            vec![vec![id]]
        );

        let repo = profile.storage.repository(rid).unwrap();
        let next = fixtures::commit("Next", &[head.into()], &repo.backend);
        let signer = SigningKey::from_seed(Seed::new([0xff; 32]));
        let mut jobs = JobsStore::open(&repo, WriteAs::new(&signer)).unwrap();
        let mut job = jobs.create(next).unwrap();
        job.run(
            serde_json::from_str("\"9a1f3c2e-5b6d-4e7f-8a9b-0c1d2e3f4a5b\"").unwrap(),
            "https://ci.example/2".parse().unwrap(),
        )
        .unwrap();

        let found = state.jobs_by_commits(rid, vec![head, next]).unwrap();
        assert_eq!(ids(found), vec![vec![id], vec![job.id]]);
    }
}
