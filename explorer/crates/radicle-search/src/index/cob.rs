use meilisearch_sdk::settings::{PaginationSetting, Settings};
use radicle::identity::{Did, RepoId};
use serde::{Deserialize, Serialize};

pub const SEARCHABLE: &[&str] = &["title", "description", "comments", "dids"];
pub const FILTERABLE: &[&str] = &[
    "rid",
    "state",
    "dids",
    "authorDid",
    "assigneeDids",
    "labels",
];
pub const SORTABLE: &[&str] = &["timestamp"];

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Document {
    pub v: u32,
    pub id: String,
    pub rid: RepoId,
    pub cob_id: String,
    pub state: String,
    pub timestamp: i64,
    pub title: String,
    pub description: String,
    pub comments: Vec<String>,
    pub dids: Vec<Did>,
    pub author_did: Did,
    pub assignee_dids: Vec<Did>,
    pub labels: Vec<String>,
}

impl Document {
    pub const PRIMARY_KEY: &str = "id";
}

pub fn doc_id(rid: RepoId, oid: impl std::fmt::Display) -> String {
    format!("{}_{oid}", rid.canonical())
}

pub fn parse_doc_rid(id: &str) -> Option<RepoId> {
    let (rid, _oid) = id.split_once('_')?;
    RepoId::from_canonical(rid).ok()
}

pub fn settings() -> Settings {
    Settings::new()
        .with_searchable_attributes(SEARCHABLE)
        .with_filterable_attributes(FILTERABLE)
        .with_sortable_attributes(SORTABLE)
        .with_pagination(PaginationSetting {
            max_total_hits: super::MAX_TOTAL_HITS,
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::str::FromStr;

    #[test]
    fn doc_id_joins_rid_and_oid_with_underscore() {
        let rid = radicle::identity::RepoId::from_str("rad:z4FucBZHZMCsxTyQE1dfE2YR59Qbp").unwrap();
        let id = doc_id(rid, "e8c676b9e3b42308dc9d218b70faa5408f8e58ca");
        assert_eq!(
            id,
            "z4FucBZHZMCsxTyQE1dfE2YR59Qbp_e8c676b9e3b42308dc9d218b70faa5408f8e58ca"
        );
    }

    #[test]
    fn parse_doc_rid_roundtrips() {
        let rid = radicle::identity::RepoId::from_str("rad:z4FucBZHZMCsxTyQE1dfE2YR59Qbp").unwrap();
        let id = doc_id(rid, "e8c676b9e3b42308dc9d218b70faa5408f8e58ca");
        assert_eq!(parse_doc_rid(&id), Some(rid));
    }

    #[test]
    fn parse_doc_rid_rejects_garbage() {
        assert_eq!(parse_doc_rid("no-underscore"), None);
        assert_eq!(parse_doc_rid("notarid_deadbeef"), None);
    }

    #[test]
    fn document_serializes_cob_id_as_camel_case() {
        let rid = radicle::identity::RepoId::from_str("rad:z4FucBZHZMCsxTyQE1dfE2YR59Qbp").unwrap();
        let doc = Document {
            v: crate::index::SCHEMA_VERSION,
            id: "z4FucBZHZMCsxTyQE1dfE2YR59Qbp_deadbeef".to_string(),
            rid,
            cob_id: "deadbeef".to_string(),
            state: "open".to_string(),
            timestamp: 1,
            title: "t".to_string(),
            description: "d".to_string(),
            comments: vec![],
            dids: vec![],
            author_did: radicle::identity::Did::from_str(
                "did:key:z6MkkfM3tPXNPrPevKr3uSiQtHPuwnNhu2yUVjgd2jXVsVz5",
            )
            .unwrap(),
            assignee_dids: vec![],
            labels: vec!["bug".to_string()],
        };

        assert_eq!(
            serde_json::to_value(&doc).unwrap(),
            serde_json::json!({
                "v": crate::index::SCHEMA_VERSION,
                "id": "z4FucBZHZMCsxTyQE1dfE2YR59Qbp_deadbeef",
                "rid": "rad:z4FucBZHZMCsxTyQE1dfE2YR59Qbp",
                "cobId": "deadbeef",
                "state": "open",
                "timestamp": 1,
                "title": "t",
                "description": "d",
                "comments": [],
                "dids": [],
                "authorDid": "did:key:z6MkkfM3tPXNPrPevKr3uSiQtHPuwnNhu2yUVjgd2jXVsVz5",
                "assigneeDids": [],
                "labels": ["bug"],
            })
        );
    }
}
