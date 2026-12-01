//! A [FISL](https://dasl.ing/fisl.md) lookup endpoint: map a content
//! identifier (CID) to the URLs it can be fetched from, across every
//! repository on this node.
//!
//! `GET /routing/locations/{cid}/{json|jsonl}`
//!
//! Locations come from the artifact cache only, which a background refresher
//! keeps fresh from node events, so a lookup never walks storage. Until the
//! refresher's first sweep is done, or without a usable cache, a lookup returns
//! 503. A CID with no known locations returns an empty 200, as the spec
//! requires.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::str::FromStr;
use std::sync::Arc;

use axum::extract::{Path, State};
use axum::http::{header, StatusCode};
use axum::response::{IntoResponse, Redirect, Response};
use axum::routing::get;
use axum::Router;
use radicle::identity::{Did, RepoId};
use radicle::storage::{ReadRepository, ReadStorage};
use radicle::Profile;
use radicle_artifact::{cache, cache_db_path, Cid};
use serde::Serialize;
use url::Url;

use crate::CacheReadiness;

/// `max-age` for a response with locations. The cache records no expiry, so
/// it is kept short, as the spec asks.
const MAX_AGE: u64 = 60;
/// `max-age` for an empty response, so a newly published location is found
/// soon.
const MAX_AGE_EMPTY: u64 = 5;
/// `Retry-After` while the cache is unavailable, in seconds.
const RETRY_AFTER: u64 = 30;

/// Multicodec codes a DASL or BDASL CID may use.
const CODEC_RAW: u64 = 0x55;
const CODEC_DRISL: u64 = 0x71;
const HASH_SHA2_256: u64 = 0x12;
const HASH_BLAKE3: u64 = 0x1e;

/// Iroh collections. Not DASL: accepted as an extension so that Radicle
/// collection artifacts resolve too.
const CODEC_BLAKE3_HASHSEQ: u64 = 0x80;

pub fn router(profile: Arc<Profile>, cache_ready: CacheReadiness) -> Router {
    Router::new()
        .route("/routing/locations/{cid}", get(redirect_handler))
        .route("/routing/locations/{cid}/{format}", get(locations_handler))
        .with_state((profile, cache_ready))
}

/// One FISL location record: the URLs one publisher announced for a CID.
#[derive(Debug, Serialize)]
struct Record {
    addrs: Vec<Addr>,
    publisher: Did,
}

#[derive(Debug, Serialize)]
struct Addr {
    url: Url,
}

/// The response format, from the last path segment.
#[derive(Clone, Copy)]
enum Format {
    Json,
    Jsonl,
}

impl FromStr for Format {
    type Err = ();

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "json" => Ok(Self::Json),
            "jsonl" => Ok(Self::Jsonl),
            _ => Err(()),
        }
    }
}

/// `GET /routing/locations/{cid}`: a path without a format redirects to JSON.
async fn redirect_handler(Path(cid): Path<String>) -> Response {
    // `Path` percent-decodes, so an unchecked segment such as `%2F%2Fevil.com`
    // would redirect off this host.
    let Some(cid) = parse_cid(&cid) else {
        return (StatusCode::BAD_REQUEST, "not a DASL or BDASL CID").into_response();
    };
    // Relative, so it resolves under any path prefix a proxy adds.
    Redirect::permanent(&format!("{cid}/json")).into_response()
}

/// `GET /routing/locations/{cid}/{format}`
async fn locations_handler(
    State((profile, cache_ready)): State<(Arc<Profile>, CacheReadiness)>,
    Path((cid, format)): Path<(String, String)>,
) -> Response {
    let Ok(format) = format.parse::<Format>() else {
        return (StatusCode::NOT_FOUND, "unsupported format").into_response();
    };
    let Some(cid) = parse_cid(&cid) else {
        return (StatusCode::BAD_REQUEST, "not a DASL or BDASL CID").into_response();
    };
    // An incomplete cache would give a final-looking answer that misses
    // locations.
    if !cache_ready.is_ready() {
        return unavailable("artifact cache not ready");
    }

    match tokio::task::spawn_blocking(move || lookup(&profile, &cid)).await {
        Ok(Ok(records)) => respond(records, format),
        Ok(Err(err @ cache::Error::Unavailable(_))) => {
            tracing::error!("FISL lookup failed: {err}");
            unavailable("artifact cache unavailable")
        }
        Ok(Err(err)) => {
            tracing::error!("FISL lookup failed: {err}");
            StatusCode::INTERNAL_SERVER_ERROR.into_response()
        }
        Err(err) => {
            tracing::error!("FISL lookup task failed: {err}");
            StatusCode::INTERNAL_SERVER_ERROR.into_response()
        }
    }
}

