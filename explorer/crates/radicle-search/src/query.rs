use std::time::Duration;

use meilisearch_sdk::client::Client;
use meilisearch_sdk::documents::DocumentsQuery;
use meilisearch_sdk::indexes;
use meilisearch_sdk::search::Selectors;
use serde::Deserialize;
use thiserror::Error;

use radicle::identity::{Did, RepoId};
use radicle_artifact::trust::Scope;

use crate::index::repo;
use crate::index::{cob, release};

#[derive(Debug, Error)]
pub enum SearchError {
    #[error("search query timed out")]
    Timeout,
    #[error(
        "search reaches past the first {} results",
        crate::index::MAX_TOTAL_HITS
    )]
    TooDeep,
    #[error("meilisearch error: {0}")]
    Meili(#[from] meilisearch_sdk::errors::Error),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CobKind {
    Issues,
    Patches,
}

impl CobKind {
    pub fn base(self) -> &'static str {
        match self {
            Self::Issues => "issues",
            Self::Patches => "patches",
        }
    }
}

pub(crate) fn index_uid(prefix: &str, base: &str) -> String {
    format!("{prefix}{base}")
}

/// Meilisearch's search route returns nothing past `maxTotalHits`, which a
/// caller cannot tell from the end of the results.
pub fn ensure_searchable(offset: usize, limit: usize) -> Result<(), SearchError> {
    if offset.saturating_add(limit) > crate::index::MAX_TOTAL_HITS {
        Err(SearchError::TooDeep)
    } else {
        Ok(())
    }
}

/// The documents of a page that this reader can use. One written under
/// another schema version, or not shaped like `D`, is logged and left out, so
/// that it does not fail the documents next to it.
pub(crate) fn usable_docs<D: serde::de::DeserializeOwned>(
    index: &str,
    docs: impl IntoIterator<Item = serde_json::Value>,
) -> Vec<D> {
    docs.into_iter()
        .filter_map(|doc| usable_doc(index, doc))
        .collect()
}

/// The hits of a search page that this reader can use, like [`usable_docs`],
/// each with Meilisearch's formatted view of it.
fn usable_hits<D: serde::de::DeserializeOwned>(
    index: &str,
    hits: Vec<meilisearch_sdk::search::SearchResult<serde_json::Value>>,
) -> Vec<Hit<D>> {
    hits.into_iter()
        .filter_map(|hit| {
            Some(Hit {
                doc: usable_doc(index, hit.result)?,
                formatted: hit.formatted_result.map(Formatted::new),
            })
        })
        .collect()
}

fn unformatted<D>(docs: Vec<D>) -> Vec<Hit<D>> {
    docs.into_iter()
        .map(|doc| Hit {
            doc,
            formatted: None,
        })
        .collect()
}

fn usable_doc<D: serde::de::DeserializeOwned>(index: &str, doc: serde_json::Value) -> Option<D> {
    let id = doc.get("id").map(ToString::to_string).unwrap_or_default();
    let expected = u64::from(crate::index::SCHEMA_VERSION);
    let version = doc.get("v").and_then(serde_json::Value::as_u64);
    if version != Some(expected) {
        tracing::warn!(
            "skipping {index} document {id}: schema version {version:?}, expected {expected}"
        );
        return None;
    }
    serde_json::from_value(doc)
        .inspect_err(|e| tracing::warn!("skipping {index} document {id}: {e}"))
        .ok()
}

#[derive(Debug, Clone, Copy)]
pub enum SortField {
    HeadCommitterTime,
    SeedingCount,
}

impl SortField {
    fn field(self) -> &'static str {
        match self {
            Self::HeadCommitterTime => repo::FIELD_HEAD_COMMITTER_TIME,
            Self::SeedingCount => repo::FIELD_SEEDING_COUNT,
        }
    }
}

pub(crate) fn eq_filter(field: &str, value: impl std::fmt::Display) -> String {
    format!("{field} = \"{value}\"")
}

