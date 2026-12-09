use anyhow::{Context, Result};
use radicle::Profile;
use radicle::cob::issue::{Issue, IssueId};
use radicle::cob::patch::{Patch, PatchId};
use radicle::identity::doc::Delegates;
use radicle::identity::{Did, RepoId};
use radicle::node::routing::Store as _;
use radicle::prelude::Doc;
use radicle::storage::{ReadRepository, ReadStorage};
use radicle_artifact::Releases;
use radicle_surf::Repository as SurfRepository;

use crate::index::{cob, release, repo};

const ONE_YEAR_SECS: i64 = 52 * 7 * 24 * 60 * 60;

pub(crate) fn document(
    profile: &Profile,
    db: &radicle::node::Database,
    rid: RepoId,
    doc: &Doc,
) -> Result<Option<repo::Document>> {
    document_with(profile, db, rid, doc, |repo| match repo_activity(repo) {
        Ok(activity) => activity,
        Err(e) => {
            tracing::debug!("{rid}: head/activity unavailable ({e:#})");
            repo::Activity::empty()
        }
    })
}

pub(crate) fn document_with(
    profile: &Profile,
    db: &radicle::node::Database,
    rid: RepoId,
    doc: &Doc,
    activity: impl FnOnce(&radicle::storage::git::Repository) -> repo::Activity,
) -> Result<Option<repo::Document>> {
    let storage = &profile.storage;
    let repo = storage
        .repository(rid)
        .context(format!("opening {rid} from storage failed"))?;
    let seeding_count = db.count(&rid).unwrap_or_default() as u64;
    let activity = activity(&repo);

    Ok(repo::Document::new(rid, doc, activity, seeding_count))
}

pub(crate) fn collect_dids(dids: impl IntoIterator<Item = Did>) -> Vec<Did> {
    let set: std::collections::BTreeSet<Did> = dids.into_iter().collect();
    set.into_iter().collect()
}

pub(crate) fn issue_document(rid: RepoId, id: &IssueId, issue: &Issue) -> cob::Document {
    let comments: Vec<String> = issue
        .comments()
        .map(|(_, comment)| comment.body().to_string())
        .collect();
    let dids = collect_dids(
        std::iter::once(*issue.author().id())
            .chain(issue.assignees().copied())
            .chain(issue.comments().flat_map(|(_, c)| {
                std::iter::once(Did::from(c.author()))
                    .chain(c.reactions().into_values().flatten().map(Did::from))
            })),
    );

    cob::Document {
        v: crate::index::SCHEMA_VERSION,
        id: cob::doc_id(rid, id),
        rid,
        cob_id: id.to_string(),
        state: issue.state().to_string(),
        timestamp: issue.timestamp().as_secs() as i64,
        title: issue.title().to_string(),
        description: issue.description().to_string(),
        comments,
        dids,
        author_did: *issue.author().id(),
        assignee_dids: collect_dids(issue.assignees().copied()),
        labels: issue.labels().map(|l| l.name().to_string()).collect(),
    }
}

pub(crate) fn patch_state_str(state: &radicle::patch::State) -> &'static str {
    use radicle::patch::State;
    match state {
        State::Draft => "draft",
        State::Open { .. } => "open",
        State::Archived => "archived",
        State::Merged { .. } => "merged",
    }
}

pub(crate) fn patch_document(rid: RepoId, id: &PatchId, patch: &Patch) -> cob::Document {
    let mut comments: Vec<String> = Vec::new();
    let mut dids: Vec<Did> = vec![*patch.author().id()];
    dids.extend(patch.assignees());
    for (nid, _) in patch.merges() {
        dids.push(Did::from(*nid));
    }
    for (i, (revision_id, revision)) in patch.revisions().enumerate() {
        dids.push(*revision.author().id());
        if i > 0 {
            comments.push(revision.description().to_string());
        }
        for (_, comment) in revision.discussion().comments() {
            comments.push(comment.body().to_string());
            dids.push(Did::from(comment.author()));
            dids.extend(comment.reactions().into_values().flatten().map(Did::from));
        }
        for (_, review) in patch.reviews_of(revision_id) {
            dids.push(*review.author().id());
        }
        dids.extend(
            revision
                .reactions()
                .values()
                .flat_map(|reactions| reactions.iter().map(|(pk, _)| Did::from(*pk))),
        );
    }

    cob::Document {
        v: crate::index::SCHEMA_VERSION,
        id: cob::doc_id(rid, id),
        rid,
        cob_id: id.to_string(),
        state: patch_state_str(patch.state()).to_string(),
        timestamp: patch.timestamp().as_secs() as i64,
        title: patch.title().to_string(),
        description: patch.description().to_string(),
        comments,
        dids: collect_dids(dids),
        author_did: *patch.author().id(),
        assignee_dids: collect_dids(patch.assignees()),
        labels: patch.labels().map(|l| l.name().to_string()).collect(),
    }
}