/// Parse `s` as a CID this endpoint serves, or `None`.
///
/// The string must be the canonical form: a `b` (lowercase base32) CIDv1 that
/// re-encodes to exactly `s`. This rejects other multibases and CIDv0, and
/// gives each CID one cacheable path.
fn parse_cid(s: &str) -> Option<Cid> {
    if !s.starts_with('b') {
        return None;
    }
    let cid = Cid::from_str(s).ok()?;
    if cid.to_string() != s {
        return None;
    }
    let inner = cid.as_inner();
    let hash = inner.hash();
    if hash.size() != 32 {
        return None;
    }
    let supported = matches!(
        (inner.codec(), hash.code()),
        (CODEC_RAW | CODEC_DRISL, HASH_SHA2_256 | HASH_BLAKE3)
            | (CODEC_BLAKE3_HASHSEQ, HASH_BLAKE3)
    );
    supported.then_some(cid)
}

/// The location records for `cid`, one per publisher, from public
/// repositories only.
fn lookup(profile: &Profile, cid: &Cid) -> Result<Vec<Record>, cache::Error> {
    let reader = cache::Reader::open(cache_db_path(profile.cobs()))?;

    let mut public: HashMap<RepoId, bool> = HashMap::new();
    let mut by_publisher: BTreeMap<Did, BTreeSet<Url>> = BTreeMap::new();
    for location in reader.locations_by_cid(cid)? {
        let is_public = *public
            .entry(location.repo)
            .or_insert_with(|| is_public(profile, location.repo));
        if is_public {
            by_publisher
                .entry(location.did)
                .or_default()
                .insert(location.url);
        }
    }

    Ok(by_publisher
        .into_iter()
        .map(|(publisher, urls)| Record {
            addrs: urls.into_iter().map(|url| Addr { url }).collect(),
            publisher,
        })
        .collect())
}

/// Whether `rid` is in storage and public. Private repositories, and ones that
/// cannot be read, are never revealed.
fn is_public(profile: &Profile, rid: RepoId) -> bool {
    profile
        .storage
        .repository(rid)
        .ok()
        .and_then(|repo| repo.identity_doc().ok())
        .is_some_and(|doc| doc.visibility().is_public())
}

fn unavailable(message: &'static str) -> Response {
    (
        StatusCode::SERVICE_UNAVAILABLE,
        [
            (header::RETRY_AFTER, RETRY_AFTER.to_string()),
            (header::CACHE_CONTROL, "no-store".to_string()),
        ],
        message,
    )
        .into_response()
}

fn respond(records: Vec<Record>, format: Format) -> Response {
    let max_age = if records.is_empty() {
        MAX_AGE_EMPTY
    } else {
        MAX_AGE
    };
    let (content_type, body) = match format {
        Format::Json => (
            "application/json",
            serde_json::json!({ "locations": records }).to_string(),
        ),
        Format::Jsonl => (
            "application/jsonl",
            records
                .iter()
                .map(|record| serde_json::to_string(record).expect("records serialize") + "\n")
                .collect(),
        ),
    };
    (
        [
            (header::CONTENT_TYPE, content_type.to_string()),
            (header::CACHE_CONTROL, format!("public, max-age={max_age}")),
        ],
        body,
    )
        .into_response()
}

#[cfg(test)]
mod routes {
    use std::str::FromStr;

    use axum::http::StatusCode;
    use radicle::crypto::{Seed, SigningKey};
    use radicle::storage::WriteStorage;
    use radicle_artifact::Releases;
    use serde_json::json;

    use super::*;
    use crate::test::{get, seed, DID, RID, RID_PRIVATE};