/// Marker Meilisearch wraps around matched terms. A private-use character rather than
/// markup, so it survives JSON transport and is unlikely to appear in document text
/// (private-use code points are used by icon fonts such as Nerd Fonts).
pub const MARK_OPEN: &str = "\u{E000}";
/// Closing counterpart of [`MARK_OPEN`].
pub const MARK_CLOSE: &str = "\u{E001}";
/// Marker Meilisearch puts at a cropped edge.
pub const CROP_MARKER: &str = "…";

const CROP_LENGTH: usize = 40;

/// Meilisearch's `_formatted` payload for one hit: the requested fields with
/// matches wrapped in [`MARK_OPEN`]/[`MARK_CLOSE`] and cropped fields already
/// windowed.
#[derive(Debug, Clone)]
pub struct Formatted(serde_json::Map<String, serde_json::Value>);

impl Formatted {
    pub fn new(map: serde_json::Map<String, serde_json::Value>) -> Self {
        Self(map)
    }

    pub fn text(&self, field: &str) -> Option<&str> {
        self.0.get(field)?.as_str()
    }

    pub fn array(&self, field: &str) -> Option<Vec<&str>> {
        Some(
            self.0
                .get(field)?
                .as_array()?
                .iter()
                .filter_map(|v| v.as_str())
                .collect(),
        )
    }
}

/// A search hit: the stored document plus Meilisearch's formatted view of it.
#[derive(Debug, Clone)]
pub struct Hit<T> {
    pub doc: T,
    pub formatted: Option<Formatted>,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct CobFilter<'a> {
    pub state: Option<&'a str>,
    pub author: Option<Did>,
    pub assignee: Option<Did>,
    pub label: Option<&'a str>,
}

pub(crate) fn cob_search_filter(rid: RepoId, filter: &CobFilter<'_>) -> String {
    let mut clauses = vec![eq_filter("rid", rid)];
    if let Some(state) = filter.state {
        clauses.push(eq_filter("state", state));
    }
    if let Some(author) = filter.author {
        clauses.push(eq_filter("authorDid", author));
    }
    if let Some(assignee) = filter.assignee {
        clauses.push(eq_filter("assigneeDids", assignee));
    }
    if let Some(label) = filter.label {
        clauses.push(eq_filter("labels", label));
    }
    clauses.join(" AND ")
}

/// Which releases a listing shows, as radicle-artifact's `Filters` decide
/// for a node without a local user: `scope` picks releases by whether a
/// delegate created them, and those with every artifact redacted by a trusted
/// party are left out unless `include_redacted` is set.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ReleaseView {
    pub scope: Scope,
    pub include_redacted: bool,
}

pub(crate) fn release_filter(rid: RepoId, view: ReleaseView) -> String {
    let mut clauses = vec![eq_filter("rid", rid)];
    match view.scope {
        Scope::Trusted => clauses.push("creatorIsDelegate = true".to_string()),
        Scope::Untrusted => clauses.push("creatorIsDelegate = false".to_string()),
        Scope::All => {}
    }
    if !view.include_redacted {
        clauses.push("redacted = false".to_string());
    }
    clauses.join(" AND ")
}

fn rids(docs: Vec<serde_json::Value>) -> Vec<RepoId> {
    docs.iter()
        .filter_map(|doc| doc.get("rid")?.as_str()?.parse().ok())
        .collect()
}

/// A read-only Meilisearch client over the four indexes radicle-search
/// publishes. Document construction lives in the indexer; this client
/// only reads.
#[derive(Clone)]
pub struct SearchClient {
    repos: indexes::Index,
    issues: indexes::Index,
    patches: indexes::Index,
    releases: indexes::Index,
    query_timeout: Duration,
}

#[derive(Deserialize)]
struct RidHit {
    rid: String,
}

impl SearchClient {
    pub fn new(
        url: &str,
        api_key: Option<&str>,
        index_prefix: &str,
        query_timeout: Duration,
    ) -> Result<Self, SearchError> {
        let client = Client::new(url, api_key)?;
        Ok(Self {
            repos: client.index(index_uid(index_prefix, "repos")),
            issues: client.index(index_uid(index_prefix, "issues")),
            patches: client.index(index_uid(index_prefix, "patches")),
            releases: client.index(index_uid(index_prefix, "releases")),
            query_timeout,
        })
    }

