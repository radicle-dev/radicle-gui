use std::process::{Child, Command};
use std::str::FromStr;
use std::sync::Arc;
use std::time::{Duration, Instant};

use radicle::identity::{Did, RepoId};
use radicle::issue::cache::Issues as _;
use radicle::patch::cache::Patches as _;
use radicle::storage::{ReadRepository as _, ReadStorage as _};

use crate::config::Config;
use crate::index::repo::DocumentKey;
use crate::index::{Indexes, cob, release, repo};
use crate::indexer::Indexer;
use crate::indexer::build;
use crate::query::{
    CROP_MARKER, CobFilter, CobKind, MARK_CLOSE, MARK_OPEN, ReleaseView, SearchClient, SearchError,
    SortField,
};

struct LiveMeili {
    child: Child,
    pub url: String,
    _dir: tempfile::TempDir,
}

impl LiveMeili {
    fn spawn() -> LiveMeili {
        let bin = std::env::var("RADICLE_SEARCH_TEST_MEILI_BIN").unwrap_or_else(|_| {
            let release = include_str!("../../../tests/support/meilisearch-release")
                .trim()
                .to_string();
            format!(
                "{}/../../tests/tmp/bin/meilisearch/{release}/meilisearch",
                env!("CARGO_MANIFEST_DIR")
            )
        });
        let dir = tempfile::tempdir().unwrap();
        let port = free_port();
        let child = Command::new(&bin)
            .args([
                "--http-addr",
                &format!("127.0.0.1:{port}"),
                "--db-path",
                dir.path().join("db").to_str().unwrap(),
                "--no-analytics",
            ])
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .expect("meilisearch binary not found; run ./scripts/install-binaries");
        let url = format!("http://127.0.0.1:{port}");
        wait_for_health(&url);
        LiveMeili {
            child,
            url,
            _dir: dir,
        }
    }
}

impl Drop for LiveMeili {
    fn drop(&mut self) {
        self.child.kill().ok();
        self.child.wait().ok();
    }
}

