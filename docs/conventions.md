# Conventions

## Milestones

- One milestone at a time, in the order of the [roadmap](roadmap/README.md).
- **Docs first**: the milestone file (scope, acceptance criteria) and the design sections it needs are the first commit of its branch.
- **Docs move with the code**: a commit that adds or changes a feature updates the docs that describe it in the same commit.
- At the end of a milestone: demonstrate every acceptance criterion, tick them, update the roadmap status and the root README, and list what was deferred and any new open question.
- One branch and one pull request per milestone; side changes go in their own branch (a `git worktree` is the easiest way).

## Rust

- Stable toolchain pinned in `rust-toolchain.toml`, edition 2024.
- `rustfmt`, and `clippy` with warnings denied in CI.
- No `unwrap()` / `expect()` outside tests and startup code.
- Errors: `thiserror` in libraries, `anyhow` only in binaries.
- Logs with `tracing`, metrics on `/metrics` (Prometheus).
- A new dependency needs a reason in its pull request. Prefer what the workspace already uses.

## Licensing

- SPDX header in every source file, checked by `scripts/check-spdx.sh`:

  ```rust
  // SPDX-License-Identifier: AGPL-3.0-or-later
  ```

- No code copied or ported from `musicbrainz-server`, `sir` or other MetaBrainz projects. Read them to understand behaviour; write ours from scratch.

## Tests

- Unit tests per crate.
- **Fixtures**: small, hand-made excerpts of dump tables in `tests/fixtures/`, enough to build a tiny snapshot in CI. Never a real dump in the repository.
- **Smoke test**: `scripts/smoke.sh` builds the fixture snapshot with `reprise-build`, starts `reprise-server` on it and compares the answers to the requests in `tests/smoke/requests.txt` with `tests/smoke/expected.txt`, status and body. CI runs it. After a change that should alter answers, `UPDATE=1 scripts/smoke.sh` rewrites the expected answers: review that diff like code.
- **Compatibility fixtures**: responses recorded from the oracle mirror for the same fixture data, compared structurally. See [API compatibility](compatibility.md#how-we-test-it).
- **Benchmarks** on a real dump, before each release, with figures written in the release notes.
- Anything that calls musicbrainz.org stays under 1 request per second and sends a `User-Agent` naming Reprise.

## Commits and pull requests

- [Conventional Commits](https://www.conventionalcommits.org/), scoped by crate or area: `feat(server): …`, `fix(build): …`, `docs(roadmap): …`.
- Small, reviewable commits. Pull requests describe what changed, how it was tested, and any compatibility difference introduced.

## Releases

- Semantic versioning, `vX.Y.Z` tags on `main`. `CHANGELOG.md` follows [Keep a Changelog](https://keepachangelog.com/).
- CI publishes the image it tested to `ghcr.io/dehy/reprise` for amd64 and arm64. Pull requests never publish.
- The snapshot format has its own version in the manifest. A server refuses a snapshot whose major version it does not know.

## Site

- `docs/` is the only source of the documentation. `site/` (Astro and Starlight) renders it to [dehy.github.io/reprise](https://dehy.github.io/reprise/); `site/scripts/sync-docs.mjs` copies the files at build time, and the copies are not committed.
- Every file in `docs/` starts with a `# Title` line: it becomes the page title. Links between docs stay relative `.md` links, so they work on GitHub too; the sync rewrites them for the site.
- The landing page (`site/src/pages/index.astro`) reads the roadmap table and the README's "What it covers" table at build time: keep their headings and column order, or the build fails. Its figures come from the M0 results and name their source.
- `cd site && npm ci && npm run dev` previews the site locally. The `Site` workflow builds it on pull requests and deploys it from `main`.

## GitHub Actions

- Actions pinned to a commit SHA, with their version in a comment. Dependabot keeps them up to date.
- Workflows ask for the least permissions (`contents: read` by default).