    fn cob_index(&self, kind: CobKind) -> &indexes::Index {
        match kind {
            CobKind::Issues => &self.issues,
            CobKind::Patches => &self.patches,
        }
    }

    /// Return a sorted, paginated list of RIDs.
    pub async fn sorted_rids(
        &self,
        sort: SortField,
        offset: usize,
        limit: usize,
    ) -> Result<Vec<RepoId>, SearchError> {
        let sort_clause = format!("{}:desc", sort.field());
        let docs = self
            .page(&self.repos, None, &sort_clause, &["rid"], offset, limit)
            .await?;
        Ok(rids(docs))
    }

    async fn run<T, F>(&self, fut: F) -> Result<T, SearchError>
    where
        F: std::future::Future<Output = Result<T, meilisearch_sdk::errors::Error>>,
    {
        tokio::time::timeout(self.query_timeout, fut)
            .await
            .map_err(|_| SearchError::Timeout)?
            .map_err(SearchError::from)
    }

    /// A page of documents in `sort` order, read through the documents route:
    /// unlike the search route it has no cap on how deep a page may be.
    async fn page(
        &self,
        index: &indexes::Index,
        filter: Option<&str>,
        sort: &str,
        fields: &[&str],
        offset: usize,
        limit: usize,
    ) -> Result<Vec<serde_json::Value>, SearchError> {
        let mut query = DocumentsQuery::new(index);
        query
            .with_sort([sort])
            .with_offset(offset)
            .with_limit(limit);
        if !fields.is_empty() {
            query.with_fields(fields.iter().copied());
        }
        if let Some(filter) = filter {
            query.with_filter(filter);
        }
        let page = self
            .run(index.get_documents_with::<serde_json::Value>(&query))
            .await?;
        Ok(page.results)
    }

    /// Free-text search by name / description. Meilisearch ranks by its
    /// built-in relevance rules (typo-tolerant prefix match); ties — and
    /// the empty-query case — fall back to seedingCount desc.
    pub async fn search_by_query(
        &self,
        query: &str,
        offset: usize,
        limit: usize,
    ) -> Result<Vec<RepoId>, SearchError> {
        ensure_searchable(offset, limit)?;
        let sort_clause = format!("{}:desc", repo::FIELD_SEEDING_COUNT);
        let sort_attrs = [sort_clause.as_str()];
        let attrs = ["rid"];

        let mut search = self.repos.search();
        search
            .with_query(query)
            .with_sort(&sort_attrs)
            .with_offset(offset)
            .with_limit(limit)
            .with_attributes_to_retrieve(Selectors::Some(&attrs));

        let result = tokio::time::timeout(self.query_timeout, search.execute::<RidHit>())
            .await
            .map_err(|_| SearchError::Timeout)??;

        let rids = result
            .hits
            .into_iter()
            .filter_map(|hit| hit.result.rid.parse::<RepoId>().ok())
            .collect();
        Ok(rids)
    }

    pub async fn search_cobs(
        &self,
        kind: CobKind,
        rid: RepoId,
        q: &str,
        filter: CobFilter<'_>,
        offset: usize,
        limit: usize,
    ) -> Result<Vec<Hit<cob::Document>>, SearchError> {
        let index = self.cob_index(kind);
        let filter = cob_search_filter(rid, &filter);
        if q.is_empty() {
            let docs = self
                .page(index, Some(&filter), "timestamp:desc", &[], offset, limit)
                .await?;
            return Ok(unformatted(usable_docs(kind.base(), docs)));
        }
        ensure_searchable(offset, limit)?;
        let sort = ["timestamp:desc"];
        let highlight = ["title", "description", "comments"];
        let crop: [(&str, Option<usize>); 2] = [("description", None), ("comments", None)];
        let mut query = index.search();
        query
            .with_query(q)
            .with_attributes_to_highlight(Selectors::Some(&highlight))
            .with_highlight_pre_tag(MARK_OPEN)
            .with_highlight_post_tag(MARK_CLOSE)
            .with_attributes_to_crop(Selectors::Some(&crop))
            .with_crop_length(CROP_LENGTH)
            .with_crop_marker(CROP_MARKER)
            .with_filter(&filter)
            .with_sort(&sort)
            .with_offset(offset)
            .with_limit(limit);
        let result = self.run(query.execute::<serde_json::Value>()).await?;
        Ok(usable_hits(kind.base(), result.hits))
    }

