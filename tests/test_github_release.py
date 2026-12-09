import contextlib
import io
from pathlib import Path
import sys
import tarfile
import tempfile
import tomllib
import unittest
import zipfile

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "scripts"))
import github_release as gr  # noqa: E402

WORKFLOW = ROOT / ".github/workflows/release.yml"


class TagTests(unittest.TestCase):
    def test_matching_tag_publishes(self):
        self.assertEqual(gr.tag_outputs("1.2.3", "v1.2.3"),
                         {"version": "1.2.3", "publish": "true", "prerelease": "false"})

    def test_prerelease_version(self):
        self.assertEqual(gr.tag_outputs("1.2.3-rc.1", "v1.2.3-rc.1")["prerelease"], "true")

    def test_manual_run_builds_only(self):
        self.assertEqual(gr.tag_outputs("1.2.3", "")["publish"], "false")

    def test_mismatched_tag_fails(self):
        for tag in ("v1.2.4", "1.2.3", "v1.2.3.github.rc"):
            with self.subTest(tag=tag), self.assertRaises(ValueError):
                gr.tag_outputs("1.2.3", tag)

    def test_cli_reads_cargo_version(self):
        version = gr.cargo_package()["version"]
        out, err = io.StringIO(), io.StringIO()
        with contextlib.redirect_stdout(out), contextlib.redirect_stderr(err):
            self.assertEqual(gr.main(["version", "--tag", f"v{version}"]), 0)
            self.assertEqual(gr.main(["version", "--tag", "v0.0.0-nope"]), 2)
        self.assertEqual(out.getvalue(), f"version={version}\npublish=true\nprerelease=false\n")
        self.assertIn("does not match", err.getvalue())


