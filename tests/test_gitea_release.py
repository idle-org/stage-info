from email import message_from_bytes
from email.policy import HTTP
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import json
from pathlib import Path
import re
import sys
import tempfile
import threading
import unittest
from urllib.parse import parse_qs, urlparse

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "scripts"))
import gitea_release as gr  # noqa: E402

PREFIX = "/api/v1/repos/idle-org/stage-info"


class FakeGitea:
    """Just enough of the Gitea release API, in memory."""

    def __init__(self):
        self.tags = set()
        self.releases = {}  # tag -> release dict
        self.calls = []
        self.tokens = set()
        fake = self

        class Handler(BaseHTTPRequestHandler):
            def log_message(self, *args):
                pass

            def reply(self, status, body=None):
                data = json.dumps(body).encode() if body is not None else b""
                self.send_response(status)
                self.send_header("Content-Length", str(len(data)))
                self.end_headers()
                self.wfile.write(data)

            def handle_any(self):
                fake.tokens.add(self.headers.get("Authorization"))
                url = urlparse(self.path)
                path = url.path.removeprefix(PREFIX)
                length = int(self.headers.get("Content-Length") or 0)
                raw = self.rfile.read(length)
                fake.calls.append((self.command, path))
                if self.command == "GET" and (m := re.fullmatch(r"/tags/(.+)", path)):
                    return self.reply(200 if m[1] in fake.tags else 404, {})
                if self.command == "GET" and (m := re.fullmatch(r"/releases/tags/(.+)", path)):
                    release = fake.releases.get(m[1])
                    return self.reply(200, release) if release else self.reply(404, {})
                if self.command == "POST" and path == "/releases":
                    body = json.loads(raw)
                    release = {"id": len(fake.releases) + 1, "assets": [], **body}
                    fake.releases[body["tag_name"]] = release
                    return self.reply(201, release)
                if m := re.fullmatch(r"/releases/(\d+)(/assets(?:/(\d+))?)?", path):
                    release = next(r for r in fake.releases.values() if r["id"] == int(m[1]))
                    if self.command == "PATCH":
                        release.update(json.loads(raw))
                        return self.reply(200, release)
                    if self.command == "POST" and m[2]:
                        message = message_from_bytes(
                            b"Content-Type: " + self.headers["Content-Type"].encode() + b"\r\n\r\n" + raw,
                            policy=HTTP)
                        part = next(message.iter_parts())
                        assert part.get_param("name", header="content-disposition") == "attachment"
                        name = parse_qs(url.query)["name"][0]
                        asset = {"id": 100 + len(release["assets"]), "name": name,
                                 "data": part.get_payload(decode=True).decode()}
                        release["assets"].append(asset)
                        return self.reply(201, asset)
                    if self.command == "DELETE" and m[3]:
                        release["assets"] = [a for a in release["assets"] if a["id"] != int(m[3])]
                        return self.reply(204)
                return self.reply(500, {"message": f"unexpected {self.command} {path}"})

            do_GET = do_POST = do_PATCH = do_DELETE = handle_any

        self.server = ThreadingHTTPServer(("127.0.0.1", 0), Handler)
        self.api = f"http://127.0.0.1:{self.server.server_address[1]}/api/v1"
        threading.Thread(target=self.server.serve_forever, daemon=True).start()

    def close(self):
        self.server.shutdown()
        self.server.server_close()


class GiteaReleaseTests(unittest.TestCase):
    def setUp(self):
        self.fake = FakeGitea()
        self.gitea = gr.Gitea(self.fake.api, "idle-org/stage-info", "secret")
        self.tmp = tempfile.TemporaryDirectory()
        self.dir = Path(self.tmp.name)
        for name, data in (("a.zip", "one"), ("SHA256SUMS", "sums")):
            (self.dir / name).write_text(data)
        self.files = sorted(self.dir.iterdir())
        self.log = []

    def tearDown(self):
        self.fake.close()
        self.tmp.cleanup()

    def publish(self, **kwargs):
        return gr.publish(self.gitea, "v1.0.0", "Stage Info 1.0.0", "notes", self.files,
                          log=self.log.append, **kwargs)

    def test_creates_release_with_files(self):
        self.fake.tags.add("v1.0.0")
        self.publish()
        release = self.fake.releases["v1.0.0"]
        self.assertEqual((release["name"], release["body"], release["prerelease"]),
                         ("Stage Info 1.0.0", "notes", False))
        self.assertEqual({a["name"]: a["data"] for a in release["assets"]},
                         {"a.zip": "one", "SHA256SUMS": "sums"})
        self.assertEqual(self.fake.tokens, {"token secret"})

    def test_rerun_updates_and_replaces_files(self):
        self.fake.tags.add("v1.0.0")
        self.publish()
        (self.dir / "a.zip").write_text("two")
        gr.publish(self.gitea, "v1.0.0", "Stage Info 1.0.0", "new notes", self.files,
                   prerelease=True, log=self.log.append)
        release = self.fake.releases["v1.0.0"]
        self.assertEqual(len(self.fake.releases), 1)
        self.assertEqual((release["body"], release["prerelease"]), ("new notes", True))
        self.assertEqual(sorted((a["name"], a["data"]) for a in release["assets"]),
                         [("SHA256SUMS", "sums"), ("a.zip", "two")])

    def test_waits_for_the_mirrored_tag(self):
        sleeps = []

        def sleep(seconds):
            sleeps.append(seconds)
            self.fake.tags.add("v1.0.0")  # the mirror workflow pushes it meanwhile

        self.publish(sleep=sleep)
        self.assertEqual(sleeps, [15])
        self.assertIn("v1.0.0", self.fake.releases)

    def test_never_creates_a_release_without_the_tag(self):
        clock = iter([0, 0, 700])
        with self.assertRaisesRegex(gr.GiteaError, "did not reach Gitea"):
            self.publish(wait=600, sleep=lambda s: None, clock=lambda: next(clock))
        self.assertEqual(self.fake.releases, {})

    def test_cli_needs_token(self):
        import contextlib
        import io
        import os
        from unittest import mock
        with mock.patch.dict(os.environ, {"GITEA_TOKEN": ""}), \
                contextlib.redirect_stderr(io.StringIO()) as err:
            self.assertEqual(gr.main(["--tag", "v1", "--title", "t", "--notes-file", "x", "--dir", "."]), 2)
        self.assertIn("GITEA_TOKEN", err.getvalue())

    def test_cli_end_to_end(self):
        import contextlib
        import io
        import os
        from unittest import mock
        self.fake.tags.add("v1.0.0")
        notes = Path(self.tmp.name + "-notes.md")
        notes.write_text("hello")
        self.addCleanup(notes.unlink)
        with mock.patch.dict(os.environ, {"GITEA_TOKEN": "secret"}), contextlib.redirect_stdout(io.StringIO()):
            code = gr.main(["--api", self.fake.api, "--tag", "v1.0.0", "--title", "T",
                            "--notes-file", str(notes), "--dir", str(self.dir)])
        self.assertEqual(code, 0)
        self.assertEqual(self.fake.releases["v1.0.0"]["body"], "hello")


class WorkflowTests(unittest.TestCase):
    def test_release_workflow_copies_to_gitea(self):
        text = (ROOT / ".github/workflows/release.yml").read_text()
        self.assertIn("scripts/gitea_release.py", text)
        self.assertIn("secrets.GITEA_MIRROR_TOKEN", text)
        self.assertIn("needs.release.outputs.publish == 'true'", text)


if __name__ == "__main__":
    unittest.main()