    /// A raw BLAKE3 CID (BDASL).
    const CID: &str = "bafkr4ihjtgc6jaulcccny3jhc3ezxfjdgnp4vvt23nf6qqlrhpk764ufbu";
    /// A blake3-hashseq CID, as a Radicle collection artifact has.
    const COLLECTION: &str = "bagaachraa4dqobyha4dqobyha4dqobyha4dqobyha4dqobyha4dqobyha4dq";
    const LOCATION: &str = "https://example.com/linux-amd64.tar.gz";
    const MIRROR: &str = "https://mirror.example.com/linux-amd64.tar.gz";

    fn app(profile: Arc<Profile>) -> Router {
        let cache_ready = CacheReadiness::default();
        cache_ready.set(|| true);
        router(profile, cache_ready)
    }

    /// Publish `urls` for `CID` in a new release on `rid`, then refresh the
    /// cache for `rid`, as the background refresher would.
    fn publish(profile: &Profile, rid: &str, urls: &[&str]) {
        let signer = SigningKey::from_seed(Seed::new([0xff; 32]));
        let rid = RepoId::from_str(rid).unwrap();
        let repo = profile.storage.repository_mut(rid).unwrap();
        let (_, head) = repo.head().unwrap();
        let mut releases = Releases::open(&repo).unwrap();
        let mut release = releases.create(head, None, &signer).unwrap();
        let cid = Cid::from_str(CID).unwrap();
        release
            .register_artifact(cid, "linux-amd64".into(), &signer)
            .unwrap();
        for url in urls {
            release
                .add_location(cid, Url::parse(url).unwrap(), &signer)
                .unwrap();
        }
        cache::Writer::open(&profile.storage, cache_db_path(profile.cobs()))
            .unwrap()
            .refresh(rid)
            .unwrap();
    }

    #[test]
    fn parse_cid_accepts_dasl_bdasl_and_collections() {
        // DASL: raw + SHA-256.
        assert!(parse_cid("bafkreia22ceshhuvljrww4xg6hvsjvgfbsweyzbkhgpcza4aeuxa7a67me").is_some());
        // BDASL: raw + BLAKE3.
        assert!(parse_cid(CID).is_some());
        // A Radicle collection: blake3-hashseq + BLAKE3.
        let collection = parse_cid(COLLECTION).unwrap();
        assert_eq!(collection.as_inner().codec(), CODEC_BLAKE3_HASHSEQ);
    }

    #[test]
    fn parse_cid_rejects_non_dasl() {
        // dag-pb, as IPFS UnixFS uses.
        assert!(parse_cid("bafybeigdyrzt5sfp7udm7hu76uh7y26nf3efuylqabf3oclgtqy55fbzdi").is_none());
        // CIDv0.
        assert!(parse_cid("QmYwAPJzv5CZsnA625s3Xf2nemtYgPpHdWEz79ojWnPbdG").is_none());
        // Uppercase base32: valid, but not the canonical string.
        assert!(parse_cid(&CID.to_uppercase()).is_none());
        assert!(parse_cid("not-a-cid").is_none());
    }

    #[tokio::test]
    async fn test_fisl_locations_json() {
        let tmp = tempfile::tempdir().unwrap();
        let profile = seed(tmp.path()).profile().clone();
        publish(&profile, RID, &[LOCATION, MIRROR]);
        let app = app(profile);

        let response = get(&app, format!("/routing/locations/{CID}/json")).await;
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(response.headers()[header::CONTENT_TYPE], "application/json");
        assert_eq!(
            response.headers()[header::CACHE_CONTROL],
            "public, max-age=60"
        );
        assert_eq!(
            response.json().await,
            json!({
                "locations": [{
                    "addrs": [{ "url": LOCATION }, { "url": MIRROR }],
                    "publisher": DID,
                }]
            })
        );
    }

    #[tokio::test]
    async fn test_fisl_locations_jsonl() {
        let tmp = tempfile::tempdir().unwrap();
        let profile = seed(tmp.path()).profile().clone();
        publish(&profile, RID, &[LOCATION]);
        let app = app(profile);

        let response = get(&app, format!("/routing/locations/{CID}/jsonl")).await;
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(
            response.headers()[header::CONTENT_TYPE],
            "application/jsonl"
        );
        let body = String::from_utf8(response.body().await.to_vec()).unwrap();
        let lines: Vec<_> = body.lines().collect();
        assert_eq!(lines.len(), 1);
        let record: serde_json::Value = serde_json::from_str(lines[0]).unwrap();
        assert_eq!(record["addrs"], json!([{ "url": LOCATION }]));
    }

