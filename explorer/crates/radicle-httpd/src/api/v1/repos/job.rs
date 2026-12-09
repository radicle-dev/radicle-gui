use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};

use axum::extract::State;
use axum::response::IntoResponse;
use axum::Json;
use serde::Serialize;
use url::Url;
use uuid::Uuid;

use radicle::git::Oid;
use radicle::identity::{Did, RepoId};
use radicle::node::{Alias, AliasStore};
use radicle_job::index::{JobIndexError, NoJobIndex};
use radicle_job::JobId;

use crate::api::error::Error as ApiError;
use crate::api::job_index::{FillPermit, JobDb};
use crate::api::Context;
use crate::axum_extra::Path;

#[derive(Clone, Serialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Job {
    job_id: JobId,
    commit: Oid,
    runs: Vec<Run>,
}

impl Job {
    fn new(id: JobId, job: &radicle_job::Job, aliases: &impl AliasStore) -> Self {
        let runs = job
            .runs()
            .iter()
            .flat_map(|(node_id, runs)| {
                let did: Did = node_id.into();
                let alias = aliases.alias(&did);

                runs.iter().map(move |(run_id, run)| Run {
                    run_id: *run_id,
                    node: JobAuthor {
                        id: did,
                        alias: alias.clone(),
                    },
                    status: (*run.status()).into(),
                    log: run.log().clone(),
                })
            })
            .collect();

        Self {
            job_id: id,
            commit: *job.oid(),
            runs,
        }
    }
}

#[derive(Clone, Serialize, Debug)]
#[serde(rename_all = "camelCase")]
struct JobAuthor {
    id: Did,
    #[serde(skip_serializing_if = "Option::is_none")]
    alias: Option<Alias>,
}

#[derive(Clone, Serialize, Debug)]
#[serde(rename_all = "camelCase")]
struct Run {
    run_id: Uuid,
    node: JobAuthor,
    status: Status,
    log: Url,
}

#[derive(Clone, Copy, Serialize, Debug)]
#[serde(rename_all = "camelCase")]
enum Status {
    Started,
    Failed,
    Succeeded,
}

impl From<radicle_job::Status> for Status {
    fn from(value: radicle_job::Status) -> Self {
        match value {
            radicle_job::Status::Started => Self::Started,
            radicle_job::Status::Finished(radicle_job::Reason::Failed) => Self::Failed,
            radicle_job::Status::Finished(radicle_job::Reason::Succeeded) => Self::Succeeded,
        }
    }
}

pub trait FindJobs {
    fn find_by_commit(&self, oid: Oid) -> Result<BTreeMap<JobId, radicle_job::Job>, ApiError>;

    fn jobs_by_commit<A: AliasStore>(
        &self,
        commit: Oid,
        aliases: &A,
    ) -> Result<Vec<Job>, ApiError> {
        Ok(self
            .find_by_commit(commit)?
            .into_iter()
            .filter(|(_, job)| !job.runs().is_empty())
            .map(|(id, job)| Job::new(id, &job, aliases))
            .collect())
    }
}

/// Whether a job index failure has been logged as a warning.
static WARNED: AtomicBool = AtomicBool::new(false);

pub struct JobsSource<'a> {
    ctx: &'a Context,
    rid: RepoId,
    permit: &'a FillPermit,
}

impl FindJobs for JobsSource<'_> {
    fn find_by_commit(&self, oid: Oid) -> Result<BTreeMap<JobId, radicle_job::Job>, ApiError> {
        let (repo, _) = self.ctx.repo(self.rid)?;
        let store = radicle_job::Jobs::open(&repo, radicle::cob::store::access::ReadOnly)?;
        let indexed = JobDb::open(self.ctx.profile.cobs())
            .map_err(JobIndexError::Index)
            .and_then(|mut index| store.indexed(&mut index));

        let jobs = match indexed {
            Ok(jobs) => {
                self.permit.filled();
                jobs
            }
            Err(JobIndexError::Index(err)) if !err.is_busy() => {
                if WARNED.swap(true, Ordering::Relaxed) {
                    tracing::debug!("Job index failed, reading the root of every job: {err}");
                } else {
                    tracing::warn!("Job index failed, reading the root of every job: {err}");
                }
                // There is no index to fill, so lookups need not wait.
                self.permit.filled();
                store.indexed(&mut NoJobIndex).map_err(|err| match err {
                    JobIndexError::Refs(err) => JobIndexError::Refs(err),
                    JobIndexError::Index(never) => match never {},
                })?
            }
            Err(err) => return Err(err.into()),
        };

        Ok(jobs.find_by_commit(oid)?)
    }
}

