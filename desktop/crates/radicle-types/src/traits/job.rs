use std::collections::BTreeMap;
use std::convert::Infallible;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use radicle::cob::store::access::ReadOnly;
use radicle::git::Oid;
use radicle::identity;
use radicle::storage::ReadStorage;
use radicle::storage::git::Repository;
use radicle_job::index::{JobIndex, JobRefs};
use radicle_job::{JobId, Jobs as JobsStore, TYPENAME};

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

type Shared = Arc<Mutex<Handle>>;

/// A repository of a recent job lookup, with the job refs that its latest
/// lookup listed.
struct Handle {
    repo: Repository,
    listing: Option<(JobRefs, Stamp)>,
}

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
            Arc::new(Mutex::new(Handle {
                repo: profile.storage.repository(rid)?,
                listing: None,
            })),
        ),
    };
    let repo = entry.2.clone();
    repos.push(entry);
    if repos.len() > OPEN_REPOSITORIES {
        repos.remove(0);
    }

    Ok(repo)
}

/// Whether node events arrive. Kept listings of job refs are used only then.
static EVENTS_LIVE: AtomicBool = AtomicBool::new(false);

/// Counts the events that may have created or deleted job refs, and every
/// start and stop of node events.
static GENERATION: AtomicU64 = AtomicU64::new(0);

/// When a listing of job refs was taken.
#[derive(Clone, Copy, Debug)]
struct Stamp {
    at: Instant,
    generation: u64,
}

impl Stamp {
    /// How long a listing is used at most, since the node doesn't report
    /// every change, e.g., a job written without being announced.
    const EXPIRY: Duration = Duration::from_secs(60);

    fn now() -> Self {
        Self {
            at: Instant::now(),
            generation: GENERATION.load(Ordering::SeqCst),
        }
    }

    /// Whether a listing taken at `self` still names every job ref at `now`.
    fn current(&self, now: Stamp, live: bool) -> bool {
        live && self.generation == now.generation
            && now.at.saturating_duration_since(self.at) < Self::EXPIRY
    }
}

/// Node events start or stop arriving. Kept listings of job refs are dropped
/// either way, since events may have been missed.
pub fn job_events_live(live: bool) {
    // Bumped on both sides, so that no lookup sees the new state with an old
    // listing.
    job_refs_changed();
    EVENTS_LIVE.store(live, Ordering::SeqCst);
    job_refs_changed();
}

/// Drops kept listings, since job refs may have been created or deleted.
pub fn job_refs_changed() {
    GENERATION.fetch_add(1, Ordering::SeqCst);
}

/// Whether `name` is a job ref, in any namespace.
pub fn is_job_ref(name: &str) -> bool {
    name.contains(&format!("refs/cobs/{}/", *TYPENAME))
}

pub trait Jobs: Profile {
    /// The jobs with runs of each of `commits`, in the same order.
    fn jobs_by_commits(
        &self,
        rid: identity::RepoId,
        commits: Vec<Oid>,
    ) -> Result<Vec<Vec<job::Job>>, Error> {
        let profile = self.profile();
        let handle = repository(&profile, rid)?;
        let mut handle = handle.lock().unwrap_or_else(PoisonError::into_inner);
        let Handle { repo, listing } = &mut *handle;
        let aliases = &profile.aliases();

        let jobs = JobsStore::open(&*repo, ReadOnly)?;
        let now = Stamp::now();
        let kept = listing
            .as_ref()
            .filter(|(_, at)| at.current(now, EVENTS_LIVE.load(Ordering::SeqCst)))
            .map(|(refs, _)| refs.clone());
        let indexed = match kept {
            Some(refs) => jobs.indexed_with(&mut MemoryIndex, &refs)?,
            None => {
                let indexed = jobs.indexed(&mut MemoryIndex)?;
                *listing = Some((indexed.job_refs(), now));
                indexed
            }
        };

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
    use std::time::Duration;

    use radicle::cob::store::access::{ReadOnly, WriteAs};
    use radicle::cob::{self, Contents, Create, Entry, Evaluate, Version};
    use radicle::crypto::{Seed, SigningKey};
    use radicle::git::Oid;
    use radicle::identity::RepoId;
    use radicle::storage::ReadStorage;
    use radicle::test::fixtures;
    use radicle_job::{JobId, Jobs as JobsStore, TYPENAME};

    use crate::traits::job::{Jobs, Stamp, is_job_ref};
    use crate::{AppState, test};

    #[test]
    fn job_refs_are_named_in_any_namespace() {
        let job = "refs/cobs/xyz.radworks.job/81d3d3a0ff8614e6d3be4106c968fb29dc33d597";
        let fetched =
            format!("refs/namespaces/z6MkkfM3tPXNPrPevKr3uSiQtHPuwnNhu2yUVjgd2jXVsVz5/{job}");

        assert!(is_job_ref(job));
        assert!(is_job_ref(&fetched));
        assert!(!is_job_ref("refs/cobs/xyz.radicle.issue/1"));
    }

    #[test]
    fn a_listing_is_current_until_an_event_or_its_expiry() {
        let taken = Stamp::now();
        let later = |by: Duration, events: u64| Stamp {
            at: taken.at + by,
            generation: taken.generation + events,
        };

        assert!(taken.current(later(Duration::from_secs(1), 0), true));
        assert!(!taken.current(later(Duration::from_secs(1), 0), false));
        assert!(!taken.current(later(Duration::from_secs(1), 1), true));
        assert!(!taken.current(later(Stamp::EXPIRY, 0), true));
    }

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
