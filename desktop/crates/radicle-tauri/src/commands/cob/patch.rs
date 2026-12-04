use radicle::patch::{ReviewId, RevisionId, TYPENAME};
use radicle::storage::{ReadRepository as _, ReadStorage};
use radicle::{git, identity};

use radicle_types as types;
use radicle_types::cobs;
use radicle_types::domain::patch::models;
use radicle_types::domain::patch::service::Service;
use radicle_types::domain::patch::traits::PatchService;
use radicle_types::error::Error;
use radicle_types::outbound::sqlite::Sqlite;
use radicle_types::traits::Profile;
use radicle_types::traits::cobs::Cobs;
use radicle_types::traits::patch::Patches;
use radicle_types::traits::patch::PatchesMut;

use crate::AppState;
use crate::commands::blocking;

#[tauri::command]
pub async fn list_patches(
    ctx: tauri::State<'_, AppState>,
    sqlite_service: tauri::State<'_, Service<Sqlite>>,
    rid: identity::RepoId,
    status: Option<types::cobs::query::PatchStatus>,
    skip: Option<usize>,
    // None: return all patches, `skip` is ignored.
    take: Option<usize>,
) -> Result<types::cobs::PaginatedQuery<Vec<models::patch::Patch>>, Error> {
    let profile = ctx.profile();
    let aliases = profile.aliases();
    let doc = profile.storage.repository(rid)?.identity_doc()?;

    Ok(sqlite_service.list_paginated(rid, status, skip, take, &doc, &aliases)?)
}

#[tauri::command]
pub fn patch_by_id(
    ctx: tauri::State<AppState>,
    rid: identity::RepoId,
    id: git::Oid,
) -> Result<Option<models::patch::Patch>, Error> {
    ctx.get_patch(rid, id)
}

#[tauri::command]
pub fn revisions_by_patch(
    ctx: tauri::State<AppState>,
    rid: identity::RepoId,
    id: git::Oid,
) -> Result<Option<Vec<models::patch::Revision>>, Error> {
    ctx.revisions_by_patch(rid, id)
}

#[tauri::command]
pub async fn patch_merge_status(
    ctx: tauri::State<'_, AppState>,
    rid: identity::RepoId,
    id: git::Oid,
    revision: Option<RevisionId>,
    rebase: bool,
) -> Result<types::merge::MergeState, Error> {
    blocking(ctx, move |ctx| {
        ctx.patch_merge_status(rid, id, revision, rebase)
    })
    .await
}

#[tauri::command]
pub async fn adopt_status(
    ctx: tauri::State<'_, AppState>,
    rid: identity::RepoId,
    branch: String,
    delegate: radicle::crypto::PublicKey,
    with_patch: bool,
) -> Result<types::adopt::AdoptState, Error> {
    blocking(ctx, move |ctx| {
        ctx.adopt_status(rid, branch, delegate, with_patch)
    })
    .await
}

#[tauri::command]
pub async fn adopt_branch(
    ctx: tauri::State<'_, AppState>,
    rid: identity::RepoId,
    branch: String,
    delegate: radicle::crypto::PublicKey,
    expected_head: git::Oid,
    reset_from: Option<git::Oid>,
    opts: cobs::CobOptions,
) -> Result<(), Error> {
    blocking(ctx, move |ctx| {
        ctx.adopt_branch(rid, branch, delegate, expected_head, reset_from, opts)
    })
    .await
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn adopt_merge(
    ctx: tauri::State<'_, AppState>,
    rid: identity::RepoId,
    cob_id: git::Oid,
    revision: RevisionId,
    delegate: Option<radicle::crypto::PublicKey>,
    expected_head: git::Oid,
    reset_from: git::Oid,
    opts: cobs::CobOptions,
) -> Result<(), Error> {
    blocking(ctx, move |ctx| {
        ctx.adopt_merge(
            rid,
            cob_id,
            revision,
            delegate,
            expected_head,
            reset_from,
            opts,
        )
    })
    .await
}

#[tauri::command]
pub async fn merge_patch(
    ctx: tauri::State<'_, AppState>,
    rid: identity::RepoId,
    cob_id: git::Oid,
    revision: RevisionId,
    onto: git::Oid,
    opts: cobs::CobOptions,
) -> Result<(), Error> {
    blocking(ctx, move |ctx| {
        ctx.merge_patch(rid, cob_id, revision, onto, opts)
    })
    .await
}

#[tauri::command]
pub async fn rebase_patch(
    ctx: tauri::State<'_, AppState>,
    rid: identity::RepoId,
    cob_id: git::Oid,
    revision: RevisionId,
    onto: git::Oid,
    opts: cobs::CobOptions,
) -> Result<RevisionId, Error> {
    blocking(ctx, move |ctx| {
        ctx.rebase_patch(rid, cob_id, revision, onto, opts)
    })
    .await
}

#[tauri::command]
pub fn edit_patch(
    ctx: tauri::State<AppState>,
    rid: identity::RepoId,
    cob_id: git::Oid,
    action: models::patch::Action,
    opts: cobs::CobOptions,
) -> Result<models::patch::Patch, Error> {
    ctx.edit_patch(rid, cob_id, action, opts)
}

#[tauri::command]
pub fn delete_patch(
    ctx: tauri::State<AppState>,
    rid: identity::RepoId,
    cob_id: git::Oid,
    opts: cobs::CobOptions,
) -> Result<(), Error> {
    ctx.delete_patch(rid, cob_id, opts)
}

#[tauri::command]
pub fn create_patch_review(
    ctx: tauri::State<AppState>,
    args: models::patch::CreateReviewArgs,
    opts: cobs::CobOptions,
) -> Result<ReviewId, Error> {
    ctx.create_patch_review(args, opts)
}

#[tauri::command]
pub fn activity_by_patch(
    ctx: tauri::State<AppState>,
    rid: identity::RepoId,
    id: git::Oid,
) -> Result<Vec<types::cobs::Operation<models::patch::Action>>, Error> {
    ctx.activity_by_id(rid, &TYPENAME, id)
}

#[tauri::command]
pub async fn rebuild_patch_cache(
    ctx: tauri::State<'_, AppState>,
    rid: identity::RepoId,
    on_event: tauri::ipc::Channel<cobs::CacheEvent>,
) -> Result<(), Error> {
    ctx.rebuild_patch_cache(rid, |event| on_event.send(event).map_err(Error::from))
}
