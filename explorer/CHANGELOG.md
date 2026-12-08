# Changelog

## Unreleased

### radicle-httpd

- **404 for missing repos and objects**: Raw, git and API routes return 404
  instead of 500 for repos the node doesn't have, missing commits, blobs and
  paths, and paths of the wrong type
- **Graceful shutdown**: On SIGTERM or SIGINT, httpd stops accepting connections
  and lets in-flight requests finish. A second signal exits at once. The
  supervisor's stop timeout, e.g., systemd's `TimeoutStopSec`, bounds the drain.
  New connections are refused during the drain, so a restart can take that long
- **Git processes in their own process group**: A Ctrl-C or SIGTERM sent to
  httpd's process group no longer kills streaming git processes before the drain
  ends. A systemd unit needs `KillMode=mixed` or `KillMode=process`: under the
  default `control-group`, systemd signals git directly. The example unit uses
  `KillMode=mixed`. A git process is now killed when its response is dropped,
  e.g., when the client disconnects
- **Errors for interrupted git responses**: An archive download cut short by a
  killed or failed `git archive`, or a clone whose `git http-backend` is killed,
  now ends in a transfer error instead of a complete-looking 200
- **Exit code for a pathless Unix socket**: `--listen unix:` now exits 1 instead
  of 0
- **Bounded inlined blobs**: The commit and diff endpoints inline a changed
  file's content in `files` only if each blob is at most 512 KiB and the
  response's inlined blobs stay within 8 MiB. Both sides of a file are inlined,
  or neither. The explorer shows files without inlined content without syntax
  highlighting or image previews
- **Bounded diffs**: The commit and diff endpoints no longer diff a file with a
  side over 1 MiB or 50,000 lines, and stop diffing files once a response holds
  32 MiB of blobs or 50,000 hunk lines. These files come back as
  `{"type": "binary"}` with `"tooLarge": true`. Files after the first 3,000 are
  left out. The diff then gets `"truncated": true`, and its stats come from
  `git diff --numstat`, so they still count every file. Rename and copy
  detection only matches identical files when the changed files exceed 1 MiB
  each or 32 MiB in total. `git diff --numstat`, here and in
  `/diff/:base/:oid/stats`, treats files over 1 MiB as binary
- **Concurrent diff limit**: At most 4 commit, diff and diff stats requests
  compute diffs at the same time. Others wait up to 10 seconds, then get a 503
  with `Retry-After`
- **Meilisearch source mode**: `RADICLE_HTTPD_SOURCE=meilisearch` serves all
  derived data (listings, search, issues, patches, aliases, policies, inventory,
  stats) from the seven Meilisearch indexes radicle-search publishes; SQLite is
  never opened. Default remains `sqlite` (unchanged behavior). `/info` reports
  the active source (`httpd.source`). Text search covers the first 10,000
  results in this mode: a request that reaches past them gets a 400. Listings
  have no such limit
- **Breaking (config)**: `RADICLE_SEARCH_INDEX_NAME` is replaced by
  `RADICLE_SEARCH_INDEX_PREFIX` in both radicle-search and radicle-httpd
- **Releases in Meilisearch mode**: the release counts, `/repos/{rid}/releases`
  and `/repos/{rid}/releases/{id}` are served from the `releases` index in
  Meilisearch mode, under the same `scope` and `showRedacted` rules as the
  SQLite path
- **Release search**: `GET /repos/{rid}/releases/search?q=` searches one repo's
  releases by title, tag text, artifact name, URL or participant DID, and takes
  `scope` and `showRedacted` like the list. Meilisearch mode only: a sqlite-mode
  node answers `501 Not Implemented`
- **Issue and patch search**: new `GET /repos/{rid}/issues/search?q=` and
  `GET /repos/{rid}/patches/search?q=` search one repo's issues or patches by
  title, description, comments and participant DIDs, with the same
  `status`/`page`/`perPage` parameters as the list routes. Meilisearch mode
  only: a sqlite-mode node answers `501 Not Implemented`
