use radicle::git::Oid;
use radicle::identity::RepoId;
use radicle_types::cobs::job;
use radicle_types::error::Error;
use radicle_types::traits::job::Jobs;

use crate::AppState;
use crate::commands::blocking;

#[tauri::command]
pub async fn jobs_by_commits(
    ctx: tauri::State<'_, AppState>,
    rid: RepoId,
    commits: Vec<Oid>,
) -> Result<Vec<Vec<job::Job>>, Error> {
    blocking(ctx, move |ctx| ctx.jobs_by_commits(rid, commits)).await
}
