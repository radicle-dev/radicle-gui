use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde_json::json;

use radicle::git::raw::ErrorExt;

use crate::error::surf_not_found_message;

/// Errors relating to the API backend.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// The entity was not found.
    #[error("entity not found")]
    NotFound,

    /// None of the changes to the object can be verified.
    #[error("changes can't be verified")]
    Unverifiable {
        /// The repository the object is in.
        rid: radicle::identity::RepoId,
        /// The authors of the changes, capped.
        authors: Vec<serde_json::Value>,
        /// How many authors there are.
        total: usize,
    },

    /// The identity of the repository can't be verified.
    #[error("repository identity can't be verified")]
    UnverifiableIdentity {
        /// The repository.
        rid: radicle::identity::RepoId,
        /// The people whose data is missing to verify it, capped.
        authors: Vec<serde_json::Value>,
        /// How many people there are.
        total: usize,
    },

    /// Too many requests of a kind are in progress.
    #[error("too many requests in progress, retry later")]
    Busy,

    /// A blocking task failed to complete.
    #[error(transparent)]
    Task(#[from] tokio::task::JoinError),

    /// An error occurred with env variables.
    #[error(transparent)]
    Env(#[from] std::env::VarError),

    /// Profile error.
    #[error(transparent)]
    Profile(#[from] radicle::profile::Error),

    /// Crypto error.
    #[error(transparent)]
    Crypto(#[from] radicle::crypto::signature::Error),

    /// Storage error.
    #[error(transparent)]
    Storage(#[from] radicle::storage::Error),

    /// Cob cache error.
    #[error(transparent)]
    CobCache(#[from] radicle::cob::cache::Error),

    /// Cob issue cache error.
    #[error(transparent)]
    CacheIssue(#[from] radicle::cob::issue::cache::Error),

    /// Cob issue error.
    #[error(transparent)]
    CobIssue(#[from] radicle::cob::issue::Error),

    /// Cob patch error.
    #[error(transparent)]
    CobPatch(#[from] radicle::cob::patch::Error),

    /// Cob patch cache error.
    #[error(transparent)]
    CachePatch(#[from] radicle::cob::patch::cache::Error),

    /// Job index error.
    #[error(transparent)]
    JobIndex(#[from] radicle_job::index::JobIndexError<crate::api::job_index::JobDbError>),

    /// Job read error.
    #[error(transparent)]
    FindJob(#[from] radicle_job::index::FindError),

    /// Cob store error.
    #[error(transparent)]
    CobStore(#[from] radicle::cob::store::Error),

    /// Repository error.
    #[error(transparent)]
    Repository(#[from] radicle::storage::RepositoryError),

    /// Routing error.
    #[error(transparent)]
    Routing(#[from] radicle::node::routing::Error),

    /// Project doc error.
    #[error(transparent)]
    ProjectDoc(#[from] radicle::identity::doc::PayloadError),

    /// Surf directory error.
    #[error(transparent)]
    SurfDir(#[from] radicle_surf::fs::error::Directory),

    /// Surf error.
    #[error(transparent)]
    Surf(#[from] radicle_surf::Error),

    /// Git2 error.
    #[error(transparent)]
    Git2(#[from] radicle::git::raw::Error),

    /// Storage refs error.
    #[error(transparent)]
    StorageRef(#[from] radicle::storage::refs::Error),

    /// Identity doc error.
    #[error(transparent)]
    IdentityDoc(#[from] radicle::identity::doc::DocError),

    /// Identity doc lookup error.
    #[error(transparent)]
    IdentityDocLookup(radicle::storage::IdentityDocError),

    /// Canonical refs error.
    #[error(transparent)]
    CanonicalRefs(#[from] radicle::identity::doc::CanonicalRefsError),

    /// Tracking store error.
    #[error(transparent)]
    TrackingStore(#[from] radicle::node::policy::store::Error),

    /// Node database error.
    #[error(transparent)]
    Database(#[from] radicle::node::db::Error),

    /// Node error.
    #[error(transparent)]
    Node(#[from] radicle::node::Error),
}

impl From<radicle::storage::IdentityDocError> for Error {
    fn from(err: radicle::storage::IdentityDocError) -> Self {
        match err {
            radicle::storage::IdentityDocError::Repository(err) => Self::Repository(*err),
            radicle::storage::IdentityDocError::Doc(err) => Self::IdentityDoc(err),
            err => Self::IdentityDocLookup(err),
        }
    }
}

impl Error {
    /// Whether the node's COB cache has yet to be migrated to the version this
    /// httpd reads.
    fn is_cob_cache_out_of_date(&self) -> bool {
        use radicle::cob::cache::Error::OutOfDate;

        matches!(
            self,
            Self::CobCache(OutOfDate)
                | Self::Profile(radicle::profile::Error::CobsCache(OutOfDate))
        )
    }

    /// The error for an object that can't be shown: not found, unless it is
    /// there but none of the changes by `unreachable` authors can be verified.
    pub fn missing(
        rid: radicle::identity::RepoId,
        unreachable: &std::collections::BTreeSet<radicle::crypto::PublicKey>,
        aliases: &impl radicle::node::AliasStore,
    ) -> Self {
        if unreachable.is_empty() {
            Self::NotFound
        } else {
            Self::Unverifiable {
                rid,
                authors: crate::api::json::unreachable_authors(unreachable, aliases),
                total: unreachable.len(),
            }
        }
    }
}

impl IntoResponse for Error {
    fn into_response(self) -> Response {
        let message = self.to_string();
        let surf_not_found = match &self {
            Error::Surf(e) => surf_not_found_message(e),
            _ => None,
        };
        let busy = match &self {
            Error::Busy => true,
            Error::JobIndex(radicle_job::index::JobIndexError::Index(err)) => err.is_busy(),
            _ => false,
        };
        let (status, msg) = match self {
            Error::NotFound => (StatusCode::NOT_FOUND, None),
            Error::Unverifiable {
                rid,
                authors,
                total,
            }
            | Error::UnverifiableIdentity {
                rid,
                authors,
                total,
            } => {
                let mut body = json!({
                    "error": message,
                    "code": StatusCode::NOT_FOUND.as_u16(),
                    "rid": rid.to_string(),
                });
                crate::api::json::add_unreachable_authors(&mut body, authors, total);

                return (StatusCode::NOT_FOUND, Json(body)).into_response();
            }
            Error::Busy => (StatusCode::SERVICE_UNAVAILABLE, Some(message)),
            // Not a fault of this request: it clears once the operator
            // upgrades and restarts `radicle-node`, which migrates the cache.
            ref err if err.is_cob_cache_out_of_date() => {
                static WARNED: std::sync::Once = std::sync::Once::new();
                WARNED.call_once(|| {
                    tracing::warn!("COB cache is out of date, restart radicle-node to migrate it");
                });
                (
                    StatusCode::SERVICE_UNAVAILABLE,
                    Some(
                        "This seed is being upgraded and can't show issues and patches yet"
                            .to_owned(),
                    ),
                )
            }
            Error::JobIndex(_) if busy => {
                tracing::debug!("Error: {message}");
                (StatusCode::SERVICE_UNAVAILABLE, None)
            }
            Error::CobStore(e @ radicle::cob::store::Error::NotFound(_, _)) => {
                (StatusCode::NOT_FOUND, Some(e.to_string()))
            }
            Error::Crypto(msg) => (StatusCode::BAD_REQUEST, Some(msg.to_string())),
            Error::Surf(_) if surf_not_found.is_some() => (StatusCode::NOT_FOUND, surf_not_found),
            Error::Git2(e) if e.is_not_found() => {
                (StatusCode::NOT_FOUND, Some(e.message().to_owned()))
            }
            Error::Git2(e) => (
                StatusCode::INTERNAL_SERVER_ERROR,
                Some(e.message().to_owned()),
            ),
            Error::Storage(err) if err.is_not_found() => {
                (StatusCode::NOT_FOUND, Some(err.to_string()))
            }
            Error::Repository(err) if err.is_not_found() => {
                (StatusCode::NOT_FOUND, Some(err.to_string()))
            }
            Error::StorageRef(err) if err.is_not_found() => {
                (StatusCode::NOT_FOUND, Some(err.to_string()))
            }
            other => {
                tracing::error!("Error: {message}");
                tracing::debug!("Error Debug: {:?}", other);

                if cfg!(debug_assertions) {
                    (StatusCode::INTERNAL_SERVER_ERROR, Some(other.to_string()))
                } else {
                    (StatusCode::INTERNAL_SERVER_ERROR, None)
                }
            }
        };

        let body = Json(json!({
            "error": msg.or_else(|| status.canonical_reason().map(|r| r.to_string())),
            "code": status.as_u16()
        }));

        if busy {
            return (status, [(axum::http::header::RETRY_AFTER, "1")], body).into_response();
        }
        (status, body).into_response()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn not_found_maps_to_404() {
        let response = Error::NotFound.into_response();
        assert_eq!(response.status(), StatusCode::NOT_FOUND);
    }

    #[test]
    fn out_of_date_cob_cache_maps_to_503() {
        let err = Error::Profile(radicle::profile::Error::CobsCache(
            radicle::cob::cache::Error::OutOfDate,
        ));
        assert_eq!(
            err.into_response().status(),
            StatusCode::SERVICE_UNAVAILABLE
        );
    }

    #[test]
    fn locked_job_index_maps_to_503_with_retry_after() {
        // SQLITE_BUSY_RECOVERY, an extended code of SQLITE_BUSY.
        let err = sqlite::Error {
            code: Some(261),
            message: None,
        };
        let err = radicle_job::index::JobIndexError::Index(
            crate::api::job_index::JobDbError::Database(err),
        );
        let response = Error::JobIndex(err).into_response();
        assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
        assert!(response
            .headers()
            .contains_key(axum::http::header::RETRY_AFTER));
    }

    #[test]
    fn busy_maps_to_503_with_retry_after() {
        let response = Error::Busy.into_response();
        assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
        assert!(response
            .headers()
            .contains_key(axum::http::header::RETRY_AFTER));
    }
}