- **Issue and patch filters**: `GET /repos/{rid}/issues/search` and
  `/patches/search` accept `author`, `assignee` (`did:key:…` or a bare node id)
  and `label`; radicle-search indexes `authorDid`, `assigneeDids` and `labels`
  on issue and patch documents
- **Search-result highlighting**: the issue, patch and release search routes add
  an optional `matches` object to each result, carrying the matched runs of the
  title and one line of matching context from the description, a comment, the
  tag name or an artifact name. Meilisearch does the marking and cropping; list
  routes are unchanged

### radicle-search

- **Six indexes**: radicle-search publishes six indexes (repos, issues, patches,
  nodes, policies, inventory) with issue/patch full-text fields and participant
  DIDs
- **Releases index**: a seventh index, `releases`, holds release COBs with
  tag/commit text, artifact names and URLs, participant DIDs, and whether a
  delegate created the release and whether a trusted party redacted every
  artifact. The repo index carries the release counts in the four buckets of
  `cobs.releases`
- **Repos without a project payload**: radicle-search indexes a public repo
  without a `xyz.radicle.project` payload, leaving out its name, description and
  default branch, so a Meilisearch-mode httpd lists and serves it like SQLite
  mode does

## radicle-httpd + radicle-search 0.31.0

This release defines a backward compatibility policy in Radicle Explorer for
radicle-httpd in [ADR 0001](docs/adr/0001-expand-and-contract-api-changes.md).
Starting this release, explorer maintains backward compatibility with at least
one major version of radicle-httpd. When interacting with an unsupported
radicle-httpd version, a warning will be shown and functionality may degrade.
[docs/api-changes.md](docs/api-changes.md) tracks each change and when its
fallbacks can go.

### radicle-httpd

- **API at `/api`**: The api moves from `/api/v1` -> `/api`.
- **`apiVersion` removed**: The API root no longer reports it. Explorer never
  read it.
- **Repo facts outside the project payload**: Repo responses add top-level
  `cobs` counts and `defaultBranch`, so repos without a `xyz.radicle.project`
  payload get counts and a default branch. A count httpd cannot determine is
  left out instead of reported as 0, and one unreadable canonical ref no longer
  drops the default branch tip
- **Release scopes**: The releases endpoint takes `scope=trusted|untrusted`, and
  `meta.releases` counts delegate and other releases, on single-repo responses
  only. `allAuthors` stays for older clients
- **Release support in `/info`**: `httpd.releases` tells whether httpd was built
  with release support
- **Build version variable**: Set `RADICLE_HTTPD_VERSION`, not
  `RADICLE_VERSION`, when building httpd
- Updated `radicle-artifact` to 0.23

### radicle-search

- **Event subscription kept during rescans**: radicle-search keeps reading node
  events while it rescans or reindexes, so the node no longer drops its
  subscription during every periodic rescan, and the events emitted meanwhile
  are no longer lost. Rescans and batched reindexes also keep running while the
  event stream is down, and the catch-up rescan after a reconnect runs in the
  background instead of delaying the resubscription

## radicle-httpd + radicle-search 0.30.0

- **`tar.zst` archive downloads**: `/raw/{rid}/archive/{ref}.tar.zst` joins the
  tar, tar.gz and zip formats; it needs the `zstd` binary in `PATH`
- **Archive ref errors**: Unknown refs now return 404 and malformed ones 400,
  instead of 500
- **Runtime log format**: `RADICLE_HTTPD_LOG_FORMAT` selects `text` (default) or
  `json` logs at startup, with the access log emitted as structured fields in
  JSON; this replaces the `logfmt` build feature
- **Batched search reindexing**: radicle-search ignores seed events and
  reindexes each touched repo once per batch (`RADICLE_SEARCH_BATCH_SECS`,
  default 30s), so a flapping peer no longer pins meilisearch at 100% CPU
- Updated `rustls-webpki` and `webpki-roots` to clear advisories reported by
  `cargo audit`

