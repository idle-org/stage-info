# Task: move Stage Info into its own repository

Status: **done in this repository** (2026-12-09; history kept, version
continued from 0.8.9, the PowerPoint Video Monitor status interface stays in
`beffroi-tools` and is linked). Written 2026-12-08 for a separate agent session.
Requested by the repository owner.

## Goal

Stage Info becomes a standalone project, like Deckstride (`../deckstride`) and
Canvas Pilot (`../canvas-pilot`): its own Git repository with its history, its
own version number, CI, releases and documentation. `beffroi-tools` keeps only a
link to it. Nothing users rely on changes: same binary name, same preferences
file beside the executable, same discovery protocol, same portable archives.

## Decisions for the owner (ask before starting)

- **Repository name and host.** Suggested: `stage-info` on the same Gitea, owner
  `Beffroi` (this repository) or `idle-org` (Deckstride, Canvas Pilot,
  PPTX Reporter). The new path goes into `Cargo.toml` `repository` and the
  binstall URL.
- **History.** Keep it (recommended): `git filter-repo` keeps only Stage Info's
  paths, so `git blame` and the changelog's history survive. A fresh first commit
  is simpler but loses that.
- **Version.** Continue from the last shared tag (for example the next release
  is Stage Info 0.9.0), or restart at 1.0.0. Stage Info's version is today the
  workspace version shared with every other tool. Users see it in the window,
  the archives and the discovery `version` field; it is not a protocol number,
  so either choice is safe.
- **PowerPoint Video Monitor.** Stage Info only uses its HTTP status interface
  (`docs/interfaces/powerpoint-video-status.md`), no code. Decide whether that
  document stays here (Stage Info links to it) or is copied, and who owns it.

## What belongs to Stage Info

Move (with history):

- `crates/stage-info/` → the new repository root (its `src/`, `tests/`,
  `assets/`, `build.rs`).
- `docs/stage-info/` (plan, manual, README, changelog, images,
  `portable-quickstart.txt`, `tasks/`) → `docs/`.
- `docs/interfaces/stage-info.md` and `docs/interfaces/examples/stage-info-*.json`
  → `docs/interfaces/`. The tests include them by relative path
  (`include_str!("../../../docs/interfaces/examples/…")` in `tests/foundation.rs`
  and `tests/protocol.rs`): fix the paths.
- `rust-release-stage-info.toml` (release bundle overlay) → root.
- Release notes that are only about Stage Info. `docs/releases/` mixes tools per
  version: copy the Stage Info parts into the new changelog's history; do not
  rewrite this repository's release notes.

Copy, then adapt (shared today, needed by both):

- From the root `Cargo.toml`: `[workspace.package]` values (edition 2024, MIT,
  version) become plain `[package]` fields; `[profile.dev]`/`[profile.release]`
  (`debug = 0`, `strip = true`). Remove every `.workspace = true`.
- `Cargo.lock`: generate a fresh one in the new repository (`cargo generate-lockfile`),
  then check that dependency versions match the old lock (`cargo tree`), so the
  move does not also upgrade dependencies.
- `Cross.toml` (Windows and Linux images, `RUSTUP_TOOLCHAIN` passthrough).
- `scripts/create-desktop-launcher.py` and `scripts/desktop_icons.py`: the
  bundle ships them. `desktop_icons.py` lists every tool; keep only the Stage
  Info entry in the copy. Their tests and `docs/interfaces/desktop-launchers.md`
  (Stage Info part) move with them.
- `scripts/ci.py`: only the parts Stage Info uses (fmt/clippy/test/doc gates and
  the coverage gate with its 75 % floor). Keep the rule that production GUI code
  is not excluded from coverage.
- `Jenkinsfile`: a reduced copy on the same `rust_no_docker` FreeBSD jail agent,
  with the Rust gates, coverage, and the jail-specific notes (macOS and FreeBSD
  compile checks, no release uploads from CI).
- `LICENSE` (MIT) and the attribution in `docs/development/icon-prompts.json`
  for the Stage Info icon.
- The `AGENTS.md` Stage Info entry plus the general conventions it depends on
  (commit every task, changelog per change, interface docs for every save/export
  and protocol change, gates, development-phase protocol policy). Write a new
  `AGENTS.md` for the new repository from these; do not copy entries for other tools.

Stays here, edited to point to the new repository:

- `Cargo.toml`: remove `crates/stage-info` from `members`.
- `AGENTS.md`: replace the Stage Info entry with a short "standalone sibling"
  entry like Deckstride's (link only; do not add it back as a workspace member
  or publish its badges or releases).
- `README.md`, `docs/README.md`, `docs/changelogs.md`, `docs/interfaces/README.md`,
  `docs/development/releases.md` (`--package stage-info` examples): links to the
  new repository instead of local paths.
- `scripts/desktop_icons.py`: drop the `stage-info` entry (and its test cases)
  if no other bundle here ships it.
- The `Jenkinsfile`/`scripts/ci.py` workspace lists, badge workflow (three SVGs)
  and coverage: confirm they no longer mention Stage Info and the badge count
  is still right.
- Old `docs/releases/v0.8.x.md` stay unchanged: they are history.

## Steps

1. Confirm the decisions above with the owner.
2. In a scratch clone: `git filter-repo --path crates/stage-info --path docs/stage-info
   --path docs/interfaces/stage-info.md --path-glob 'docs/interfaces/examples/stage-info-*'
   --path rust-release-stage-info.toml` plus `--path-rename` to the new layout.
   Check `git log --stat` keeps the expected commits.
3. Add the copied/adapted files (above) in one commit in the new repository:
   `Cargo.toml` without workspace inheritance, lockfile, `Cross.toml`,
   scripts, `Jenkinsfile`, `AGENTS.md`, `LICENSE`, root `README.md` (short, from
   `docs/stage-info/README.md`, with links fixed).
4. Fix every relative path: `include_str!` in tests, links in the manual,
   plan, changelog and interface doc (`../interfaces/…`, `../../crates/stage-info/…`
   such as the icon in the README), the bundle overlay's `workspace-relative`
   sources, and `build.rs`/asset paths.
5. Run every gate in the new repository: `cargo fmt --check`, clippy with
   warnings denied for Linux, Windows (`x86_64-pc-windows-gnu`, via `cross`),
   macOS and FreeBSD; `cargo test` on Linux and under Wine; rustdoc with
   `-D warnings`; coverage (≥ 75 %, nothing excluded). Then
   `rust_realease . --package stage-info --config rust-release-stage-info.toml
   --compile-only` and compare the archive contents with the last release.
6. In `beffroi-tools`: remove the moved paths, apply the "stays here" edits,
   run this repository's gates (Python unittest suite and Rust gates for the
   remaining members), and commit.
7. Create the remote repository and push only after the owner says so. Do not
   tag or release from this task.

## Checks that prove nothing broke for users

- The binary is still `stage-info` / `stage-info.exe`; `--print`, `--config`,
  `--renderer`, `--demo-data --capture` work as before.
- A `stage-info.json` written by the last release still loads (v1/v2/v3
  migration tests pass unchanged).
- Discovery: a build from the new repository and one from the old workspace
  (same protocol) see each other over loopback (`tests/foundation.rs`).
- Portable archives contain the same files (icons, launcher scripts, license,
  `README.txt`).
- The manual's screenshots still load from their new relative paths.

## Docs, gates, commit

In the new repository: changelog Unreleased ("moved to its own repository; no
user-visible change"), README links. Here: a changelog entry in
`docs/changelogs.md` pointing to the new home. Commit in both repositories;
do not push or release without the owner's go-ahead.