/// Get jobs for a commit.
/// `GET /repos/:rid/jobs/:sha`
pub async fn handler(
    State(ctx): State<Context>,
    Path((rid, sha)): Path<(String, Oid)>,
) -> impl IntoResponse {
    let rid = ctx.resolve_repo(&rid)?;
    let permit = ctx.job_fills().permit(rid).await?;
    let lookup = ctx.job_lookup_permit().await?;
    let jobs = crate::api::blocking(move || {
        let _lookup = lookup;
        let aliases = ctx.profile.aliases();
        JobsSource {
            ctx: &ctx,
            rid,
            permit: &permit,
        }
        .jobs_by_commit(sha, &aliases)
    })
    .await?;

    Ok::<_, ApiError>(Json(jobs))
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::str::FromStr;

    use radicle::node::NodeId;

    use super::*;

    /// A [`FindJobs`] implementation backed by an in-memory list of jobs.
    struct StubJobs(BTreeMap<JobId, radicle_job::Job>);

    impl FindJobs for StubJobs {
        fn find_by_commit(&self, _oid: Oid) -> Result<BTreeMap<JobId, radicle_job::Job>, ApiError> {
            Ok(self.0.clone())
        }
    }

    fn job(job_id: &str, with_run: bool) -> (JobId, radicle_job::Job) {
        let oid = "e8c676b9e3b42308dc9d218b70faa5408f8e58ca";
        let runs = if with_run {
            serde_json::json!({
                "z6MknSLrJoTcukLrE435hVNQT4JUhbvWLX4kUzqkEStBU8Vi": {
                    "f1ad9c19-6f9c-4f1a-9a9e-1d0d3e7c1c2f": {
                        "status": "Started",
                        "log": "https://example.com/log",
                        "timestamp": 0,
                    }
                }
            })
        } else {
            serde_json::json!({})
        };
        let job: radicle_job::Job =
            serde_json::from_value(serde_json::json!({ "oid": oid, "runs": runs })).unwrap();

        (JobId::from_str(job_id).unwrap(), job)
    }

    #[tokio::test]
    async fn jobs_are_found_with_and_without_the_index() {
        use radicle::cob::store::access::WriteAs;
        use radicle::crypto::{Seed, SigningKey};
        use radicle::storage::ReadStorage;

        use crate::test::{get, seed, HEAD, RID};

        let tmp = tempfile::tempdir().unwrap();
        let ctx = seed(tmp.path());
        let signer = SigningKey::from_seed(Seed::new([0xff; 32]));
        let id = {
            let repo = ctx
                .profile
                .storage
                .repository(RID.parse().unwrap())
                .unwrap();
            let mut jobs = radicle_job::Jobs::open(&repo, WriteAs::new(&signer)).unwrap();
            let mut job = jobs.create(HEAD.parse().unwrap()).unwrap();
            job.run(Uuid::new_v4(), "https://ci.example/1".parse().unwrap())
                .unwrap();
            job.id
        };
        let db = ctx.profile.cobs().join("jobs.db");
        let app = super::super::router(ctx);
        let path = format!("/repos/{RID}/jobs/{HEAD}");

        assert!(!db.exists());
        let response = get(&app, &path).await;
        assert_eq!(response.status(), axum::http::StatusCode::OK);
        assert_eq!(response.json().await[0]["jobId"], id.to_string());
        assert!(db.exists());

        std::fs::remove_dir_all(db.parent().unwrap()).unwrap();
        let response = get(&app, &path).await;
        assert_eq!(response.status(), axum::http::StatusCode::OK);
        assert_eq!(response.json().await[0]["jobId"], id.to_string());
    }

    #[tokio::test]
    async fn lookups_without_an_index_do_not_wait() {
        use crate::test::{get, seed, HEAD, RID, RID_NOT_IN_STORAGE, RID_PRIVATE};

        let tmp = tempfile::tempdir().unwrap();
        let ctx = seed(tmp.path());
        // A directory where `jobs.db` should be makes the index unusable.
        std::fs::create_dir_all(ctx.profile.cobs().join("jobs.db")).unwrap();
        let app = super::super::router(ctx.clone());

        for rid in [RID_NOT_IN_STORAGE, RID_PRIVATE] {
            let response = get(&app, format!("/repos/{rid}/jobs/{HEAD}")).await;
            assert_eq!(response.status(), axum::http::StatusCode::NOT_FOUND);
            assert_eq!(ctx.job_fills().is_filled(rid.parse().unwrap()), None);
        }

        let response = get(&app, format!("/repos/{RID}/jobs/{HEAD}")).await;
        assert_eq!(response.status(), axum::http::StatusCode::OK);
        assert_eq!(ctx.job_fills().is_filled(RID.parse().unwrap()), Some(true));
    }

    #[test]
    fn jobs_without_runs_are_excluded() {
        let commit = Oid::from_str("e8c676b9e3b42308dc9d218b70faa5408f8e58ca").unwrap();
        let aliases: HashMap<NodeId, Alias> = HashMap::new();
        let source = StubJobs(BTreeMap::from([
            job("e8c676b9e3b42308dc9d218b70faa5408f8e58ca", false),
            job("a1b2c3d4e5f6071829304a5b6c7d8e9f00112233", true),
        ]));

        let jobs = source.jobs_by_commit(commit, &aliases).unwrap();

        assert_eq!(jobs.len(), 1);
        assert_eq!(jobs[0].runs.len(), 1);
    }
}
