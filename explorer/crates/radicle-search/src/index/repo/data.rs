use std::fmt;

use radicle::{
    git,
    identity::doc,
    prelude::{Doc, RepoId},
};
use serde::{Deserialize, Deserializer, Serialize, Serializer, de};

/// The primary key for the index backend.
///
/// It is derived from a [`RepoId`], and renders to the RID without the `rad:`
/// prefix. This is due to document IDs only allowing characters in the set
/// `[a-zA-Z0-9_-]`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct DocumentKey(RepoId);

impl fmt::Display for DocumentKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0.canonical())
    }
}

impl DocumentKey {
    pub fn new(rid: RepoId) -> Self {
        Self(rid)
    }
}

/// Serialize using the prefix-less canonical form so the value is a valid
/// Meilisearch document id. The derived impl would forward to [`RepoId`]'s,
/// which emits the `rad:` prefix and is rejected by Meilisearch.
impl Serialize for DocumentKey {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        serializer.collect_str(&self.0.canonical())
    }
}

impl<'de> Deserialize<'de> for DocumentKey {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let s = String::deserialize(deserializer)?;
        RepoId::from_canonical(&s)
            .map(Self)
            .map_err(de::Error::custom)
    }
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IssueCounts {
    pub open: usize,
    pub closed: usize,
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PatchCounts {
    pub open: usize,
    pub draft: usize,
    pub archived: usize,
    pub merged: usize,
}

/// Releases bucketed the way radicle-artifact's `Releases::counts` does: by
/// whether a delegate created them and whether a trusted party redacted
/// every artifact.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReleaseCounts {
    pub delegate: usize,
    pub delegate_redacted: usize,
    pub other: usize,
    pub other_redacted: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Document {
    pub v: u32,
    pub id: DocumentKey,
    pub rid: RepoId,
    #[serde(default)]
    pub rid_hex: String,
    /// `None` for a repo without a `xyz.radicle.project` payload, like the
    /// description and default branch below.
    pub name: Option<String>,
    pub description: Option<String>,
    pub default_branch: Option<git::fmt::RefString>,
    pub delegates: doc::Delegates,
    pub seeding_count: u64,
    pub issue_counts: IssueCounts,
    pub patch_counts: PatchCounts,
    /// `None` in a document written before the counts were indexed, which
    /// readers report as counts they cannot determine.
    #[serde(default)]
    pub release_counts: Option<ReleaseCounts>,
    #[serde(flatten)]
    pub activity: Activity,
}

impl Document {
    pub const PRIMARY_KEY: &str = "id";
}

/// Fixed-width hex of the underlying object id: sorts in the same order as
/// [`RepoId`] itself, which the variable-length base58 `id` does not.
pub fn rid_hex(rid: RepoId) -> String {
    (*rid).to_string()
}

#[cfg(test)]
mod tests {
    #[test]
    fn repo_document_carries_schema_version() {
        assert_eq!(crate::index::SCHEMA_VERSION, 1);
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Activity {
    pub head: Option<git::Oid>,
    pub head_committer_time: Option<i64>,
    pub activity_timestamps: Vec<i64>,
}

impl Activity {
    pub fn empty() -> Self {
        Self {
            head: None,
            head_committer_time: None,
            activity_timestamps: Vec::new(),
        }
    }
}

impl Document {
    /// Construct a new [`Document`] for the given [`RepoId`], [`Doc`],
    /// [`Activity`], seeding count, and issue and patch counts.
    ///
    /// If the [`Doc::visibility`] is not public, then `None` is returned. A
    /// repo without a project payload is indexed without its name,
    /// description and default branch.
    pub fn new(
        rid: RepoId,
        doc: &Doc,
        activity: Activity,
        seeding_count: u64,
        issue_counts: IssueCounts,
        patch_counts: PatchCounts,
        release_counts: ReleaseCounts,
    ) -> Option<Self> {
        if !doc.visibility().is_public() {
            return None;
        }

        let project = doc
            .project()
            .inspect_err(|e| tracing::debug!("{rid}: no project payload ({e})"))
            .ok();

        Some(Self {
            v: crate::index::SCHEMA_VERSION,
            id: DocumentKey::new(rid),
            rid,
            rid_hex: rid_hex(rid),
            name: project.as_ref().map(|p| p.name().to_string()),
            description: project.as_ref().map(|p| p.description().to_string()),
            default_branch: project.as_ref().map(|p| p.default_branch().clone()),
            delegates: doc.delegates().clone(),
            seeding_count,
            issue_counts,
            patch_counts,
            release_counts: Some(release_counts),
            activity,
        })
    }
}
