#!/usr/bin/env python3
"""GitHub release helper: tag check, release archives and release notes.

Used by `.github/workflows/release.yml`; standard library only (Python 3.11+).

    github_release.py version [--tag TAG]
        Print GitHub step outputs: version=, publish=, prerelease=. A tag must be
        exactly v<Cargo.toml version>, otherwise the run fails.
    github_release.py package --target T --binary PATH --out DIR [--version V]
        Write the cargo-binstall .tgz and the portable bundle for one target, with
        the names and layouts of rust_realease (`rust-release.toml`).
    github_release.py notes --tree-url URL [--commit SHA] --output FILE [--version V]
        Write the release message from the `## vVERSION` section of docs/changelog.md.
"""

import argparse
import io
import os
from pathlib import Path
import re
import sys
import tarfile
import tomllib
import zipfile

ROOT = Path(__file__).resolve().parents[1]
LINK_RE = re.compile(r"(\]\()([^)\s]+)(\))")
# Fixed timestamp, as rust_realease writes, so archives do not depend on checkout time.
ZIP_DATE = (1980, 1, 1, 0, 0, 0)


def cargo_package(root=ROOT):
    return tomllib.loads((Path(root) / "Cargo.toml").read_text())["package"]


def tag_outputs(version, tag):
    """Return the step outputs for ``tag`` (None or "" for a manual run)."""
    if tag and tag != f"v{version}":
        raise ValueError(f"tag {tag} does not match the Cargo.toml version (expected v{version})")
    return {
        "version": version,
        "publish": "true" if tag else "false",
        "prerelease": "true" if "-" in version else "false",
    }


def binary_name(name, target):
    return name + (".exe" if "windows" in target else "")


def binstall_archive_name(name, target, version):
    """Name (and archive root) that `[package.metadata.binstall]` points to."""
    return f"{name}-{target}-v{version}"


def _fill(template, **values):
    return re.sub(r"\{(\w+)\}", lambda m: values[m.group(1)], template)


def portable_layout(root, name, target, version):
    """Return (archive file name, format, {path in archive: source path}) for the portable bundle."""
    config = tomllib.loads((Path(root) / "rust-release.toml").read_text())
    bundle = next(b for b in config["package"]["bundles"] if b["name"] == "portable")
    if target not in bundle["targets"]:
        raise ValueError(f"target {target} is not in the portable bundle of rust-release.toml")
    values = {"name": name, "bundle": bundle["name"], "target": target, "version": version}
    archive = _fill(bundle["archive-name"], **values)
    top = _fill(bundle["root"], **values)
    fmt = bundle["formats"][target]
    files = {f"{top}/{entry['destination']}": Path(root) / entry["source"] for entry in bundle["files"]}
    return archive, fmt, top, files


def _write_tgz(path, entries):
    """``entries``: {archive path: (bytes, mode)}."""
    with tarfile.open(path, "w:gz") as tar:
        for arcname, (data, mode) in sorted(entries.items()):
            info = tarfile.TarInfo(arcname)
            info.size, info.mode, info.mtime = len(data), mode, 0
            tar.addfile(info, io.BytesIO(data))


def _write_zip(path, entries):
    with zipfile.ZipFile(path, "w", zipfile.ZIP_DEFLATED) as archive:
        for arcname, (data, mode) in sorted(entries.items()):
            info = zipfile.ZipInfo(arcname, ZIP_DATE)
            info.compress_type = zipfile.ZIP_DEFLATED
            info.external_attr = (0o100000 | mode) << 16
            archive.writestr(info, data)


def package(root, target, version, binary, out):
    """Write both archives for ``target`` into ``out``; return their paths."""
    name = cargo_package(root)["name"]
    exe = binary_name(name, target)
    data = Path(binary).read_bytes()
    out = Path(out)
    out.mkdir(parents=True, exist_ok=True)

    binstall = binstall_archive_name(name, target, version)
    binstall_path = out / f"{binstall}.tgz"
    _write_tgz(binstall_path, {f"{binstall}/{exe}": (data, 0o755)})

    archive, fmt, top, files = portable_layout(root, name, target, version)
    entries = {f"{top}/{exe}": (data, 0o755)}
    for arcname, source in files.items():
        mode = 0o755 if source.suffix == ".py" else 0o644
        entries[arcname] = (source.read_bytes(), mode)
    portable_path = out / f"{archive}.{fmt}"
    if fmt == "zip":
        _write_zip(portable_path, entries)
    elif fmt == "tgz":
        _write_tgz(portable_path, entries)
    else:
        raise ValueError(f"unsupported portable format {fmt!r} for {target}")
    return [binstall_path, portable_path]