    async fn list_releases(
        &self,
        rid: RepoId,
        view: ReleaseView,
        offset: usize,
        limit: usize,
    ) -> Result<Vec<release::Document>, SearchError> {
        let filter = release_filter(rid, view);
        let docs = self
            .page(
                &self.releases,
                Some(&filter),
                "timestamp:desc",
                &[],
                offset,
                limit,
            )
            .await?;
        Ok(usable_docs("releases", docs))
    }

    pub async fn search_releases(
        &self,
        rid: RepoId,
        q: &str,
        view: ReleaseView,
        offset: usize,
        limit: usize,
    ) -> Result<Vec<Hit<release::Document>>, SearchError> {
        if q.is_empty() {
            let docs = self.list_releases(rid, view, offset, limit).await?;
            return Ok(unformatted(docs));
        }
        ensure_searchable(offset, limit)?;
        let filter = release_filter(rid, view);
        let sort = ["timestamp:desc"];
        let highlight = ["title", "tagName", "description", "artifactNames"];
        let crop: [(&str, Option<usize>); 2] = [("description", None), ("artifactNames", None)];
        let mut query = self.releases.search();
        query
            .with_query(q)
            .with_attributes_to_highlight(Selectors::Some(&highlight))
            .with_highlight_pre_tag(MARK_OPEN)
            .with_highlight_post_tag(MARK_CLOSE)
            .with_attributes_to_crop(Selectors::Some(&crop))
            .with_crop_length(CROP_LENGTH)
            .with_crop_marker(CROP_MARKER)
            .with_filter(&filter)
            .with_sort(&sort)
            .with_offset(offset)
            .with_limit(limit);
        let result = self.run(query.execute::<serde_json::Value>()).await?;
        Ok(usable_hits("releases", result.hits))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::str::FromStr;

    #[test]
    fn index_uid_joins_prefix_and_base() {
        assert_eq!(index_uid("", "repos"), "repos");
        assert_eq!(index_uid("staging-", "issues"), "staging-issues");
    }

    #[test]
    fn cob_kind_maps_to_base_names() {
        assert_eq!(CobKind::Issues.base(), "issues");
        assert_eq!(CobKind::Patches.base(), "patches");
    }

    #[test]
    fn ensure_searchable_stops_at_the_hit_cap() {
        let cap = crate::index::MAX_TOTAL_HITS;
        assert!(ensure_searchable(cap - 10, 10).is_ok());
        assert!(matches!(
            ensure_searchable(cap - 9, 10),
            Err(SearchError::TooDeep)
        ));
        assert!(matches!(
            ensure_searchable(usize::MAX, 10),
            Err(SearchError::TooDeep)
        ));
    }

    #[test]
    fn usable_docs_leaves_out_other_versions_and_shapes() {
        #[derive(serde::Deserialize)]
        struct Doc {
            id: String,
            #[allow(dead_code)]
            labels: Vec<String>,
        }
        let doc = |v: u32, id: &str, labels: serde_json::Value| serde_json::json!({ "v": v, "id": id, "labels": labels });
        let current = crate::index::SCHEMA_VERSION;

        let docs: Vec<Doc> = usable_docs(
            "issues",
            [
                doc(current, "usable", serde_json::json!([])),
                doc(current + 1, "other-version", serde_json::json!([])),
                doc(current, "other-shape", serde_json::json!(7)),
                serde_json::json!({ "id": "no-version", "labels": [] }),
            ],
        );

        assert_eq!(docs.len(), 1);
        assert_eq!(docs[0].id, "usable");
    }

    #[test]
    fn eq_filter_quotes_value() {
        assert_eq!(
            eq_filter("rid", "rad:z4FucBZHZMCsxTyQE1dfE2YR59Qbp"),
            "rid = \"rad:z4FucBZHZMCsxTyQE1dfE2YR59Qbp\""
        );
    }

    #[test]
    fn cob_search_filter_composes_every_option() {
        use std::str::FromStr;
        let rid = radicle::identity::RepoId::from_str("rad:z4FucBZHZMCsxTyQE1dfE2YR59Qbp").unwrap();
        let did =
            Did::from_str("did:key:z6MkkfM3tPXNPrPevKr3uSiQtHPuwnNhu2yUVjgd2jXVsVz5").unwrap();
        let rid_clause = "rid = \"rad:z4FucBZHZMCsxTyQE1dfE2YR59Qbp\"";

        assert_eq!(cob_search_filter(rid, &CobFilter::default()), rid_clause);
        assert_eq!(
            cob_search_filter(
                rid,
                &CobFilter {
                    state: Some("open"),
                    ..Default::default()
                }
            ),
            format!("{rid_clause} AND state = \"open\"")
        );
        assert_eq!(
            cob_search_filter(
                rid,
                &CobFilter {
                    author: Some(did),
                    ..Default::default()
                }
            ),
            format!("{rid_clause} AND authorDid = \"{did}\"")
        );
        assert_eq!(
            cob_search_filter(
                rid,
                &CobFilter {
                    assignee: Some(did),
                    ..Default::default()
                }
            ),
            format!("{rid_clause} AND assigneeDids = \"{did}\"")
        );
        assert_eq!(
            cob_search_filter(
                rid,
                &CobFilter {
                    label: Some("good first issue"),
                    ..Default::default()
                }
            ),
            format!("{rid_clause} AND labels = \"good first issue\"")
        );
        assert_eq!(
            cob_search_filter(
                rid,
                &CobFilter {
                    state: Some("closed"),
                    author: Some(did),
                    assignee: Some(did),
                    label: Some("bug"),
                }
            ),
            format!(
                "{rid_clause} AND state = \"closed\" AND authorDid = \"{did}\" AND assigneeDids = \"{did}\" AND labels = \"bug\""
            )
        );
    }

    #[test]
    fn release_filter_maps_every_view_combination() {
        let rid = RepoId::from_str("rad:z4FucBZHZMCsxTyQE1dfE2YR59Qbp").unwrap();
        let base = "rid = \"rad:z4FucBZHZMCsxTyQE1dfE2YR59Qbp\"";
        let filter = |scope, include_redacted| {
            release_filter(
                rid,
                ReleaseView {
                    scope,
                    include_redacted,
                },
            )
        };

        assert_eq!(
            filter(Scope::Trusted, false),
            format!("{base} AND creatorIsDelegate = true AND redacted = false")
        );
        assert_eq!(
            filter(Scope::Untrusted, false),
            format!("{base} AND creatorIsDelegate = false AND redacted = false")
        );
        assert_eq!(
            filter(Scope::All, false),
            format!("{base} AND redacted = false")
        );
        assert_eq!(
            filter(Scope::Trusted, true),
            format!("{base} AND creatorIsDelegate = true")
        );
        assert_eq!(filter(Scope::All, true), base);
    }

    #[test]
    fn formatted_reads_text_and_array_fields() {
        let mut map = serde_json::Map::new();
        map.insert(
            "title".to_string(),
            serde_json::json!("a \u{E000}b\u{E001} c"),
        );
        map.insert(
            "comments".to_string(),
            serde_json::json!(["first", "\u{E000}second\u{E001}"]),
        );
        map.insert("count".to_string(), serde_json::json!(7));
        let formatted = Formatted::new(map);

        assert_eq!(formatted.text("title"), Some("a \u{E000}b\u{E001} c"));
        assert_eq!(
            formatted.array("comments"),
            Some(vec!["first", "\u{E000}second\u{E001}"])
        );
        assert_eq!(formatted.text("missing"), None);
        assert_eq!(formatted.text("count"), None);
        assert_eq!(formatted.array("title"), None);
    }

    #[test]
    fn sentinels_are_private_use_characters() {
        assert_eq!(MARK_OPEN.chars().count(), 1);
        assert_eq!(MARK_CLOSE.chars().count(), 1);
        assert_ne!(MARK_OPEN, MARK_CLOSE);
        for s in [MARK_OPEN, MARK_CLOSE] {
            let c = s.chars().next().unwrap();
            assert!(
                ('\u{E000}'..='\u{F8FF}').contains(&c),
                "{c:?} not private use"
            );
        }
    }
}
