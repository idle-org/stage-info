// Stage Info website: pick the visitor's system, and turn download links into
// direct links to the latest release's portable archives. Without JavaScript
// or the GitHub API, every link still opens the latest release page.
(function () {
  "use strict";

  var ASSETS = {
    windows: /^stage-info-portable-x86_64-pc-windows-gnu-v.*\.zip$/,
    linux: /^stage-info-portable-x86_64-unknown-linux-gnu-v.*\.tgz$/,
    "mac-arm": /^stage-info-portable-aarch64-apple-darwin-v.*\.zip$/,
    "mac-intel": /^stage-info-portable-x86_64-apple-darwin-v.*\.zip$/
  };
  var NAMES = { windows: "Windows", linux: "Linux", "mac-arm": "macOS (Apple Silicon)", "mac-intel": "macOS (Intel)" };

  function detectOs() {
    var platform = ((navigator.userAgentData && navigator.userAgentData.platform) || navigator.platform || "").toLowerCase();
    var agent = navigator.userAgent.toLowerCase();
    if (platform.indexOf("win") === 0 || agent.indexOf("windows") >= 0) return "windows";
    if (platform.indexOf("mac") === 0 || agent.indexOf("mac os") >= 0) return "macos";
    if (agent.indexOf("android") >= 0 || /iphone|ipad/.test(agent)) return null;
    if (platform.indexOf("linux") >= 0 || agent.indexOf("linux") >= 0) return "linux";
    return null;
  }

  // Tabs
  var tabs = Array.prototype.slice.call(document.querySelectorAll('[role="tab"]'));
  function select(os) {
    tabs.forEach(function (tab) {
      var on = tab.dataset.os === os;
      tab.setAttribute("aria-selected", on ? "true" : "false");
      tab.tabIndex = on ? 0 : -1;
      document.getElementById(tab.getAttribute("aria-controls")).hidden = !on;
    });
  }
  tabs.forEach(function (tab, i) {
    tab.addEventListener("click", function () { select(tab.dataset.os); });
    tab.addEventListener("keydown", function (event) {
      var step = event.key === "ArrowRight" ? 1 : event.key === "ArrowLeft" ? -1 : 0;
      if (!step) return;
      var next = tabs[(i + step + tabs.length) % tabs.length];
      select(next.dataset.os);
      next.focus();
    });
  });

  var os = detectOs();
  if (os) select(os);
  var mainAsset = os === "macos" ? "mac-arm" : os;

  // Latest release
  fetch("https://api.github.com/repos/idle-org/stage-info/releases/latest", { headers: { Accept: "application/vnd.github+json" } })
    .then(function (response) { return response.ok ? response.json() : Promise.reject(response.status); })
    .then(function (release) {
      var urls = {};
      (release.assets || []).forEach(function (asset) {
        Object.keys(ASSETS).forEach(function (key) {
          if (ASSETS[key].test(asset.name)) urls[key] = asset.browser_download_url;
        });
      });
      document.querySelectorAll("a.dl[data-asset]").forEach(function (link) {
        var url = urls[link.dataset.asset];
        if (url) link.href = url;
      });
      var version = (release.tag_name || "").replace(/^v/, "");
      if (mainAsset && urls[mainAsset]) {
        document.getElementById("download-main").href = urls[mainAsset];
        document.getElementById("download-label").textContent = "Download for " + NAMES[mainAsset];
        document.getElementById("download-detail").textContent =
          "Version " + version + (mainAsset === "mac-arm" ? " · Intel Macs: see below" : "");
      } else if (version) {
        document.getElementById("download-detail").textContent = "Version " + version + " · Windows · Linux · macOS";
      }
      if (release.published_at) {
        var date = new Date(release.published_at).toLocaleDateString(undefined, { year: "numeric", month: "long", day: "numeric" });
        document.getElementById("release-line").textContent =
          "Version " + version + ", released " + date + ". Free and open source (MIT).";
      }
    })
    .catch(function () { /* keep the release-page links */ });
})();
