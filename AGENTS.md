# Stage Info

Stage Info is a Rust/egui app for quick event-crew network and display
information; Windows is the primary target. It moved from `beffroi-tools`
(Gitea `Beffroi/beffroi-tools`) to this repository, `idle-org/stage-info`, with
its history; GitHub (`https://github.com/idle-org/stage-info`) is now the primary
remote and publishes releases; Gitea is a mirror updated by
`.github/workflows/mirror-gitea.yml` (never push to it). Keep the binary name `stage-info`, the preferences file beside the
executable, the discovery protocol and the portable archive layout unchanged
for users unless a task says otherwise. See `docs/plan.md`.

## Application rules

- Windows uses `GetAdaptersAddresses` and `QueryDisplayConfig`; Linux uses
  `getifaddrs`, Wayland and X11; macOS has network only. Native code copies raw
  values into `src/platform/classify.rs` records, whose translation rules are
  tested on every host. Collection runs off the UI thread with per-section errors.
- Keep demo data explicit, desktop pixels separate from active signal pixels,
  and preferences portable beside the executable.
- The only system setting it changes, besides the startup entry below, is the
  Windows-only "Match signal to
  desktop" and its reverse "Let the driver scale" (`src/platform/display_mode.rs`): keep its validation (CDS_TEST,
  SDC_VALIDATE), session-only apply, check of the signal really sent, and countdown restore.
- "Start Stage Info when I sign in" (`src/platform/autostart.rs`) writes or
  removes one per-user startup entry, only on the user's click, never with
  demo data (format in `docs/interfaces/desktop-launchers.md`).
- The only network change is the remote IPv4 change (`src/platform/net_change.rs`):
  Windows, elevated, opt-in, local consent, journal before applying, keep only
  when confirmed over the new address, otherwise restore (also at start-up).
  Local network settings stay read-only.
- The discovery protocol is in a development phase: breaking changes are
  allowed per release if they bump the protocol and are announced, until the
  owner declares it stable (see `docs/interfaces/stage-info.md`). Protocol
  readers stay tolerant (only app, protocol, type and id required; unknown
  fields, enum values, types and requests ignored; invalid values dropped one by
  one) and writers never change a field's meaning.
- Optional `src/discovery/` finds other copies (mDNS on two ports, broadcast,
  TCP, manual IPs); keep every channel isolated so failures stay visible and
  never affect local readings, and never share demo data.
- Show applications come from the fixed catalog in `src/platform/apps.rs` and
  the user's own list (preferences `applications`) only; only entries the user
  allows may be launched/relaunched (by default PowerPoint Video Monitor;
  Windows), never ending a process without a second confirmation. Its HTTP status interface is
  owned and documented by `beffroi-tools`
  (`docs/interfaces/powerpoint-video-status.md` there); link to it, do not copy it.
- Anything another machine asks goes through `src/discovery/requests.rs`:
  opt-in setting, capability, and local consent on the target. The only
  exception is the opt-in "accept without asking" for application launch
  requests (all allowed applications or chosen ones); never for network changes.

## Repository layout

- `src/`, `tests/`, `assets/`, `build.rs`: the application, its tests and artwork.
- `site/`: the GitHub Pages website (`.github/workflows/pages.yml` adds the
  screenshots from `docs/images` and the icon); keep it in step with the README.
- `docs/`: overview (`README.md`), manual, plan, changelog, `tasks/`, images
  and `portable-quickstart.txt` (the archives' `README.txt`).
- `docs/interfaces/`: preferences, protocol, text summary, rollback journal and
  desktop launcher contracts, with examples the tests include.
- `rust-release.toml`: portable bundle overlay for `rust_realease`, also read by
  the GitHub release workflow.
- `.github/workflows/release.yml`: builds every target and publishes the GitHub
  release on a `vX.Y.Z` tag push; `mirror-gitea.yml` copies every branch and
  tag to Gitea, and `release.yml` copies each release to Gitea
  (`docs/development/releases.md`).
- `scripts/` and `tests/*.py`: CI coverage gate and badges, desktop launcher
  helper, GitHub release helper (`github_release.py`).
- `Jenkinsfile`: CI on the `rust_no_docker` FreeBSD jail agent.

## Working conventions

- Prefer the standard library and existing dependencies; keep Python scripts
  standard-library only (Python 3.11+).
- Provide useful progress and actionable errors. Terminal colors respect
  `NO_COLOR` and disappear when output is redirected.
- For each change, add a succinct entry to `docs/changelog.md` (Unreleased until
  tagged): what changed and any useful testing note or limitation. Update the
  README, manual and plan when options or workflows change.
- Document every persistent save/export format and the discovery protocol under
  `docs/interfaces/`: field names, units, precision, versioning, validation,
  omissions, import/round-trip behavior and compatibility. Update the interface
  docs, examples and regression tests in the same task as any schema change.
  Version breaking changes explicitly; provide a tested migration or a clear
  unsupported-version error.
- Gates: `cargo fmt --all --check`, `cargo clippy --locked --workspace
  --all-targets --all-features -- -D warnings` (also for `x86_64-pc-windows-gnu`
  via `cross`), `cargo test --locked --workspace --all-features`,
  `RUSTDOCFLAGS="-D warnings" cargo doc --locked --workspace --all-features --no-deps`,
  `python3 -m unittest discover -s tests -v`, and `python3 scripts/ci.py coverage`
  (floor 75 % in `coverage.toml`). Do not exclude production GUI code to raise
  the reported percentage. Report any checks that could not be completed.
- Jenkins CI never creates releases or uploads release binaries; it publishes
  exactly three badge SVGs from main during cleanup. Only the GitHub release
  workflow publishes releases, and only from a pushed `vX.Y.Z` tag that matches
  `Cargo.toml`.

## Commit every task

- Every completed task that changes repository files ends with a Git commit.
- Inspect the working tree first. Stage only changes belonging to the task;
  preserve unrelated or pre-existing changes.
- Use a concise, descriptive commit message.
- Do not commit generated exports, temporary files, credentials or caches.
- Include the commit hash and validation summary in the final response. If
  committing is blocked, say why and list the uncommitted changes.
- Read-only tasks need no empty commit. Do not push unless requested.