class PackageTests(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.dir = Path(self.tmp.name)
        self.binary = self.dir / "stage-info-bin"
        self.binary.write_bytes(b"binary")

    def tearDown(self):
        self.tmp.cleanup()

    def portable_members(self, target):
        config = tomllib.loads((ROOT / "rust-release.toml").read_text())
        bundle = config["package"]["bundles"][0]
        top = f"stage-info-portable-{target}-v9.9.9"
        exe = "stage-info.exe" if "windows" in target else "stage-info"
        return {f"{top}/{exe}"} | {f"{top}/{f['destination']}" for f in bundle["files"]}

    def test_every_release_target_matches_rust_realease_layout(self):
        config = tomllib.loads((ROOT / "rust-release.toml").read_text())
        for target in config["package"]["bundles"][0]["targets"]:
            with self.subTest(target=target):
                out = self.dir / target
                binstall, portable = gr.package(ROOT, target, "9.9.9", self.binary, out)
                exe = "stage-info.exe" if "windows" in target else "stage-info"
                self.assertEqual(binstall.name, f"stage-info-{target}-v9.9.9.tgz")
                with tarfile.open(binstall) as tar:
                    self.assertEqual(tar.getnames(), [f"stage-info-{target}-v9.9.9/{exe}"])
                    self.assertEqual(tar.getmembers()[0].mode, 0o755)
                if "windows" in target or "apple" in target:
                    self.assertEqual(portable.suffix, ".zip")
                    with zipfile.ZipFile(portable) as archive:
                        names = set(archive.namelist())
                        info = archive.getinfo(f"stage-info-portable-{target}-v9.9.9/{exe}")
                        self.assertEqual((info.external_attr >> 16) & 0o777, 0o755)
                        self.assertEqual(archive.read(info), b"binary")
                else:
                    self.assertEqual(portable.suffix, ".tgz")
                    with tarfile.open(portable) as tar:
                        names = set(tar.getnames())
                self.assertEqual(names, self.portable_members(target))

    def test_matches_local_rust_realease_archives_when_present(self):
        # Optional cross-check against archives built by rust_realease in dist/.
        built = sorted(ROOT.glob("dist/**/stage-info-portable-x86_64-unknown-linux-gnu-v*.tgz"))
        if not built:
            self.skipTest("no local rust_realease archive in dist/")
        version = built[-1].name.rsplit("-v", 1)[1].removesuffix(".tgz")
        _, ours = gr.package(ROOT, "x86_64-unknown-linux-gnu", version, self.binary, self.dir)
        with tarfile.open(built[-1]) as theirs, tarfile.open(ours) as mine:
            files = lambda tar: {m.name for m in tar.getmembers() if m.isfile()}  # noqa: E731
            self.assertEqual(files(theirs), files(mine))

    def test_binstall_metadata_points_to_these_archives(self):
        cargo = tomllib.loads((ROOT / "Cargo.toml").read_text())
        meta = cargo["package"]["metadata"]["binstall"]
        self.assertEqual(meta["pkg-url"],
                         "{ repo }/releases/download/v{ version }/{ name }-{ target }-v{ version }.tgz")
        self.assertEqual(meta["bin-dir"], "{ name }-{ target }-v{ version }/{ bin }{ binary-ext }")
        self.assertEqual(cargo["package"]["repository"], "https://github.com/idle-org/stage-info")

    def test_unknown_target_is_refused(self):
        with self.assertRaises(ValueError):
            gr.package(ROOT, "riscv64gc-unknown-linux-gnu", "9.9.9", self.binary, self.dir)


class NotesTests(unittest.TestCase):
    CHANGELOG = ("# Log\n\n## Unreleased\n\n- next\n\n## v1.2.3 — 2026-01-02\n\n"
                 "- See [manual](manual.md#tabs) and [plan](../AGENTS.md), "
                 "[web](https://example.com), [top](#log).\n\n## v1.2.2 — 2026-01-01\n\n- old\n")

    def test_section(self):
        body = gr.changelog_section(self.CHANGELOG, "1.2.3")
        self.assertTrue(body.startswith("- See"))
        self.assertNotIn("old", body)
        self.assertIsNone(gr.changelog_section(self.CHANGELOG, "1.2"))
        self.assertIsNone(gr.changelog_section(self.CHANGELOG, "9.9.9"))

    def test_links_are_absolute(self):
        text = gr.absolutize_links(gr.changelog_section(self.CHANGELOG, "1.2.3"), "https://x/blob/v1/", "docs")
        self.assertIn("(https://x/blob/v1/docs/manual.md#tabs)", text)
        self.assertIn("(https://x/blob/v1/AGENTS.md)", text)
        self.assertIn("(https://example.com)", text)
        self.assertIn("(#log)", text)

    def test_real_changelog_release(self):
        text = gr.release_notes(ROOT, "0.8.9", "https://github.com/idle-org/stage-info/blob/v0.8.9",
                                "0123456789abcdef")
        self.assertIn("https://github.com/idle-org/stage-info/blob/v0.8.9/docs/manual.md", text)
        self.assertIn("`0123456789ab`", text)
        with self.assertRaises(ValueError):
            gr.release_notes(ROOT, "0.0.1", "https://x")


class WorkflowTests(unittest.TestCase):
    def test_workflow_builds_every_release_target(self):
        text = WORKFLOW.read_text()
        config = tomllib.loads((ROOT / "rust-release.toml").read_text())
        for target in config["package"]["bundles"][0]["targets"]:
            self.assertIn(f"- {target}\n", text)
        self.assertIn('tags: ["v*"]', text)
        self.assertIn("scripts/github_release.py package", text)
        self.assertIn("scripts/github_release.py notes", text)

    def test_mirror_copies_branches_and_tags_to_gitea(self):
        text = (ROOT / ".github/workflows/mirror-gitea.yml").read_text()
        self.assertIn("https://proxy.dandaedre.com/gitea/idle-org/stage-info.git", text)
        self.assertIn("push --force --prune", text)
        self.assertIn("'refs/heads/*:refs/heads/*' 'refs/tags/*:refs/tags/*'", text)
        self.assertIn("secrets.GITEA_MIRROR_TOKEN", text)
        self.assertNotIn("--mirror", text)  # would also push GitHub's refs/pull/*


if __name__ == "__main__":
    unittest.main()