fn free_port() -> u16 {
    std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

fn wait_for_health(url: &str) {
    for _ in 0..100 {
        if std::net::TcpStream::connect(url.trim_start_matches("http://")).is_ok() {
            return;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    panic!("meilisearch did not become healthy at {url}");
}

/// A [`Config`] pointing at `meili_url`, with an empty index prefix and the
/// same rescan/reconnect/batch durations as [`Config::from_env`]'s defaults
/// (unused by the paths these tests exercise).
fn config_with(meili_url: &str) -> Config {
    Config {
        meili_url: meili_url.to_string(),
        meili_key: None,
        index_prefix: String::new(),
        rescan_interval: Duration::from_secs(3600),
        reconnect_backoff: Duration::from_secs(5),
        batch_interval: Duration::from_secs(30),
        task_poll_interval: Duration::from_millis(50),
        task_timeout: Duration::from_secs(5),
    }
}

/// A deterministic [`RepoId`] built from a synthetic Oid (`radicle`'s own
/// `From<Oid> for RepoId`, fed 20 bytes derived from `i`) rather than an
/// actual git object -- fine for tests that only need distinct, valid rids.
fn synthetic_rid(i: u64) -> RepoId {
    let mut bytes = [0u8; radicle::git::Oid::LEN_SHA1];
    bytes[..8].copy_from_slice(&i.to_be_bytes());
    RepoId::from(radicle::git::Oid::from_sha1(bytes))
}

/// Poll `condition` at 100ms intervals until it returns `true` or `timeout`
/// elapses, returning whether it succeeded. Meilisearch's write tasks are
/// async server-side, so tests wait for them to land rather than assuming
/// synchronous consistency.
async fn poll_until<F, Fut>(timeout: Duration, mut condition: F) -> bool
where
    F: FnMut() -> Fut,
    Fut: std::future::Future<Output = bool>,
{
    let deadline = Instant::now() + timeout;
    loop {
        if condition().await {
            return true;
        }
        if Instant::now() >= deadline {
            return false;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

fn cob_docs(
    profile: &radicle::Profile,
    repo: &radicle::storage::git::Repository,
    rid: RepoId,
) -> (
    Vec<cob::Document>,
    Vec<cob::Document>,
    Vec<release::Document>,
) {
    let issues = profile.issues(repo).expect("open issue cache");
    let issue_docs: Vec<cob::Document> = issues
        .list()
        .expect("list issues")
        .filter_map(|r| r.ok())
        .map(|(id, issue)| build::issue_document(rid, &id, &issue))
        .collect();
    let patches = profile.patches(repo).expect("open patch cache");
    let patch_docs: Vec<cob::Document> = patches
        .list()
        .expect("list patches")
        .filter_map(|r| r.ok())
        .map(|(id, patch)| build::patch_document(rid, &id, &patch))
        .collect();
    let doc_at = repo.identity_doc().expect("read identity doc");
    let release_docs = build::release_documents(rid, repo, doc_at.delegates());
    (issue_docs, patch_docs, release_docs)
}

/// Build the fixture, connect real [`Indexes`] to `meili`, and upsert every
/// document type through the same builders [`Indexer`] uses. Returns a
/// read-only [`SearchClient`] once the fixture's repo document is
/// confirmed present (Meilisearch's upsert tasks complete asynchronously).
async fn seeded_client(
    meili: &LiveMeili,
) -> (tempfile::TempDir, radicle::Profile, RepoId, SearchClient) {
    let (tmp, profile, rid) = crate::test::fixture();
    {
        use radicle::storage::WriteStorage as _;
        let signer = radicle::crypto::SigningKey::from_seed(radicle::crypto::Seed::new([0xff; 32]));
        let repo = profile
            .storage
            .repository_mut(rid)
            .expect("open fixture repo for writing");
        let (_, head) = repo.head().expect("fixture head");
        let mut releases = radicle_artifact::Releases::open(&repo).expect("open release store");
        let mut release = releases
            .create(head, None, &signer)
            .expect("create release");
        let cid = radicle_artifact::Cid::from_str(
            "bafybeigdyrzt5sfp7udm7hu76uh7y26nf3efuylqabf3oclgtqy55fbzdi",
        )
        .expect("valid cid");
        release
            .register_artifact(cid, "linux-amd64".to_string(), &signer)
            .expect("register artifact");
    }
    let config = config_with(&meili.url);
    let indexes = Indexes::connect(&config).expect("connect to meilisearch");
    indexes
        .configure_all_with_retry()
        .await
        .expect("configure indexes");

    let db = profile.database().expect("open node database");
    let repo = profile.storage.repository(rid).expect("open fixture repo");
    let doc_at = repo.identity_doc().expect("read identity doc");
    let repo_doc = build::document(&profile, &db, rid, &doc_at.doc)
        .expect("build repo document")
        .expect("fixture repo document is public");
    let (issue_docs, patch_docs, release_docs) = cob_docs(&profile, &repo, rid);

    indexes
        .repos
        .upsert(std::slice::from_ref(&repo_doc), repo::Document::PRIMARY_KEY)
        .await
        .expect("upsert repo doc");
    indexes
        .issues
        .upsert(&issue_docs, cob::Document::PRIMARY_KEY)
        .await
        .expect("upsert issue docs");
    indexes
        .patches
        .upsert(&patch_docs, cob::Document::PRIMARY_KEY)
        .await
        .expect("upsert patch docs");
    indexes
        .releases
        .upsert(&release_docs, release::Document::PRIMARY_KEY)
        .await
        .expect("upsert release docs");

    let client = SearchClient::new(&meili.url, None, "", Duration::from_secs(5))
        .expect("construct search client");
    let ready = poll_until(Duration::from_secs(10), || {
        let client = client.clone();
        async move {
            let repo_ready = matches!(
                client.sorted_rids(SortField::SeedingCount, 0, 10).await,
                Ok(rids) if rids == vec![rid]
            );
            let issue_ready = matches!(
                client.search_cobs(CobKind::Issues, rid, "", CobFilter::default(), 0, 10).await,
                Ok(hits) if hits.len() == 1
            );
            let patch_ready = matches!(
                client.search_cobs(CobKind::Patches, rid, "", CobFilter::default(), 0, 10).await,
                Ok(hits) if hits.len() == 1
            );
            let release_ready = matches!(
                client.search_releases(rid, "", ReleaseView::default(), 0, 10).await,
                Ok(hits) if hits.len() == 1
            );
            repo_ready && issue_ready && patch_ready && release_ready
        }
    })
    .await;
    assert!(
        ready,
        "fixture repo/issue/patch/release docs did not appear in the index within 10s"
    );

    (tmp, profile, rid, client)
}

#[tokio::test]
#[ignore]
async fn live_filters_and_reads() {
    let meili = LiveMeili::spawn();
    let (_tmp, profile, rid, client) = seeded_client(&meili).await;

    let did = Did::from(profile.public_key);
    let in_state = |state: &'static str| CobFilter {
        state: Some(state),
        ..Default::default()
    };

    let open = client
        .search_cobs(CobKind::Issues, rid, "", in_state("open"), 0, 10)
        .await
        .unwrap();
    assert_eq!(open.len(), 1);
    assert_eq!(open[0].doc.title, "Issue #1");

    let closed = client
        .search_cobs(CobKind::Issues, rid, "", in_state("closed"), 0, 10)
        .await
        .unwrap();
    assert_eq!(closed.len(), 0);

    let hits = client
        .search_cobs(
            CobKind::Issues,
            rid,
            "everyone",
            CobFilter {
                state: Some("open"),
                ..Default::default()
            },
            0,
            10,
        )
        .await
        .unwrap();
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].doc.title, "Issue #1");

    let typo = client
        .search_cobs(CobKind::Issues, rid, "hallo", CobFilter::default(), 0, 10)
        .await
        .unwrap();
    assert_eq!(typo.len(), 1);
    let formatted = typo[0].formatted.as_ref().expect("formatted payload");
    let description = formatted.text("description").expect("description");
    assert!(
        description.contains(MARK_OPEN) && description.contains(MARK_CLOSE),
        "no sentinels in {description:?}"
    );

    let phrase = client
        .search_cobs(
            CobKind::Issues,
            rid,
            "hello everyone",
            CobFilter::default(),
            0,
            10,
        )
        .await
        .unwrap();
    assert_eq!(phrase.len(), 1);

    let misses = client
        .search_cobs(CobKind::Issues, rid, "zzz", CobFilter::default(), 0, 10)
        .await
        .unwrap();
    assert!(misses.is_empty());

    let other = Did::from_str("did:key:z6MkkfM3tPXNPrPevKr3uSiQtHPuwnNhu2yUVjgd2jXVsVz5").unwrap();
    let by_author = |author: Did| CobFilter {
        author: Some(author),
        ..Default::default()
    };
    let by_assignee = |assignee: Did| CobFilter {
        assignee: Some(assignee),
        ..Default::default()
    };
    let by_label = |label: &'static str| CobFilter {
        label: Some(label),
        ..Default::default()
    };

    let hits = client
        .search_cobs(CobKind::Issues, rid, "", by_author(did), 0, 10)
        .await
        .unwrap();
    assert_eq!(hits.len(), 1);
    let hits = client
        .search_cobs(CobKind::Issues, rid, "", by_author(other), 0, 10)
        .await
        .unwrap();
    assert!(hits.is_empty());

    let hits = client
        .search_cobs(CobKind::Issues, rid, "", by_assignee(did), 0, 10)
        .await
        .unwrap();
    assert_eq!(hits.len(), 1);
    let hits = client
        .search_cobs(CobKind::Issues, rid, "", by_assignee(other), 0, 10)
        .await
        .unwrap();
    assert!(hits.is_empty());

    let hits = client
        .search_cobs(CobKind::Issues, rid, "", by_label("bug"), 0, 10)
        .await
        .unwrap();
    assert_eq!(hits.len(), 1);
    let hits = client
        .search_cobs(CobKind::Patches, rid, "", by_label("bug"), 0, 10)
        .await
        .unwrap();
    assert_eq!(hits.len(), 1);
    let hits = client
        .search_cobs(CobKind::Issues, rid, "", by_label("feature"), 0, 10)
        .await
        .unwrap();
    assert!(hits.is_empty());

    let hits = client
        .search_cobs(CobKind::Issues, rid, "zzz", by_author(did), 0, 10)
        .await
        .unwrap();
    assert!(hits.is_empty());

    // "hallo-worlx" is a real 1-character-typo of "hello-world" on both
    // words -- unlike the brief's "helo-wrld", it stays at/above
    // Meilisearch's default minWordSizeForTypos (5 chars), so it actually
    // exercises typo tolerance instead of silently matching zero terms.
    let hits = client.search_by_query("hallo-worlx", 0, 10).await.unwrap();
    assert_eq!(hits, vec![rid]);
}

#[tokio::test]
#[ignore]
async fn live_formatted_arrays_and_crop() {
    let meili = LiveMeili::spawn();
    let (_tmp, profile, rid, client) = seeded_client(&meili).await;
    let config = config_with(&meili.url);
    let indexes = Indexes::connect(&config).expect("connect to meilisearch");

    let did = Did::from(profile.public_key);
    let title = "lorem ipsum dolor sit amet consectetur adipiscing elit sed do \
        quokka eiusmod tempor incididunt ut labore et dolore magna aliqua ut \
        enim ad minim veniam quis nostrud exercitation ullamco laboris nisi \
        ut aliquip ex ea commodo consequat duis aute irure dolor in \
        reprehenderit voluptate velit"
        .to_string();
    let commented = "lorem ipsum dolor sit amet consectetur adipiscing elit sed \
        do eiusmod tempor incididunt ut labore et dolore magna aliqua ut enim \
        ad quokka minim veniam quis nostrud exercitation ullamco laboris nisi \
        ut aliquip ex ea commodo consequat duis aute irure dolor in \
        reprehenderit voluptate velit"
        .to_string();
    assert!(title.split_whitespace().count() > 40);
    assert!(commented.split_whitespace().count() > 40);

    let doc = cob::Document {
        v: crate::index::SCHEMA_VERSION,
        id: cob::doc_id(rid, "quokka-fixture"),
        rid,
        cob_id: "quokka-fixture".to_string(),
        state: "open".to_string(),
        timestamp: crate::test::TIMESTAMP as i64,
        title,
        description: "A short description with no unusual terms at all.".to_string(),
        comments: vec![
            "Just a plain first comment with nothing special.".to_string(),
            commented,
        ],
        dids: vec![did],
        author_did: did,
        assignee_dids: vec![],
        labels: vec![],
    };
    indexes
        .issues
        .upsert(std::slice::from_ref(&doc), cob::Document::PRIMARY_KEY)
        .await
        .expect("upsert quokka fixture");

    let ready = poll_until(Duration::from_secs(10), || {
        let client = client.clone();
        async move {
            matches!(
                client
                    .search_cobs(CobKind::Issues, rid, "quokka", CobFilter::default(), 0, 10)
                    .await,
                Ok(hits) if hits.len() == 1
            )
        }
    })
    .await;
    assert!(ready, "quokka fixture did not become searchable within 10s");

    let hits = client
        .search_cobs(CobKind::Issues, rid, "quokka", CobFilter::default(), 0, 10)
        .await
        .unwrap();
    assert_eq!(hits.len(), 1);
    let formatted = hits[0].formatted.as_ref().expect("formatted payload");

    let comments = formatted.array("comments").expect("comments array");
    assert_eq!(comments.len(), 2);
    assert!(
        !comments[0].contains(MARK_OPEN) && !comments[0].contains(MARK_CLOSE),
        "unexpected sentinel in {:?}",
        comments[0]
    );
    assert!(
        comments[1].contains(MARK_OPEN) && comments[1].contains(MARK_CLOSE),
        "no sentinels in {:?}",
        comments[1]
    );
    assert!(
        comments[1].contains(CROP_MARKER),
        "no crop marker in {:?}",
        comments[1]
    );

    let title = formatted.text("title").expect("formatted title");
    assert!(
        title.contains(MARK_OPEN) && title.contains(MARK_CLOSE),
        "no sentinels in {title:?}"
    );
    assert!(
        !title.contains(CROP_MARKER),
        "unexpected crop marker in {title:?}"
    );

    let description = formatted
        .text("description")
        .expect("formatted description");
    assert!(
        !description.contains(MARK_OPEN) && !description.contains(MARK_CLOSE),
        "unexpected sentinel in {description:?}"
    );
}

#[tokio::test]
#[ignore]
async fn live_release_reads() {
    let meili = LiveMeili::spawn();
    let (_tmp, profile, rid, client) = seeded_client(&meili).await;
    let did = Did::from(profile.public_key);

    let listed = client
        .search_releases(rid, "", ReleaseView::default(), 0, 10)
        .await
        .unwrap();
    assert_eq!(listed.len(), 1);
    assert!(listed[0].formatted.is_none());
    let listed = &listed[0].doc;
    assert_eq!(listed.title.as_deref(), Some("Second commit"));
    assert_eq!(listed.artifact_names, vec!["linux-amd64".to_string()]);
    assert_eq!(listed.dids, vec![did]);
    assert!(listed.creator_is_delegate);

    for q in ["amd64", "second commit", &did.to_string()] {
        let hits = client
            .search_releases(rid, q, ReleaseView::default(), 0, 10)
            .await
            .unwrap();
        assert_eq!(hits.len(), 1, "query {q:?} should hit the release");
    }
    let miss = client
        .search_releases(rid, "windows-arm64", ReleaseView::default(), 0, 10)
        .await
        .unwrap();
    assert!(miss.is_empty());
}

#[tokio::test]
#[ignore]
async fn live_sorts_page_past_the_search_cap() {
    const EXTRA: u64 = crate::index::MAX_TOTAL_HITS as u64 + 500;
    const DEEP: usize = crate::index::MAX_TOTAL_HITS + 400;

    let meili = LiveMeili::spawn();
    let (_tmp, profile, rid, client) = seeded_client(&meili).await;
    let config = config_with(&meili.url);
    let indexes = Indexes::connect(&config).expect("connect to meilisearch");

    let db = profile.database().expect("open node database");
    let doc_at = profile
        .storage
        .repository(rid)
        .and_then(|repo| repo.identity_doc())
        .expect("read identity doc");
    let template = build::document(&profile, &db, rid, &doc_at.doc)
        .expect("build repo document")
        .expect("fixture repo document is public");

    let synthetic: Vec<repo::Document> = (0..EXTRA)
        .map(|i| {
            let synthetic_rid = synthetic_rid(i);
            let mut doc = template.clone();
            doc.id = DocumentKey::new(synthetic_rid);
            doc.rid = synthetic_rid;
            doc.seeding_count = i;
            doc
        })
        .collect();
    indexes
        .repos
        .upsert(&synthetic, repo::Document::PRIMARY_KEY)
        .await
        .expect("upsert synthetic repo docs");

    let by_seeding = |offset, limit| {
        let client = client.clone();
        async move {
            client
                .sorted_rids(SortField::SeedingCount, offset, limit)
                .await
                .unwrap()
        }
    };
    let ready = poll_until(Duration::from_secs(60), || {
        let deep = by_seeding(DEEP, 50);
        async move { deep.await.len() == 50 }
    })
    .await;
    assert!(
        ready,
        "synthetic repo docs did not finish indexing within 60s"
    );

    let first_page = by_seeding(DEEP, 50).await;
    let second_page = by_seeding(DEEP + 50, 50).await;
    assert_eq!(first_page.len(), 50);
    assert_eq!(second_page.len(), 50);
    assert!(first_page.iter().all(|rid| !second_page.contains(rid)));
    let both_pages: Vec<RepoId> = first_page.into_iter().chain(second_page).collect();
    assert_eq!(by_seeding(DEEP, 100).await, both_pages);

    let shallow = client.search_by_query("", 0, 10).await.unwrap();
    assert_eq!(shallow.len(), 10);
    let too_deep = client.search_by_query("", DEEP, 50).await.unwrap_err();
    assert!(matches!(too_deep, SearchError::TooDeep), "{too_deep:?}");
}

#[tokio::test]
#[ignore]
async fn live_search_leaves_out_other_schema_versions() {
    let meili = LiveMeili::spawn();
    let (_tmp, profile, rid, client) = seeded_client(&meili).await;
    let config = config_with(&meili.url);
    let indexes = Indexes::connect(&config).expect("connect to meilisearch");

    let did = Did::from(profile.public_key);
    let doc = |v: u32, cob_id: &str| {
        serde_json::json!({
            "v": v,
            "id": cob::doc_id(rid, cob_id),
            "rid": rid.to_string(),
            "cobId": cob_id,
            "state": "open",
            "timestamp": 1,
            "title": "wombat",
            "description": "",
            "comments": [],
            "dids": [did.to_string()],
            "authorDid": did.to_string(),
            "assigneeDids": [],
            "labels": [],
        })
    };
    indexes
        .issues
        .upsert(
            &[
                doc(crate::index::SCHEMA_VERSION, "current"),
                doc(99, "other"),
            ],
            cob::Document::PRIMARY_KEY,
        )
        .await
        .expect("upsert raw documents");

    let ready = poll_until(Duration::from_secs(10), || {
        let client = client.clone();
        async move {
            matches!(
                client
                    .search_cobs(CobKind::Issues, rid, "wombat", CobFilter::default(), 0, 10)
                    .await,
                Ok(hits) if !hits.is_empty()
            )
        }
    })
    .await;
    assert!(ready, "raw documents did not appear within 10s");

    for q in ["wombat", ""] {
        let hits = client
            .search_cobs(CobKind::Issues, rid, q, CobFilter::default(), 0, 10)
            .await
            .unwrap();
        assert!(
            hits.iter().all(|hit| hit.doc.cob_id != "other"),
            "query {q:?} returned a document of another schema version"
        );
        assert!(hits.iter().any(|hit| hit.doc.cob_id == "current"), "{q:?}");
    }
}

#[tokio::test]
#[ignore]
async fn live_unseed_purges() {
    let meili = LiveMeili::spawn();
    let (_tmp, profile, rid) = crate::test::fixture();
    let config = config_with(&meili.url);
    let indexes = Indexes::connect(&config).expect("connect to meilisearch");
    indexes
        .configure_all_with_retry()
        .await
        .expect("configure indexes");

    let profile = Arc::new(profile);
    let indexer = Indexer::new(profile.clone(), Arc::new(indexes), config);
    indexer.reindex(rid).await.expect("initial reindex");

    let client = SearchClient::new(&meili.url, None, "", Duration::from_secs(5))
        .expect("construct search client");
    let seeded = poll_until(Duration::from_secs(10), || {
        let client = client.clone();
        async move {
            let repo_present = matches!(
                client.sorted_rids(SortField::SeedingCount, 0, 10).await,
                Ok(rids) if rids.contains(&rid)
            );
            let issue_present = matches!(
                client.search_cobs(CobKind::Issues, rid, "", CobFilter::default(), 0, 10).await,
                Ok(hits) if hits.len() == 1
            );
            repo_present && issue_present
        }
    })
    .await;
    assert!(
        seeded,
        "reindex did not populate repo/issue docs within 10s"
    );

    profile
        .policies_mut()
        .expect("open policy store")
        .unseed(&rid)
        .expect("unseed fixture repo");

    indexer.reindex(rid).await.expect("reindex after unseed");

    let purged = poll_until(Duration::from_secs(10), || {
        let client = client.clone();
        async move {
            let repo_gone = matches!(
                client.sorted_rids(SortField::SeedingCount, 0, 10).await,
                Ok(rids) if !rids.contains(&rid)
            );
            let issues_gone = matches!(
                client.search_cobs(CobKind::Issues, rid, "", CobFilter::default(), 0, 10).await,
                Ok(hits) if hits.is_empty()
            );
            repo_gone && issues_gone
        }
    })
    .await;
    assert!(purged, "unseed did not purge repo/issue docs within 10s");
}

#[tokio::test]
#[ignore]
async fn live_error_mapping() {
    let meili = LiveMeili::spawn();

    let tight = SearchClient::new(&meili.url, None, "", Duration::from_nanos(1))
        .expect("construct search client");
    let err = tight
        .sorted_rids(SortField::SeedingCount, 0, 10)
        .await
        .unwrap_err();
    assert!(matches!(err, SearchError::Timeout), "{err:?}");

    let sane = SearchClient::new(&meili.url, None, "", Duration::from_secs(5))
        .expect("construct search client");
    drop(meili);
    let err = sane
        .sorted_rids(SortField::SeedingCount, 0, 10)
        .await
        .unwrap_err();
    assert!(matches!(err, SearchError::Meili(_)), "{err:?}");
}
