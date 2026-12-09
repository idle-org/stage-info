from html.parser import HTMLParser
from pathlib import Path
import unittest

ROOT = Path(__file__).resolve().parents[1]
SITE = ROOT / "site"
WORKFLOW = ROOT / ".github/workflows/pages.yml"


class Links(HTMLParser):
    def __init__(self):
        super().__init__()
        self.refs, self.ids = [], set()

    def handle_starttag(self, tag, attrs):
        attrs = dict(attrs)
        if "id" in attrs:
            self.ids.add(attrs["id"])
        for key in ("src", "href"):
            if attrs.get(key):
                self.refs.append(attrs[key])


def published(path):
    """Where a site-relative path comes from once pages.yml assembles the site."""
    if path.startswith("images/"):
        return ROOT / "docs" / path
    if path == "app-icon.png":
        return ROOT / "assets/app-icon.png"
    return SITE / path


class SiteTests(unittest.TestCase):
    def setUp(self):
        self.page = Links()
        self.page.feed((SITE / "index.html").read_text())

    def test_local_files_and_anchors_exist(self):
        for ref in self.page.refs:
            with self.subTest(ref=ref):
                if ref.startswith("#"):
                    self.assertIn(ref[1:], self.page.ids)
                elif not ref.startswith(("https://", "http://", "mailto:")):
                    self.assertTrue(published(ref).is_file(), ref)

    def test_script_targets_exist(self):
        script = (SITE / "app.js").read_text()
        for element in ("download-main", "download-label", "download-detail", "release-line"):
            self.assertIn(element, self.page.ids)
            self.assertIn(f'"{element}"', script)
        for asset in ("windows", "linux", "mac-arm", "mac-intel"):
            self.assertIn(f'data-asset="{asset}"', (SITE / "index.html").read_text())

    def test_download_patterns_match_release_archives(self):
        script = (SITE / "app.js").read_text()
        for target in ("x86_64-pc-windows-gnu-v.*\\.zip", "x86_64-unknown-linux-gnu-v.*\\.tgz",
                       "aarch64-apple-darwin-v.*\\.zip", "x86_64-apple-darwin-v.*\\.zip"):
            self.assertIn(f"stage-info-portable-{target}", script)

    def test_workflow_assembles_what_the_page_uses(self):
        text = WORKFLOW.read_text()
        self.assertIn("cp site/* _site/", text)
        self.assertIn("cp docs/images/*.png _site/images/", text)
        self.assertIn("cp assets/app-icon.png _site/", text)
        self.assertIn("actions/deploy-pages", text)


if __name__ == "__main__":
    unittest.main()