    #[tokio::test]
    async fn test_fisl_unknown_cid_is_empty() {
        let tmp = tempfile::tempdir().unwrap();
        let profile = seed(tmp.path()).profile().clone();
        // The refresher creates the cache before it is ready.
        cache::Writer::open(&profile.storage, cache_db_path(profile.cobs())).unwrap();
        let app = app(profile);

        let response = get(&app, format!("/routing/locations/{CID}/json")).await;
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(
            response.headers()[header::CACHE_CONTROL],
            "public, max-age=5"
        );
        assert_eq!(response.json().await, json!({ "locations": [] }));

        let response = get(&app, format!("/routing/locations/{CID}/jsonl")).await;
        assert_eq!(response.status(), StatusCode::OK);
        assert!(response.body().await.is_empty());
    }

    #[tokio::test]
    async fn test_fisl_hides_private_repos() {
        let tmp = tempfile::tempdir().unwrap();
        let profile = seed(tmp.path()).profile().clone();
        publish(&profile, RID_PRIVATE, &[LOCATION]);
        let app = app(profile);

        let response = get(&app, format!("/routing/locations/{CID}/json")).await;
        assert_eq!(response.json().await, json!({ "locations": [] }));
    }

    #[tokio::test]
    async fn test_fisl_unavailable_until_cache_ready() {
        let tmp = tempfile::tempdir().unwrap();
        let profile = seed(tmp.path()).profile().clone();
        publish(&profile, RID, &[LOCATION]);
        let cache_ready = CacheReadiness::default();
        let app = router(profile.clone(), cache_ready.clone());

        let response = get(&app, format!("/routing/locations/{CID}/json")).await;
        assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
        assert_eq!(response.headers()[header::RETRY_AFTER], "30");
        assert_eq!(response.headers()[header::CACHE_CONTROL], "no-store");

        // Before the first sweep ends, the refresher reports not ready.
        let ready = Arc::new(std::sync::atomic::AtomicBool::new(false));
        cache_ready.set({
            let ready = ready.clone();
            move || ready.load(std::sync::atomic::Ordering::Relaxed)
        });
        let response = get(&app, format!("/routing/locations/{CID}/json")).await;
        assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);

        ready.store(true, std::sync::atomic::Ordering::Relaxed);
        let response = get(&app, format!("/routing/locations/{CID}/json")).await;
        assert_eq!(response.status(), StatusCode::OK);
    }

    #[tokio::test]
    async fn test_fisl_unavailable_without_cache() {
        let tmp = tempfile::tempdir().unwrap();
        let profile = seed(tmp.path()).profile().clone();
        let app = app(profile.clone());

        // A missing cache is not created by a lookup.
        let response = get(&app, format!("/routing/locations/{CID}/json")).await;
        assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
        assert_eq!(response.headers()[header::RETRY_AFTER], "30");
        assert_eq!(response.headers()[header::CACHE_CONTROL], "no-store");
        assert!(!cache_db_path(profile.cobs()).exists());

        // A directory cannot be opened as the cache database.
        std::fs::create_dir_all(cache_db_path(profile.cobs())).unwrap();
        let response = get(&app, format!("/routing/locations/{CID}/json")).await;
        assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
    }

    #[tokio::test]
    async fn test_fisl_errors_and_redirect() {
        let tmp = tempfile::tempdir().unwrap();
        let app = app(seed(tmp.path()).profile().clone());

        let response = get(&app, "/routing/locations/not-a-cid/json").await;
        assert_eq!(response.status(), StatusCode::BAD_REQUEST);

        let response = get(&app, format!("/routing/locations/{CID}/xml")).await;
        assert_eq!(response.status(), StatusCode::NOT_FOUND);

        let response = get(&app, format!("/routing/locations/{CID}")).await;
        assert_eq!(response.status(), StatusCode::PERMANENT_REDIRECT);
        assert_eq!(response.headers()[header::LOCATION], format!("{CID}/json"));

        // A decoded segment must not become an off-host redirect.
        let response = get(&app, "/routing/locations/%2F%2Fevil.example.com").await;
        assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    }
}
