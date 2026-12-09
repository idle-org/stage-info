#!/usr/bin/env python3
"""Copy a GitHub release to the Gitea mirror: same tag, title, message and files.

Used by `.github/workflows/release.yml` after the GitHub release is published;
standard library only (Python 3.11+). The token comes from GITEA_TOKEN.

    gitea_release.py --tag v1.2.3 --title "Stage Info 1.2.3" --notes-file notes.md \\
        --dir dist [--prerelease] [--wait 600]

The tag must already be on Gitea (the mirror workflow pushes it); the script
waits up to --wait seconds for it rather than letting Gitea create the tag on
another commit. Running it again updates the title and message and replaces
files with the same name, so a re-run is safe.
"""

import argparse
import json
import os
from pathlib import Path
import sys
import time
import urllib.error
import urllib.parse
import urllib.request
import uuid

DEFAULT_API = "https://proxy.dandaedre.com/gitea/api/v1"
DEFAULT_REPO = "idle-org/stage-info"


class GiteaError(Exception):
    pass


class Gitea:
    def __init__(self, api, repo, token, opener=urllib.request.urlopen):
        self.base = f"{api.rstrip('/')}/repos/{repo}"
        self.token = token
        self.opener = opener

    def request(self, method, path, body=None, content_type="application/json"):
        """Return (status, parsed JSON or None); 404 is returned, other errors raise."""
        data = json.dumps(body).encode() if content_type == "application/json" and body is not None else body
        request = urllib.request.Request(self.base + path, data=data, method=method)
        request.add_header("Authorization", f"token {self.token}")
        request.add_header("Accept", "application/json")
        if data is not None:
            request.add_header("Content-Type", content_type)
        try:
            with self.opener(request, timeout=300) as response:
                raw = response.read()
                return response.status, json.loads(raw) if raw else None
        except urllib.error.HTTPError as error:
            if error.code == 404:
                return 404, None
            detail = error.read().decode(errors="replace")[:300]
            raise GiteaError(f"{method} {path}: HTTP {error.code} {detail}") from None

    def tag_exists(self, tag):
        return self.request("GET", f"/tags/{urllib.parse.quote(tag, safe='')}")[0] == 200

    def release(self, tag):
        status, body = self.request("GET", f"/releases/tags/{urllib.parse.quote(tag, safe='')}")
        return body if status == 200 else None

    def upload(self, release_id, path):
        boundary = uuid.uuid4().hex
        head = (f"--{boundary}\r\nContent-Disposition: form-data; name=\"attachment\"; "
                f"filename=\"{path.name}\"\r\nContent-Type: application/octet-stream\r\n\r\n").encode()
        body = head + path.read_bytes() + f"\r\n--{boundary}--\r\n".encode()
        name = urllib.parse.quote(path.name, safe="")
        status, _ = self.request("POST", f"/releases/{release_id}/assets?name={name}", body,
                                 f"multipart/form-data; boundary={boundary}")
        if status != 201:
            raise GiteaError(f"upload {path.name}: HTTP {status}")


def wait_for_tag(gitea, tag, timeout, sleep=time.sleep, clock=time.monotonic, log=print):
    deadline = clock() + timeout
    while not gitea.tag_exists(tag):
        if clock() >= deadline:
            raise GiteaError(f"tag {tag} did not reach Gitea within {timeout} s; "
                             "check the 'Mirror to Gitea' workflow, then re-run this job")
        log(f"waiting for tag {tag} on Gitea…")
        sleep(15)


def publish(gitea, tag, title, notes, files, prerelease=False, wait=600, log=print, **wait_args):
    """Create or update the Gitea release for ``tag`` and upload ``files``; return its id."""
    wait_for_tag(gitea, tag, wait, log=log, **wait_args)
    fields = {"name": title, "body": notes, "draft": False, "prerelease": prerelease}
    existing = gitea.release(tag)
    if existing:
        release_id = existing["id"]
        gitea.request("PATCH", f"/releases/{release_id}", fields)
        log(f"updated Gitea release {tag}")
        names = {path.name for path in files}
        for asset in existing.get("assets") or []:
            if asset["name"] in names:
                gitea.request("DELETE", f"/releases/{release_id}/assets/{asset['id']}")
    else:
        status, created = gitea.request("POST", "/releases", {"tag_name": tag, **fields})
        if status != 201:
            raise GiteaError(f"create release {tag}: HTTP {status}")
        release_id = created["id"]
        log(f"created Gitea release {tag}")
    for path in files:
        gitea.upload(release_id, path)
        log(f"uploaded {path.name}")
    return release_id


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--tag", required=True)
    parser.add_argument("--title", required=True)
    parser.add_argument("--notes-file", required=True)
    parser.add_argument("--dir", required=True, help="folder whose files become the release assets")
    parser.add_argument("--prerelease", action="store_true")
    parser.add_argument("--wait", type=int, default=600, help="seconds to wait for the tag")
    parser.add_argument("--api", default=DEFAULT_API)
    parser.add_argument("--repo", default=DEFAULT_REPO)
    args = parser.parse_args(argv)
    token = os.environ.get("GITEA_TOKEN", "").strip()
    if not token:
        print("error: GITEA_TOKEN is not set (a Gitea token with write access to the repository)",
              file=sys.stderr)
        return 2
    try:
        files = sorted(p for p in Path(args.dir).iterdir() if p.is_file())
        if not files:
            raise GiteaError(f"no files in {args.dir}")
        notes = Path(args.notes_file).read_text()
        publish(Gitea(args.api, args.repo, token), args.tag, args.title, notes, files,
                args.prerelease, args.wait)
    except (OSError, GiteaError, urllib.error.URLError) as error:
        print(f"error: {error}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
