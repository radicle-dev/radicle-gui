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
- **Job index**: The jobs endpoint finds the jobs of a commit through an index
  that httpd keeps in `jobs.db` in the COBs directory of the profile, instead of
  evaluating every job of the repository. One request at a time fills the index
  of a repository while the others wait, and at most 8 lookups run at once. A
  request that waits too long for either gets a 503 with `Retry-After`. When the
  index can't be used, e.g., when it is corrupt, httpd logs a warning and reads
  the root of every job instead; deleting `jobs.db` rebuilds it
- **Changes that can't be verified**: Issue, patch and release responses add
  `unreachableAuthors`, the people whose copy of the object the node doesn't
  have. Their changes, and any made after them, are left out of the response.
  The field lists at most 20 people, and `unreachableAuthorsTotal` has their
  number when there are more. An issue, patch or release with nothing left to
  show still returns 404, with `rid` and `unreachableAuthors` in the body. In
  the issue, patch and release lists, an item with changes left out has
  `unverified: true` instead of the people, and explorer marks it with a warning
  icon. Explorer shows a banner on the pages of these objects
- **Repositories whose identity can't be verified**: When the node lacks the
  data to verify a repository's identity, every `/repos/:rid` endpoint returns
  404 with `rid` and `unreachableAuthors`, the people whose copy of the identity
  is missing, instead of 500. Explorer shows them, and how to see the repository
  with the `rad` CLI. A repository whose first identity document is private, or
  whose latest one is, still returns a plain 404. Repository lists leave these
  repositories out, as before
- **Artifacts that a left-out change may redact**: In a release and in the
  release list, an artifact has `unverified: true` and no `locations` when a
  change that was left out redacts it and comes from the artifact's author or a
  delegate. A change that was left out and whose actions httpd can't read counts
  as redacting every artifact its author may withdraw. When httpd can't load
  such a change, or can't list the references, this applies to every artifact of
  the release. Explorer disables the download of such an artifact. It now also
  disables the download of an artifact that its author or a delegate redacted,
  which "Show redacted" used to leave enabled
- **Release by id reads from storage**: `GET /repos/:rid/releases/:id` now
  evaluates the release from storage on every request instead of reading the
  release cache, which doesn't record the changes that were left out. The
  release list still reads the cache, and checks the changes of the releases on
  the page against storage. The cache is rebuilt on first read, so release lists
  drop changes that were read before the upgrade
- **COB cache version**: httpd now reads version 4 of the COB cache, which
  `radicle-node` 1.11 migrates when it starts. Upgrade httpd together with the
  node: stop both, upgrade both, start the node, then httpd. An older httpd
  against a migrated cache serves issues and patches without the checks above.
  This httpd against a cache that isn't migrated returns 503 from the issue and
  patch endpoints and leaves their counts out of repo responses
- **Git 2.47 or later**: Radicle 1.11's `radicle-node` doesn't start with an
  older Git. Check `git --version` on the seed before you upgrade
- Updated `radicle` to 0.26.0 (Radicle 1.11.0), `radicle-artifact` to 0.25.0 and
  `radicle-job` to 0.8.0. `radicle-job` 0.8.0 isn't published yet, so it comes
  from a pinned commit through `[patch.crates-io]` in `Cargo.toml` until it is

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
