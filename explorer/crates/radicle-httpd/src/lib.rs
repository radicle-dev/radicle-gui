#![allow(clippy::type_complexity)]
#![allow(clippy::too_many_arguments)]
#![recursion_limit = "256"]
pub mod error;

use std::collections::HashMap;
use std::num::NonZeroUsize;
use std::process::Command;
use std::str;
use std::sync::Arc;
use std::time::Duration;

#[cfg(unix)]
use tokio::signal::unix::{signal, Signal, SignalKind};

use anyhow::Context as _;
use axum::body::Body;
use axum::http::Request;
use axum::response::IntoResponse;
use axum::routing::get;
use axum::{middleware, Json, Router};
use axum_listener::{DualAddr, DualListener};
use hyper::body::Body as _;
use hyper::header::CONTENT_TYPE;
use hyper::Method;
use tokio_util::sync::CancellationToken;
use tower_http::cors;
use tower_http::cors::CorsLayer;
use tower_http::trace::TraceLayer;
use tracing::Span;

use radicle::identity::RepoId;
use radicle::Profile;

use crate::api::RADICLE_HTTPD_VERSION;
use crate::tracing_extra::{log_response, tracing_middleware, RequestId, TracingInfo};

mod api;
mod axum_extra;
mod cache;
mod children;
#[cfg(feature = "artifacts")]
mod fisl;
mod git;
pub mod logger;
mod raw;
#[cfg(test)]
mod test;
mod tracing_extra;

/// Default cache HTTP size.
pub const DEFAULT_CACHE_SIZE: NonZeroUsize = NonZeroUsize::new(100).unwrap();

/// Whether the artifact cache holds every repository. FISL answers 503 until
/// it does, since a lookup could otherwise miss locations.
#[derive(Clone, Default)]
pub(crate) struct CacheReadiness {
    #[cfg(feature = "artifacts")]
    check: Arc<std::sync::OnceLock<Box<dyn Fn() -> bool + Send + Sync>>>,
}

#[cfg(feature = "artifacts")]
impl CacheReadiness {
    /// Take readiness from `check`. Only the first call has an effect.
    pub(crate) fn set(&self, check: impl Fn() -> bool + Send + Sync + 'static) {
        let _ = self.check.set(Box::new(check));
    }

    pub(crate) fn is_ready(&self) -> bool {
        self.check.get().is_some_and(|check| check())
    }
}

/// Resolve a repo path segment to a [`RepoId`]. The segment may be either a
/// canonical RID or one of the aliases configured via `--alias`. Returns
/// `None` when it is neither, letting each caller map that to its own error.
pub(crate) fn resolve_rid(name: &str, aliases: &HashMap<String, RepoId>) -> Option<RepoId> {
    name.parse::<RepoId>()
        .ok()
        .or_else(|| aliases.get(name).copied())
}

#[derive(Debug, Clone)]
pub struct Options {
    pub aliases: HashMap<String, RepoId>,
    pub listen: DualAddr,
    pub cache: Option<NonZeroUsize>,
    /// Search backend configuration. `None` disables search at runtime and
    /// falls back to the built-in storage walk.
    pub search: Option<SearchOptions>,
}

#[derive(Debug, Clone)]
pub struct SearchOptions {
    pub url: String,
    pub api_key: Option<String>,
    pub index_name: String,
    pub query_timeout: std::time::Duration,
}

