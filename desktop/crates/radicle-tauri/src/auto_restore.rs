use std::collections::{HashMap, HashSet};
use std::sync::mpsc::{self, Sender};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use radicle::crypto::PublicKey;
use radicle::git;
use radicle::identity::RepoId;
use radicle_types::AppState;
use radicle_types::cob_authors::CobKind;
use radicle_types::repo::RefUpdate;
use radicle_types::traits::repo::Repo;
use serde::Serialize;
use tauri::{AppHandle, Emitter};

type Object = (RepoId, CobKind, git::Oid);

/// Sent with the object once restoring brought back some of its changes.
#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct CobRestored {
    rid: RepoId,
    kind: CobKind,
    id: String,
}

struct Worker {
    queue: Sender<Object>,
    queued: Mutex<HashSet<Object>>,
}

static WORKER: OnceLock<Worker> = OnceLock::new();

/// Restores, in the background, the refs of the object's missing authors that
/// their signed refs history still names, as `rad cob restore` does. Reading
/// that history is slow, so objects are restored one at a time, and an author
/// is tried again only once their signed refs moved, and not too often.
pub(crate) fn request(app: &AppHandle, state: &AppState, rid: RepoId, kind: CobKind, id: git::Oid) {
    let worker = WORKER.get_or_init(|| {
        let (queue, jobs) = mpsc::channel();
        let app = app.clone();
        let state = state.clone();
        std::thread::spawn(move || run(app, state, jobs));
        Worker {
            queue,
            queued: Mutex::new(HashSet::new()),
        }
    });
    let object = (rid, kind, id);
    let mut queued = worker.queued.lock().unwrap_or_else(|e| e.into_inner());
    if queued.insert(object) && worker.queue.send(object).is_err() {
        queued.remove(&object);
    }
}

/// How long an author whose signed refs keep changing waits before their
/// history is read again for the same object.
const RETRY_AFTER: Duration = Duration::from_secs(10 * 60);

enum Attempt {
    /// Their history didn't name the ref, as of this head of their signed refs.
    Tried { head: Option<git::Oid>, at: Instant },
    /// Brought back once, or already there, and cached. If it goes missing
    /// again, a fetch removed it as their signed refs no longer name it, and
    /// restoring would undo that.
    Restored,
}

fn run(app: AppHandle, state: AppState, jobs: mpsc::Receiver<Object>) {
    let mut attempts: HashMap<(Object, PublicKey), Attempt> = HashMap::new();
    for object in jobs {
        if let Some(worker) = WORKER.get() {
            worker
                .queued
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .remove(&object);
        }
        let (rid, kind, id) = object;
        let candidates = match state.restore_candidates(rid, kind, id) {
            Ok(candidates) => candidates,
            Err(err) => {
                log::warn!("Can't check what to restore of {rid}/{id}: {err}");
                continue;
            }
        };
        let authors: Vec<PublicKey> = candidates
            .iter()
            .filter(|(author, head)| match attempts.get(&(object, **author)) {
                None => true,
                Some(Attempt::Restored) => false,
                Some(Attempt::Tried { head: tried, at }) => {
                    tried != *head && at.elapsed() >= RETRY_AFTER
                }
            })
            .map(|(author, _)| *author)
            .collect();
        if authors.is_empty() {
            continue;
        }
        let found = match state.restore_cob_authors(rid, kind, id, &authors) {
            Ok(found) => found,
            Err(err) => {
                log::warn!("Restoring {rid}/{id} failed: {err}");
                continue;
            }
        };
        // The cache goes on listing those present as missing until it's
        // updated, so they are only done with once it is.
        let cached = found.present.is_empty()
            || state
                .recache_cob(rid, kind, id)
                .inspect_err(|err| log::warn!("Can't cache {rid}/{id} after restoring: {err}"))
                .is_ok();
        for author in &authors {
            if !found.present.contains(author) {
                let head = candidates.get(author).copied().flatten();
                let at = Instant::now();
                attempts.insert((object, *author), Attempt::Tried { head, at });
            } else if cached {
                attempts.insert((object, *author), Attempt::Restored);
            }
        }
        if found.restored.is_empty() || !cached {
            continue;
        }
        let restored = found.restored;
        log::info!(
            "Restored {rid}/{id} for {} authors from local history",
            restored.len()
        );
        let _ = app.emit(
            "ref_update",
            RefUpdate {
                rid,
                refs: Some(vec![format!("refs/cobs/{}/{id}", kind.typename())]),
            },
        );
        let _ = app.emit(
            "cob_restored",
            CobRestored {
                rid,
                kind,
                id: id.to_string(),
            },
        );
    }
}
