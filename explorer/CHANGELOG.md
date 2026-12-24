# Changelog

## Unreleased

## radicle-httpd + radicle-search 0.32.0

This release moves to Radicle 1.11.0, which leaves out changes it can't verify.
Read the operator notes before you upgrade a seed.

### Operator notes

- **Git 2.47 or later**: Radicle 1.11's `radicle-node` won't start with older
  Git. Check `git --version` before you upgrade
- **Upgrade httpd with the node**: `radicle-node` 1.11 migrates the COB cache to
  version 4 when it starts, and httpd now reads only that version. Stop both,
  upgrade both, then start the node before httpd. An older httpd serves issues
  and patches from a migrated cache without leaving out changes it can't verify.
  Until the node migrates the cache, httpd returns 503 from the issue and patch
  endpoints, leaves their counts out of repo responses, and logs a warning
- **systemd `KillMode`**: Git processes now run in their own process group, so
  that a signal to httpd's group doesn't kill them mid-response. Set
  `KillMode=mixed`, as the example unit does, or `KillMode=process`; under the
  default `control-group`, systemd signals git directly
- **Graceful shutdown**: On SIGTERM or SIGINT, httpd refuses new connections and
  lets in-flight requests finish, so a restart can take up to the supervisor's
  stop timeout, e.g., systemd's `TimeoutStopSec`. A second signal exits at once
- **New files**: httpd keeps a job index in `jobs.db` in the COBs directory;
  deleting it rebuilds it. With the `artifacts` feature, httpd also updates the
  artifact cache in the background
- **Reserved alias**: `--alias routing` is refused, since `/routing` serves FISL
  lookups
- **Exit code**: `--listen unix:` without a path exits 1, not 0

### API changes

[docs/api-changes.md](docs/api-changes.md) says how older clients handle each.

- **Bounded diffs**: The commit and diff endpoints don't diff a file with a side
  over 1 MiB or 50,000 lines, and stop diffing once a response holds 32 MiB of
  blobs or 50,000 hunk lines. Such files come back as `{"type": "binary"}` with
  `"tooLarge": true`. Files past the first 3,000 are left out. The diff then has
  `"truncated": true`, and stats from `git diff --numstat`, which still counts
  every file. Above 1 MiB per file or 32 MiB in total, rename and copy detection
  matches only identical files. `git diff --numstat`, also behind
  `/diff/:base/:oid/stats`, counts files over 1 MiB as binary
- **Bounded inlined blobs**: The commit and diff endpoints inline both sides of
  a changed file in `files` only if each blob is at most 512 KiB and the
  response stays within 8 MiB of inlined blobs
- **503 with `Retry-After`**: At most 4 requests compute diffs at once, and at
  most 8 look up jobs. Others wait up to 10 seconds for diffs, or for the job
  index, then get a 503 with `Retry-After`. The issue and patch endpoints also
  return 503 until the COB cache is migrated; see the operator notes
- **Artifacts that a left-out change may redact**: An artifact in a release or
  the release list has `unverified: true` and `locations: []` when a left-out
  change from its author or a delegate redacts it. A left-out change that httpd
  can't decode counts as redacting every artifact its author may withdraw. If
  httpd can't load such a change, or list the refs, every artifact of the
  release counts as redacted
- **404 bodies**: An issue, patch or release with no change httpd can verify
  returns 404 with `rid`, `unreachableAuthors` and, when capped,
  `unreachableAuthorsTotal`. So does every `/repos/:rid` endpoint, instead of
  500, when httpd can't verify the repository's identity. A repository whose
  first or latest identity document is private returns a plain 404, and
  repository lists still leave these repositories out

### radicle-httpd

- **FISL lookups**: With the `artifacts` feature, httpd answers
  [FISL](https://dasl.ing/fisl.md) lookups at `/routing/locations/{cid}/json`
  and `/jsonl` for public repositories, from the artifact cache. Node events and
  an hourly sweep keep the cache fresh. Lookups return 503 with `Retry-After`
  until the first sweep ends. Locations aren't filtered by redactions yet.
  `/info` reports `httpd.fisl`
- **Changes that can't be verified**: Issue, patch and release responses list in
  `unreachableAuthors` the people whose copy of the object the node lacks. Their
  changes, and those built on them, are left out. The field lists at most 20
  people; `unreachableAuthorsTotal` counts them all. In lists, such an item has
  `unverified: true` instead
- **Release by id reads storage**: `GET /repos/:rid/releases/:id` evaluates the
  release from storage, since the release cache doesn't record left-out changes.
  The release list still reads the cache but checks each release on the page
  against storage. The release cache is rebuilt on first read
- **Job index**: The jobs endpoint finds a commit's jobs through an index
  instead of evaluating every job. If the index is unusable, e.g., corrupt,
  httpd logs a warning and reads every job's root
- **404 for missing repos and objects**: Raw, git and API routes return 404, not
  500, for unknown repos, missing commits, blobs and paths, and paths of the
  wrong type
- **Interrupted git responses**: A cut-short `git archive` or `git http-backend`
  ends the response with a transfer error instead of a complete-looking 200.
  httpd kills a git process when its response is dropped, e.g., when the client
  disconnects
- **Dependency logs**: Log records from dependencies such as radicle-artifact
  now reach httpd's log
- Updated `radicle` to 0.26.0 (Radicle 1.11.0), `radicle-artifact` to 0.25.0 and
  `radicle-job` to 0.8.0, which comes from a pinned commit through
  `[patch.crates-io]` until it's on crates.io

### radicle-search

- Updated `radicle` to 0.26.0 (Radicle 1.11.0)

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