## radicle-httpd + radicle-search 0.29.0

- **Complete commit lists for merge-commit diffs**: The diff endpoint no longer
  stops the walk early when the head merges the target branch in, which reduced
  such patches to a single commit

## radicle-httpd + radicle-search 0.28.0

- **Releases API**: New `/repos/{rid}/releases` endpoints serve radicle-artifact
  release COBs, with Releases and Release views in the UI that degrade
  gracefully on older nodes
- **`Git-Protocol` header passed through**: Git HTTP routes forward the header
  to `git-http-backend`, fixing clients that require Git wire protocol version 2
- Updated `chacha20`, `h2` and `lru` to clear advisories reported by
  `cargo audit`

## radicle-httpd + radicle-search 0.27.0

- **Commit-count endpoint**: New `/repos/{rid}/stats/commits/{sha}` counts
  reachable commits from the commit-graph, avoiding the full history walk of
  `/stats/tree`
- **Diff-stats endpoint**: New `/repos/{rid}/diff/{base}/{oid}/stats` returns
  line counts without building hunks, 6–15x faster than `/diff`; it skips rename
  detection, so counts can differ slightly on renamed or copied files
- **Faster file browsing**: Blob requests no longer walk the whole history to
  find a file's last commit, which took seconds to minutes on large repositories
- **Repository reads off the async workers**: Synchronous libgit2 and COB reads
  run on the blocking pool, so one slow read no longer stalls queued requests
- **Repo aliases in the JSON and raw APIs**: `--alias` path segments resolve
  there too, not just on the git routes, and the repo endpoint exposes an
  optional `alias` field
- **Higher open-file limit**: Raised at startup, fixing spurious "missing
  object" errors in storage with thousands of packfiles
- **Empty job COBs excluded**: Job listings omit jobs with no runs
- **`RUST_LOG` in the default logger**: Honoured without the `logfmt` feature,
  defaulting to `info`
- Updated radicle crates, cargo dependencies and the Rust toolchain (1.97.1)

## radicle-httpd + radicle-search 0.26.0

- **Repository search**: New optional `radicle-search` indexing daemon backs a
  `/repos/search?q=…` endpoint for typo-tolerant search over repo names and
  descriptions, plus faster `/repos?sort=activity|seeding` listings; httpd falls
  back to its built-in storage walk when the daemon is absent, so existing
  behavior is unchanged
- **Git archive downloads**: Additional formats ZIP and TAR are now supported.
  Also, a prefix is added to the archive by default, which can be disabled by
  using the query `?prefix=false`. This query string is immediately deprecated.
  It only exists as a workaround for users to adapt their download scripts etc.
  to accommodate for the prefix. It will be removed in a future version.
- **Streaming archive downloads**: Archives are streamed to the client instead
  of being buffered in memory, avoiding excessive memory use on large
  repositories
- **Faster archive HEAD requests**: `HEAD` requests no longer build an archive
  that is then discarded
- **Streaming git operations**: Clone, fetch, and push stream request and
  response bodies and accept gzip-compressed requests, reducing memory use on
  large operations

## radicle-httpd 0.25.0

- **Canonical and peer refs in repo API**: The repo endpoint now exposes
  canonical refs and per-peer refs, letting clients discover branches and tags
  resolved by delegate quorum as well as those from individual nodes
- **Job COBs endpoint**: New `/repos/{rid}/jobs/{sha}` endpoint serves job
  collaborative objects, enabling clients to query CI/CD job state

## radicle-httpd 0.24.0

- **Windows support**: The HTTP daemon now runs on Windows with
  platform-specific adaptations
- **Faster API responses**: Improved `/node` endpoint performance
- **Git namespace paths**: Direct access to node ref namespaces via
  `/{rid}.git/{nid}/` remote URLs, simplifying clones and fetches from specific
  nodes
- Updated dependencies and internal improvements

## radicle-httpd 0.23.0

- **Live config reload**: Update configuration without restarting by sending a
  SIGHUP signal