pub(crate) fn release_documents(
    rid: RepoId,
    repo: &radicle::storage::git::Repository,
    delegates: &Delegates,
) -> Vec<release::Document> {
    let releases = match Releases::open(repo) {
        Ok(releases) => releases,
        Err(e) => {
            tracing::warn!("{rid}: opening release store failed: {e:#}");
            return Vec::new();
        }
    };
    let entries = match releases.all() {
        Ok(entries) => entries,
        Err(e) => {
            tracing::warn!("{rid}: listing releases failed: {e:#}");
            return Vec::new();
        }
    };
    entries
        .into_iter()
        .filter_map(|entry| {
            entry
                .inspect_err(|e| tracing::warn!("{rid}: skipping unreadable release: {e:#}"))
                .ok()
        })
        .map(|(id, release)| {
            let text = release::text(repo, &release);
            release::Document::new(rid, &id, &release, text, delegates)
        })
        .collect()
}

pub(crate) fn head(repo: &radicle::storage::git::Repository) -> Result<String> {
    Ok(SurfRepository::open(repo.path())?.head()?.to_string())
}

fn repo_activity(repo: &radicle::storage::git::Repository) -> Result<repo::Activity> {
    let surf = SurfRepository::open(repo.path())?;
    let head = surf.head()?;
    let head_commit = surf.commit(head)?;
    let head_time = Some(head_commit.committer.time.seconds());

    let cutoff = chrono::Utc::now().timestamp() - ONE_YEAR_SECS;
    let activity: Vec<i64> = surf
        .history(head)?
        .filter_map(|c| {
            let c = c.ok()?;
            let s = c.committer.time.seconds();
            if s > cutoff { Some(s) } else { None }
        })
        .collect();

    Ok(repo::Activity {
        head: Some(head),
        head_committer_time: head_time,
        activity_timestamps: activity,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use radicle::issue::cache::Issues as _;
    use radicle::patch::cache::Patches as _;
    use std::str::FromStr;

    #[test]
    fn collect_dids_dedups_and_sorts() {
        let a = radicle::identity::Did::from_str(
            "did:key:z6MknSLrJoTcukLrE435hVNQT4JUhbvWLX4kUzqkEStBU8Vi",
        )
        .unwrap();
        let dids = collect_dids([a, a]);
        assert_eq!(dids, vec![a]);
    }

    #[test]
    fn comment_reaction_authors_are_collectible() {
        use radicle::cob::thread::Comment;

        let author = "z6MknSLrJoTcukLrE435hVNQT4JUhbvWLX4kUzqkEStBU8Vi";
        let reactor = "z6MksFqXN3Yhqk8pTJdUGLwATkRfQvwZXPqR2qMEhbS9wzpT";
        let comment: Comment = serde_json::from_value(serde_json::json!({
            "author": author,
            "edits": [{"author": author, "timestamp": 0, "body": "hi", "embeds": []}],
            "reactions": [[reactor, "👍"]],
            "resolved": false,
        }))
        .unwrap();

        // Mirrors the reaction-to-did mapping added to issue_document and
        // patch_document, so a reactor who never comments still shows up in
        // the document's dids (and thus gets their alias resolved).
        let dids: Vec<Did> = comment
            .reactions()
            .into_values()
            .flatten()
            .map(Did::from)
            .collect();

        assert_eq!(
            dids,
            vec![Did::from_str(&format!("did:key:{reactor}")).unwrap()]
        );
    }

    #[test]
    fn patch_document_extracts_fields() {
        let (_tmp, profile, rid) = crate::test::fixture();
        let repo = radicle::storage::ReadStorage::repository(&profile.storage, rid).unwrap();
        let patches = profile.patches(&repo).unwrap();
        let (id, patch) = patches.list().unwrap().next().unwrap().unwrap();

        let doc = patch_document(rid, &id, &patch);

        assert_eq!(doc.state, "open");
        assert_eq!(doc.title, "A new hello world");
        assert_eq!(
            doc.description,
            "change hello world in README to something else"
        );
        assert!(!doc.dids.is_empty());
        assert_eq!(doc.author_did, Did::from(profile.public_key));
        assert!(doc.assignee_dids.is_empty());
        assert_eq!(doc.labels, vec!["bug".to_string()]);
    }

    #[test]
    fn issue_document_extracts_filter_fields() {
        let (_tmp, profile, rid) = crate::test::fixture();
        let repo = radicle::storage::ReadStorage::repository(&profile.storage, rid).unwrap();
        let issues = profile.issues(&repo).unwrap();
        let (id, issue) = issues.list().unwrap().next().unwrap().unwrap();
        let me = Did::from(profile.public_key);

        let doc = issue_document(rid, &id, &issue);

        assert_eq!(doc.author_did, me);
        assert_eq!(doc.assignee_dids, vec![me]);
        assert_eq!(doc.labels, vec!["bug".to_string()]);
    }

    #[test]
    fn patch_state_maps_all_variants() {
        use radicle::patch::State;
        assert_eq!(patch_state_str(&State::Draft), "draft");
        assert_eq!(patch_state_str(&State::Open { conflicts: vec![] }), "open");
        assert_eq!(patch_state_str(&State::Archived), "archived");
    }

    #[test]
    fn repo_document_indexes_a_public_repo_without_a_project_payload() {
        let (_tmp, profile, rid) = crate::test::fixture();
        let db = profile.database().unwrap();
        let doc_at = {
            let repo = radicle::storage::ReadStorage::repository(&profile.storage, rid).unwrap();
            radicle::storage::ReadRepository::identity_doc(&repo).unwrap()
        };
        let doc = doc_at
            .doc
            .with_edits(|raw| {
                raw.payload
                    .remove(&radicle::identity::doc::PayloadId::project());
            })
            .unwrap();

        let doc = document(&profile, &db, rid, &doc).unwrap().unwrap();

        assert_eq!(doc.rid, rid);
        assert_eq!(doc.name, None);
        assert_eq!(doc.description, None);
        assert_eq!(doc.default_branch, None);
    }

    #[test]
    fn issue_document_extracts_fields() {
        let (_tmp, profile, rid) = crate::test::fixture();
        let repo = radicle::storage::ReadStorage::repository(&profile.storage, rid).unwrap();
        let issues = profile.issues(&repo).unwrap();
        let (id, issue) = issues.list().unwrap().next().unwrap().unwrap();

        let doc = issue_document(rid, &id, &issue);

        assert_eq!(doc.v, crate::index::SCHEMA_VERSION);
        assert_eq!(doc.id, crate::index::cob::doc_id(rid, id));
        assert_eq!(doc.rid, rid);
        assert_eq!(doc.state, "open");
        assert_eq!(doc.title, "Issue #1");
        assert_eq!(doc.description, "Change 'hello world' to 'hello everyone'");
        assert!(doc.comments.iter().any(|c| c.contains("hello everyone")));
        assert!(!doc.dids.is_empty());
        assert!(doc.timestamp > 0);
    }

    #[test]
    fn release_documents_lists_every_release_with_text() {
        use radicle::storage::WriteStorage as _;
        use radicle_artifact::Releases;

        let (_tmp, profile, rid) = crate::test::fixture();
        {
            let signer =
                radicle::crypto::SigningKey::from_seed(radicle::crypto::Seed::new([0xff; 32]));
            let repo = profile.storage.repository_mut(rid).unwrap();
            let (_, head) = radicle::storage::ReadRepository::head(&repo).unwrap();
            let mut releases = Releases::open(&repo).unwrap();
            releases.create(head, None, &signer).unwrap();
        }
        let repo = radicle::storage::ReadStorage::repository(&profile.storage, rid).unwrap();
        let doc_at = radicle::storage::ReadRepository::identity_doc(&repo).unwrap();

        let docs = release_documents(rid, &repo, doc_at.delegates());

        assert_eq!(docs.len(), 1);
        assert_eq!(docs[0].rid, rid);
        assert_eq!(docs[0].title.as_deref(), Some("Second commit"));
        assert!(docs[0].creator_is_delegate);
    }
}