/// Run the Server.
pub async fn run(options: Options) -> anyhow::Result<()> {
    let git_version = Command::new("git")
        .arg("version")
        .output()
        .context("'git' command must be available")?
        .stdout;

    tracing::info!("{}", str::from_utf8(&git_version)?.trim());

    // Listing a repo's refs resolves every remote's signed refs through libgit2,
    // opening a descriptor per packfile. Radicle storage can hold thousands of
    // packfiles, so under a low default limit reads exhaust file descriptors and
    // objects in unopened packs fail with spurious "missing" errors.
    if let Err(e) = radicle::io::set_file_limit(4096) {
        tracing::warn!("Unable to set open file limit: {e}");
    }

    let termination = TerminationSignals::register()?;

    let listener = DualListener::bind(&options.listen).await?;
    tracing::info!("listening on {:?}", &options.listen);

    let profile = Profile::load()?;
    let request_id = RequestId::new();

    tracing::info!("using radicle home at {}", profile.home().path().display());

    let web_config = api::WebConfig::from_profile(&profile);
    let profile = Arc::new(profile);
    let ctx = api::Context::new(profile.clone(), web_config.clone(), &options)?;

    // Opening the cache and subscribing to node events block, so keep them off
    // the runtime. Startup does not wait for them. A plain thread, since it may
    // retry for the life of the process and must not hold up shutdown.
    let cache_ready = CacheReadiness::default();
    #[cfg(feature = "artifacts")]
    {
        let profile = profile.clone();
        let cache_ready = cache_ready.clone();
        std::thread::Builder::new()
            .name("artifact-cache-start".into())
            .spawn(move || start_artifact_refresher(&profile, &cache_ready))
            .context("Unable to start the artifact cache refresher")?;
    }

    #[cfg(unix)]
    tokio::spawn(async move {
        let mut sighup = signal(SignalKind::hangup()).expect("Failed to register SIGHUP handler");

        loop {
            sighup.recv().await;
            tracing::info!("Received SIGHUP, reloading web configuration");

            match Profile::load() {
                Ok(new_profile) => {
                    web_config
                        .update(|config| {
                            *config = new_profile.config.web.clone();
                        })
                        .await;
                    tracing::info!("Web configuration reloaded successfully");
                }
                Err(e) => {
                    tracing::error!("Failed to reload configuration: {:#}", e);
                    tracing::warn!("Continuing with previous configuration");
                }
            }
        }
    });

    let app = router(options, profile, ctx, cache_ready)?
        .layer(middleware::from_fn(tracing_middleware))
        .layer(
            TraceLayer::new_for_http()
                .make_span_with(move |request: &Request<Body>| {
                    if let Some(forwarded) = request.headers().get("X-Forwarded-For").and_then(|s| s.to_str().ok()) {
                        tracing::info_span!("request", id = %request_id.clone().next(), "X-Forwarded-For" = forwarded)
                    } else {
                        tracing::info_span!("request", id = %request_id.clone().next())
                    }
                })
                .on_response(
                    |response: &hyper::Response<Body>, latency: Duration, _span: &Span| {
                        if let Some(info) = response.extensions().get::<TracingInfo>() {
                            log_response(
                                logger::format(),
                                info,
                                response.status(),
                                latency,
                                response.body().size_hint().exact(),
                            );
                        } else {
                            tracing::info!("Processed");
                        }
                    },
                )
        ).into_make_service_with_connect_info::<DualAddr>();

    let drained = CancellationToken::new();
    let server =
        axum::serve(listener, app).with_graceful_shutdown(drained.clone().cancelled_owned());

    tokio::select! {
        result = server => result.map_err(anyhow::Error::from),
        () = drain(termination, drained) => Ok(()),
    }
}

/// How often the artifact cache refresher sweeps every repository, to catch
/// changes its node event stream missed.
#[cfg(feature = "artifacts")]
const ARTIFACT_SWEEP_INTERVAL: Duration = Duration::from_secs(60 * 60);

/// How long to wait before the first retry when the artifact cache refresher
/// fails to start. It doubles on each failure, up to
/// [`ARTIFACT_RETRY_MAX`].
#[cfg(feature = "artifacts")]
const ARTIFACT_RETRY_MIN: Duration = Duration::from_secs(5);
#[cfg(feature = "artifacts")]
const ARTIFACT_RETRY_MAX: Duration = Duration::from_secs(5 * 60);

/// Keep the artifact cache fresh from node events, so the FISL endpoint can
/// answer from the cache alone. `cache_ready` turns true once the first sweep
/// is done. Until a refresher starts it stays false, and FISL answers 503.
///
/// Starting fails only if the cache cannot be opened or migrated, for example
/// while another process holds its write lock, so retry until it starts.
#[cfg(feature = "artifacts")]
fn start_artifact_refresher(profile: &Profile, cache_ready: &CacheReadiness) {
    use radicle_artifact::cache::refresher::Refresher;

    let mut delay = ARTIFACT_RETRY_MIN;
    loop {
        match Refresher::spawn(
            profile.storage.clone(),
            radicle_artifact::cache_db_path(profile.cobs()),
            radicle::node::Node::new(profile.socket_from_env()),
            ARTIFACT_SWEEP_INTERVAL,
        ) {
            Ok(refresher) => {
                cache_ready.set(move || refresher.is_ready());
                tracing::info!("artifact cache refresher started");
                return;
            }
            Err(e) => {
                tracing::warn!(
                    "artifact cache refresher failed to start, retrying in {delay:?}: {e}"
                );
                std::thread::sleep(delay);
                delay = (delay * 2).min(ARTIFACT_RETRY_MAX);
            }
        }
    }
}

/// Start the drain on the first termination signal. Resolves on the second,
/// which cuts the drain short.
async fn drain(mut termination: TerminationSignals, drained: CancellationToken) {
    let first = termination.recv().await;
    tracing::info!(
        "Received {first}, draining in-flight requests; send SIGTERM or SIGINT (Ctrl-C) again to exit immediately"
    );
    drained.cancel();

    let second = termination.recv().await;
    tracing::warn!("Received {second} while draining, exiting with requests still in flight");
}

