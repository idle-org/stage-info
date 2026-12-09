# Releases

GitHub (`https://github.com/idle-org/stage-info`) is the primary repository and
publishes the releases. Jenkins (`Jenkinsfile`) still runs the quality gates and
badges and never creates releases.

## Website

`site/` (plain HTML, CSS and a small script, no build step) is published at
`https://idle-org.github.io/stage-info/` by `.github/workflows/pages.yml` on every
push to `main` that touches it, the screenshots in `docs/images` or the icon.
Repository setting **Pages → Source** must be **GitHub Actions**. The download
button asks the GitHub API for the latest release and links the visitor's
portable archive directly; without it, links open the latest release page.
`tests/test_site.py` checks local links, anchors and the archive name patterns.

## Gitea mirror

`idle-org/stage-info` on Gitea is a read-only copy: never push to it. After every
GitHub push (branch, tag or deletion), every 8 hours, and on a manual run,
`.github/workflows/mirror-gitea.yml` clones the GitHub branches and tags and
force-pushes them to Gitea, pruning refs that exist only there. Gitea's Jenkins
webhook then runs CI and the badges as before.

Releases are copied too: the last job of `release.yml` (`gitea`) runs
`scripts/gitea_release.py`, which waits for the mirrored tag (up to 10 minutes,
so Gitea never creates the tag on another commit), then creates the Gitea
release with the same title, message, pre-release flag and files. A re-run
updates the message and replaces files of the same name. To copy an older
release by hand, download its files into a folder and run the script with
`GITEA_TOKEN` set (see its `--help`).

Both need the GitHub repository secret `GITEA_MIRROR_TOKEN`: a Gitea token with
write access to the repository (scope `write:repository`). Without it the
workflow fails with a message naming the secret. In a local clone, disable
pushes to Gitea with `git remote set-url --push gitea DISABLED`.

## Publishing a version

1. Run every gate in [AGENTS.md](../../AGENTS.md) on the release commit.
2. Bump `version` in `Cargo.toml` and refresh `Cargo.lock` with
   `cargo update -p stage-info`.
3. In `docs/changelog.md`, rename `## Unreleased` to `## vX.Y.Z — YYYY-MM-DD` and
   start a new empty `## Unreleased` above it. That section becomes the release
   message.
4. Commit, then tag and push:

   ```sh
   git tag -a vX.Y.Z -m "Stage Info X.Y.Z" && git push origin main vX.Y.Z
   ```

`.github/workflows/release.yml` then builds and publishes the GitHub release
**Stage Info X.Y.Z**. The tag must be exactly `v` + the `Cargo.toml` version, or
the run fails before building. A version with a `-` (`0.9.0-rc.1`) is published
as a pre-release, otherwise as the latest release. Re-running the workflow for
the same tag refreshes the message and replaces the assets. A manual run
(**Run workflow**) only builds; the archives stay on the run.

## What is built

| Target | Built on | Portable bundle | cargo-binstall |
| --- | --- | --- | --- |
| `x86_64-pc-windows-gnu` | Ubuntu, `cross` | `.zip` | `.tgz` |
| `x86_64-unknown-linux-gnu` | Ubuntu, `cross` | `.tgz` | `.tgz` |
| `aarch64-apple-darwin` | `macos-latest` | `.zip` | `.tgz` |
| `x86_64-apple-darwin` | `macos-latest` | `.zip` | `.tgz` |

Plus `SHA256SUMS` over all archives. `scripts/github_release.py package` writes
the archives with the names, roots and file lists of the `portable` bundle in
[`rust-release.toml`](../../rust-release.toml), and the binstall layout that
`[package.metadata.binstall]` in `Cargo.toml` expects, so `cargo binstall --git
https://github.com/idle-org/stage-info stage-info` finds them. The cross builds use
the `Cross.toml` images, like local `rust_realease` builds. macOS binaries run
`--version` on the runner; they are not signed or notarized.

`tests/test_github_release.py` checks the tag rule, every target's archive
layout against `rust-release.toml`, the binstall metadata, the release notes,
and (when `dist/` holds a local `rust_realease` build) the Linux portable file
list against it.

## Local archives

`rust_realease . --package stage-info --config rust-release.toml --compile-only`
still builds the same archives locally (Windows and Linux) for testing before a
tag.
