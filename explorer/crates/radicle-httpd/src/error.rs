use std::process::ExitStatus;

use axum::http;
use axum::response::{IntoResponse, Response};

use radicle::git::raw::ErrorExt;
use radicle_surf::fs::error::Directory;

/// Errors relating to the Git backend.
#[derive(Debug, thiserror::Error)]
pub enum GitError {
    /// The entity was not found.
    #[error("not found")]
    NotFound,

    /// I/O error.
    #[error("i/o error: {0}")]
    Io(#[from] std::io::Error),

    /// The service is not available.
    #[error("service '{0}' not available")]
    ServiceUnavailable(&'static str),

    /// Invalid identifier.
    #[error("invalid radicle identifier: {0}")]
    Id(#[from] radicle::identity::IdError),

    /// Storage error.
    #[error("storage: {0}")]
    Storage(#[from] radicle::storage::Error),

    /// Repository error.
    #[error("repository: {0}")]
    Repository(#[from] radicle::storage::RepositoryError),

    /// Identity document error.
    #[error("identity: {0}")]
    Identity(radicle::storage::IdentityDocError),

    /// Git backend error.
    #[error("git-http-backend: exited with code {0}")]
    BackendExited(ExitStatus),

    /// Git backend error.
    #[error("git-http-backend: invalid header returned: {0:?}")]
    BackendHeader(String),

    /// HeaderName error.
    #[error(transparent)]
    InvalidHeaderName(#[from] axum::http::header::InvalidHeaderName),

    /// HeaderValue error.
    #[error(transparent)]
    InvalidHeaderValue(#[from] axum::http::header::InvalidHeaderValue),
}

impl From<radicle::storage::IdentityDocError> for GitError {
    fn from(err: radicle::storage::IdentityDocError) -> Self {
        match err {
            radicle::storage::IdentityDocError::Repository(err) => Self::Repository(*err),
            err => Self::Identity(err),
        }
    }
}

impl GitError {
    pub fn status(&self) -> http::StatusCode {
        match self {
            GitError::ServiceUnavailable(_) => http::StatusCode::SERVICE_UNAVAILABLE,
            GitError::Id(_) => http::StatusCode::NOT_FOUND,
            GitError::NotFound => http::StatusCode::NOT_FOUND,
            GitError::Storage(err) if err.is_not_found() => http::StatusCode::NOT_FOUND,
            GitError::Repository(err) if err.is_not_found() => http::StatusCode::NOT_FOUND,
            _ => http::StatusCode::INTERNAL_SERVER_ERROR,
        }
    }
}

impl IntoResponse for GitError {
    fn into_response(self) -> Response {
        tracing::error!("{}", self);

        self.status().into_response()
    }
}

/// Errors relating to the `/raw` route.
#[derive(Debug, thiserror::Error)]
pub enum RawError {
    /// Surf error.
    #[error(transparent)]
    Surf(#[from] radicle_surf::Error),

    /// Payload error.
    #[error(transparent)]
    ProjectPayload(#[from] radicle::identity::PayloadError),

    /// Io error.
    #[error(transparent)]
    Io(#[from] std::io::Error),

    /// Git error.
    #[error(transparent)]
    Git(#[from] radicle::git::raw::Error),

    /// Radicle Storage error.
    #[error(transparent)]
    Storage(#[from] radicle::storage::Error),

    /// Repository error.
    #[error(transparent)]
    Repository(#[from] radicle::storage::RepositoryError),

    /// Identity document error.
    #[error(transparent)]
    Identity(radicle::storage::IdentityDocError),

    /// The repository has no project payload.
    #[error("repository has no project payload")]
    MissingProject,

    /// Http Headers error.
    #[error(transparent)]
    Headers(#[from] http::header::InvalidHeaderValue),

    /// Surf file error.
    #[error(transparent)]
    SurfFile(#[from] radicle_surf::fs::error::File),

    /// The entity was not found.
    #[error("not found")]
    NotFound,

    /// Bad request.
    #[error("bad request")]
    BadRequest,
}

impl From<radicle::storage::IdentityDocError> for RawError {
    fn from(err: radicle::storage::IdentityDocError) -> Self {
        match err {
            radicle::storage::IdentityDocError::Repository(err) => Self::Repository(*err),
            err => Self::Identity(err),
        }
    }
}

impl RawError {
    pub fn status(&self) -> http::StatusCode {
        match self {
            RawError::BadRequest => http::StatusCode::BAD_REQUEST,
            RawError::SurfFile(_) | RawError::NotFound => http::StatusCode::NOT_FOUND,
            RawError::Surf(err) if surf_not_found_message(err).is_some() => {
                http::StatusCode::NOT_FOUND
            }
            RawError::Git(err) if err.is_not_found() => http::StatusCode::NOT_FOUND,
            RawError::Storage(err) if err.is_not_found() => http::StatusCode::NOT_FOUND,
            RawError::Repository(err) if err.is_not_found() => http::StatusCode::NOT_FOUND,
            _ => http::StatusCode::INTERNAL_SERVER_ERROR,
        }
    }
}

pub(crate) fn surf_not_found_message(err: &radicle_surf::Error) -> Option<String> {
    match err {
        radicle_surf::Error::Git(err) => git_not_found_message(err),
        radicle_surf::Error::Directory(
            err @ (Directory::PathNotFound(_) | Directory::InvalidType(..)),
        ) => Some(err.to_string()),
        radicle_surf::Error::ToCommit(err) => err
            .downcast_ref::<radicle_surf::Error>()
            .and_then(surf_not_found_message),
        _ => None,
    }
}

fn git_not_found_message(err: &radicle::git::raw::Error) -> Option<String> {
    err.is_not_found().then(|| err.message().to_owned())
}

impl IntoResponse for RawError {
    fn into_response(self) -> Response {
        tracing::error!("{}", self);

        self.status().into_response()
    }
}