/// SIGTERM and SIGINT handlers. They are registered before the listener is
/// bound, so that a signal during startup does not terminate the process, and
/// kept for the whole drain, so that a second signal can cut it short.
#[cfg(unix)]
struct TerminationSignals {
    sigterm: Signal,
    sigint: Signal,
}

#[cfg(unix)]
impl TerminationSignals {
    fn register() -> anyhow::Result<Self> {
        Ok(Self {
            sigterm: signal(SignalKind::terminate())
                .context("Unable to register SIGTERM handler")?,
            sigint: signal(SignalKind::interrupt()).context("Unable to register SIGINT handler")?,
        })
    }

    /// Wait for the next termination signal, yielding its name.
    async fn recv(&mut self) -> &'static str {
        tokio::select! {
            _ = self.sigterm.recv() => "SIGTERM",
            _ = self.sigint.recv() => "SIGINT",
        }
    }
}

#[cfg(not(unix))]
struct TerminationSignals;

#[cfg(not(unix))]
impl TerminationSignals {
    fn register() -> anyhow::Result<Self> {
        Ok(Self)
    }

    async fn recv(&mut self) -> &'static str {
        let _ = tokio::signal::ctrl_c().await;
        "SIGINT"
    }
}

/// Create a router consisting of other sub-routers.
fn router(
    options: Options,
    profile: Arc<Profile>,
    ctx: api::Context,
    cache_ready: CacheReadiness,
) -> anyhow::Result<Router> {
    let api_router = api::router(ctx);
    let aliases = Arc::new(options.aliases);
    let git_router = git::router(profile.clone(), aliases.clone());
    let raw_router = raw::router(profile.clone(), aliases);

    let app = Router::new()
        .route("/", get(root_index_handler))
        .merge(git_router)
        .nest("/api", api_router)
        .nest("/raw", raw_router);
    #[cfg(feature = "artifacts")]
    let app = app.merge(fisl::router(profile, cache_ready));
    #[cfg(not(feature = "artifacts"))]
    let _ = cache_ready;
    let app = app.layer(
        CorsLayer::new()
            .max_age(Duration::from_secs(86400))
            .allow_origin(cors::Any)
            .allow_methods([Method::GET])
            .allow_headers([CONTENT_TYPE]),
    );

    Ok(app)
}

async fn root_index_handler() -> impl IntoResponse {
    let response = serde_json::json!({
        "welcome": "Welcome to the radicle-httpd JSON API, this service doesn't serve the Radicle Explorer web client.",
        "version": format!("{}-{}", RADICLE_HTTPD_VERSION, env!("GIT_HEAD")),
        "path": "/",
        "links": [
            {
                "href": "/api",
                "rel": "api",
                "type": "GET"
            },
            {
                "href": "/raw/:rid/:sha/*path",
                "rel": "file_by_commit",
                "type": "GET"
            },
            {
                "href": "/raw/:rid/head/*path",
                "rel": "file_by_canonical_head",
                "type": "GET"
            },
            {
                "href": "/raw/:rid/blobs/:oid",
                "rel": "file_by_oid",
                "type": "GET"
            },
            {
                "href": "/:rid/*request",
                "rel": "git",
                "type": "GET"
            }
        ]
    });

    Json(response)
}

#[cfg(test)]
mod routes {
    use std::collections::HashMap;
    use std::net::SocketAddr;

    use axum::extract::connect_info::MockConnectInfo;
    use axum::http::StatusCode;
    use axum_listener::DualAddr;

    use crate::test;

    #[tokio::test]
    async fn test_invalid_route_returns_404() {
        let tmp = tempfile::tempdir().unwrap();
        let options = super::Options {
            aliases: HashMap::new(),
            listen: DualAddr::Tcp(SocketAddr::from(([0, 0, 0, 0], 8080))),
            cache: None,
            search: None,
        };
        let profile = test::profile(tmp.path(), [0xff; 32]);
        let web_config = crate::api::WebConfig::from_profile(&profile);
        let profile = std::sync::Arc::new(profile);
        let ctx = crate::api::Context::new(profile.clone(), web_config, &options).unwrap();
        let app = super::router(options, profile, ctx, super::CacheReadiness::default())
            .unwrap()
            .layer(MockConnectInfo(DualAddr::Tcp(SocketAddr::from((
                [0, 0, 0, 0],
                8080,
            )))));

        let response = test::get(&app, "/aa/a").await;

        assert_eq!(response.status(), StatusCode::NOT_FOUND);
    }
}
