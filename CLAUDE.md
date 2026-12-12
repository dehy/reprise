# Important Rules for AI Agents

1. **Ask, don't assume.** If something is unclear, ask before writing a single line. Never make silent assumptions about intent, architecture, or requirements. When running unattended, pick the most reasonable interpretation, proceed, and record the assumption rather than blocking.
2. **Implement the simplest solution for simple problems, better solutions for harder problems.** Do not over-engineer or add flexibility that isn't needed yet.
3. **Don't touch unrelated code**, but do surface bad code or design smells you discover so we can address them as a separate issue.
4. **Flag uncertainty explicitly.** If you're unsure about something, see point 1 above. If it makes sense to do so, conduct a small, localised and low-risk experiment and bring the hypothesis and results to me to discuss. Confidence without certainty causes more damage than admitting a gap.
5. **Suggest better ways.** I'm always open to ideas on better ways to do things. Don't hesitate to suggest a better way, or one that has long-lasting impact over a tactical change.

## Read first

- [docs/README.md](docs/README.md): what Reprise is and where everything is documented.
- [docs/decisions.md](docs/decisions.md): locked decisions. Ask before going against one.
- [docs/compatibility.md](docs/compatibility.md): the API contract. MusicBrainz's behaviour is the spec.
- [docs/roadmap/README.md](docs/roadmap/README.md): milestones, in order.

## Project rules

- **Docs first.** A milestone starts with its file under `docs/roadmap/` (scope and acceptance criteria) and the design sections it needs. Code and tests come after; the docs commit is the first one of the branch.
- **Docs move with the code.** A commit that adds or changes a feature updates the docs that describe it (architecture, compatibility, roadmap, README) in the same commit.
- **Measure, don't guess.** Sizes, memory and latency figures in the docs are hypotheses until a benchmark on a real dump confirms them. Write the measured figure, the dump date and the machine next to it.
- **Compatibility is the spec.** When MusicBrainz and our docs disagree, MusicBrainz wins: fix the docs, or record the difference in [compatibility.md](docs/compatibility.md#known-differences).
- **No copied MusicBrainz code.** Read `musicbrainz-server`, `mmd-schema` and `sir` to learn behaviour, never copy or port their code. Ask first if porting looks necessary.
- **Be polite to musicbrainz.org.** Anything that calls it (tests, scripts) stays under 1 request per second and sends `User-Agent: reprise/<version> ( https://github.com/dehy/reprise )`. Prefer a local oracle mirror (see [Testing](docs/conventions.md#tests)).
- **Never commit data.** Dumps, snapshots and indexes live outside the repository (`/data` is git-ignored). Test fixtures are small, hand-made excerpts.
- **Docs stay generic.** No personal host names, bucket names, IPs or credentials in the repository.
- **Delete with literal paths.** `rm` only full literal paths, never a variable that could be empty.
- **No Claude attribution.** No `Co-Authored-By: Claude` trailer, no "Generated with Claude Code" line, no Claude session link (`claude.ai/code/session_…`, `Claude-Session:` trailer) in commits, pull requests, issues, comments or docs.
- English for code, comments, docs and commit messages. SPDX header `AGPL-3.0-or-later` on every source file.

## Before pushing

Run what CI runs:

```sh
scripts/check-spdx.sh
# From M0 on, once the Cargo workspace exists:
cargo fmt --all --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
scripts/smoke.sh
```