def changelog_section(changelog, version):
    """Return the body of ``## vVERSION …`` in ``changelog``, or None."""
    lines = changelog.splitlines()
    heading = re.compile(rf"^## v{re.escape(version)}(\s|$)")
    try:
        start = next(i for i, line in enumerate(lines) if heading.match(line)) + 1
    except StopIteration:
        return None
    end = next((i for i in range(start, len(lines)) if lines[i].startswith("## ")), len(lines))
    return "\n".join(lines[start:end]).strip() or None


def absolutize_links(text, base_url, source_dir):
    """Rewrite relative Markdown links of a file in ``source_dir`` under ``base_url``."""
    def rewrite(match):
        target = match.group(2)
        if re.match(r"^[a-z][a-z0-9+.-]*:", target, re.I) or target.startswith(("#", "/")):
            return match.group(0)
        path, _, anchor = target.partition("#")
        parts = []
        for part in f"{source_dir}/{path}".split("/"):
            if part == "..":
                if parts:
                    parts.pop()
            elif part not in ("", "."):
                parts.append(part)
        url = f"{base_url.rstrip('/')}/{'/'.join(parts)}" + (f"#{anchor}" if anchor else "")
        return f"{match.group(1)}{url}{match.group(3)}"

    return LINK_RE.sub(rewrite, text)


def release_notes(root, version, tree_url, commit=""):
    body = changelog_section((Path(root) / "docs/changelog.md").read_text(), version)
    if body is None:
        raise ValueError(f"docs/changelog.md has no '## v{version}' section: move the "
                         "Unreleased entries under it before tagging")
    body = absolutize_links(body, tree_url, "docs")
    footer = ("Download the **portable** archive for your system, unzip it and run "
              "`stage-info` (`stage-info.exe` on Windows); no installation needed. "
              "On macOS the program is not signed: if it refuses to open, choose System "
              "Settings → Privacy & Security → Open Anyway. "
              "With Rust: `cargo binstall --git https://github.com/idle-org/stage-info stage-info`.\n\n"
              "Built by GitHub Actions" + (f" from commit `{commit[:12]}`" if commit else "")
              + "; checksums are in `SHA256SUMS`.")
    return f"{body}\n\n---\n\n{footer}\n"


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--root", default=str(ROOT))
    sub = parser.add_subparsers(dest="command", required=True)
    p_version = sub.add_parser("version")
    p_version.add_argument("--tag", default=os.environ.get("RELEASE_TAG", ""))
    p_package = sub.add_parser("package")
    p_package.add_argument("--target", required=True)
    p_package.add_argument("--binary", required=True)
    p_package.add_argument("--out", required=True)
    p_package.add_argument("--version")
    p_notes = sub.add_parser("notes")
    p_notes.add_argument("--tree-url", required=True)
    p_notes.add_argument("--commit", default="")
    p_notes.add_argument("--output", required=True)
    p_notes.add_argument("--version")
    args = parser.parse_args(argv)
    try:
        version = getattr(args, "version", None) or cargo_package(args.root)["version"]
        if args.command == "version":
            for key, value in tag_outputs(version, args.tag).items():
                print(f"{key}={value}")
        elif args.command == "package":
            for path in package(args.root, args.target, version, args.binary, args.out):
                print(f"wrote {path}")
        else:
            Path(args.output).write_text(release_notes(args.root, version, args.tree_url, args.commit))
    except (OSError, ValueError, KeyError) as error:
        print(f"error: {error}", file=sys.stderr)
        return 2
    return 0


if __name__ == "__main__":
    sys.exit(main())
