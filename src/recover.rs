//! Preferences of a previous copy, for a new copy that has none yet.
//!
//! A newer version is usually extracted (or installed by Config Central) into
//! a new folder, so its `stage-info.json` beside the executable does not exist
//! yet. Before the window opens, Stage Info looks for the preferences of other
//! copies on this computer and copies the most recently saved one, except the
//! settings that let other machines act here, which stay off until chosen
//! again. See "Preferences of a previous copy" in `docs/interfaces/stage-info.md`.
use crate::{config::Config, platform::apps};
use std::path::{Path, PathBuf};

/// Name of the preferences file beside each copy's executable.
pub const FILE: &str = "stage-info.json";
/// Executable names that mark a folder as a Stage Info copy.
pub const EXECUTABLES: [&str; 2] = ["stage-info.exe", "stage-info"];
/// Most folders read around this copy, and again in the user's folders.
pub const BUDGET: usize = 2000;

/// Preferences found in another copy.
#[derive(Clone, Debug, PartialEq)]
pub struct Recovered {
    pub config: Config,
    /// The file they were read from.
    pub from: PathBuf,
    /// Settings that let other machines act here were on there, and are off here.
    pub remote_reset: bool,
}

/// Folders searched, most likely first: the copy the sign-in entry starts,
/// the folders around this copy (sibling versions, two levels up), then the
/// user's Downloads, Documents and Desktop. Each is `(root, depth)`.
pub fn search_roots(
    exe: &Path,
    startup: Option<&Path>,
    env: impl Fn(&str) -> Option<String>,
) -> Vec<(PathBuf, usize)> {
    let mut roots = Vec::new();
    if let Some(dir) = startup.and_then(Path::parent) {
        roots.push((dir.to_path_buf(), 0));
    }
    if let Some(around) = exe.parent().and_then(around) {
        roots.push((around.to_path_buf(), 3));
    }
    for folder in apps::user_folders(env) {
        roots.push((folder, 3));
    }
    roots
}

/// Where to look for sibling copies of the copy in `dir`: above every folder
/// a release puts it in (`stage-info-portable-…`, twice when an archive is
/// extracted into its own folder; Config Central's `stage-info/versions/<v>`),
/// or else `dir`'s parent.
fn around(dir: &Path) -> Option<&Path> {
    let release = |dir: &Path| {
        dir.file_name().is_some_and(|name| {
            let name = name.to_string_lossy().to_ascii_lowercase();
            let version = name.strip_prefix('v').unwrap_or(&name);
            name.starts_with("stage-info")
                || name == "versions"
                || version.starts_with(|c: char| c.is_ascii_digit())
        })
    };
    let mut top = dir;
    while release(top) {
        match top.parent() {
            Some(parent) if parent.parent().is_some() => top = parent,
            _ => break,
        }
    }
    if top == dir { dir.parent() } else { Some(top) }
}

/// Every other copy's preferences under `roots`, newest first: a
/// `stage-info.json` beside a Stage Info executable, other than `own`.
pub fn candidates(own: &Path, roots: &[(PathBuf, usize)]) -> Vec<PathBuf> {
    let mut found: Vec<(std::time::SystemTime, PathBuf)> = Vec::new();
    let mut add = |path: PathBuf| {
        let beside = path
            .parent()
            .is_some_and(|dir| EXECUTABLES.iter().any(|exe| dir.join(exe).is_file()));
        if beside && !same_file(&path, own) && !found.iter().any(|(_, p)| same_file(p, &path)) {
            let modified = path
                .metadata()
                .and_then(|m| m.modified())
                .unwrap_or(std::time::UNIX_EPOCH);
            found.push((modified, path));
        }
    };
    for (root, depth) in roots {
        let direct = root.join(FILE);
        if direct.is_file() {
            add(direct);
        }
        if *depth > 0 {
            for path in apps::search_folders(std::slice::from_ref(root), FILE, *depth, BUDGET) {
                add(path);
            }
        }
    }
    found.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    found.into_iter().map(|(_, path)| path).collect()
}

fn same_file(a: &Path, b: &Path) -> bool {
    match (a.canonicalize(), b.canonicalize()) {
        (Ok(a), Ok(b)) => a == b,
        _ => a == b,
    }
}

/// The newest readable preferences among `candidates`, with the settings that
/// let other machines act here turned off. Unreadable files (another version's
/// format, damaged) are skipped.
pub fn recover(candidates: &[PathBuf]) -> Option<Recovered> {
    candidates.iter().find_map(|path| {
        let mut config = Config::load(path, true).ok()?;
        let remote_reset = config.allow_remote_launch
            || config.auto_accept_remote_launch
            || config.allow_remote_network_changes
            || config.applications.iter().any(|a| a.auto_accept);
        config.allow_remote_launch = false;
        config.auto_accept_remote_launch = false;
        config.allow_remote_network_changes = false;
        for app in &mut config.applications {
            app.auto_accept = false;
        }
        config.tidy_applications();
        Some(Recovered {
            config,
            from: path.clone(),
            remote_reset,
        })
    })
}

/// For a copy whose preferences file `own` does not exist: another copy's
/// preferences, searched as [`search_roots`] says. `None` when `own` exists or
/// nothing readable was found.
pub fn find(
    own: &Path,
    exe: &Path,
    startup: Option<&Path>,
    env: impl Fn(&str) -> Option<String>,
) -> Option<Recovered> {
    if own.exists() {
        return None;
    }
    recover(&candidates(own, &search_roots(exe, startup, env)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("si-recover-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn copy(dir: &Path, preferences: Option<&str>) -> PathBuf {
        std::fs::create_dir_all(dir).unwrap();
        std::fs::write(dir.join("stage-info.exe"), b"exe").unwrap();
        if let Some(text) = preferences {
            std::fs::write(dir.join(FILE), text).unwrap();
        }
        dir.join("stage-info.exe")
    }

    fn touch_later(path: &Path, seconds: u64) {
        let file = std::fs::File::options().write(true).open(path).unwrap();
        file.set_modified(std::time::SystemTime::now() + std::time::Duration::from_secs(seconds))
            .unwrap();
    }

    #[test]
    fn newest_previous_copy_is_recovered_without_remote_permissions() {
        let root = scratch("versions");
        let old = r#"{"version": 4, "role": "Old", "sharing": false}"#;
        let newer = r#"{"version": 5, "role": "PowerPoint Main", "manual_peers": ["10.0.0.9"],
            "allow_remote_launch": true, "auto_accept_remote_launch": true,
            "allow_remote_network_changes": true,
            "applications": [{"id": "vlc", "launch": true, "auto_accept": true}]}"#;
        copy(&root.join("v0.9.0/stage-info-v0.9.0"), Some(old));
        copy(&root.join("v0.10.4"), Some(newer));
        touch_later(&root.join("v0.10.4").join(FILE), 60);
        // A stray file without an executable beside it is ignored.
        std::fs::create_dir_all(root.join("stray")).unwrap();
        std::fs::write(
            root.join("stray").join(FILE),
            r#"{"version": 5, "role": "Stray"}"#,
        )
        .unwrap();
        touch_later(&root.join("stray").join(FILE), 120);
        let exe = copy(&root.join("stage-info-v0.11.0/stage-info-v0.11.0"), None);
        let own = exe.with_file_name(FILE);

        let found = find(&own, &exe, None, |_| None).expect("a previous copy");
        assert_eq!(found.from, root.join("v0.10.4").join(FILE));
        assert_eq!(found.config.role, "PowerPoint Main");
        assert_eq!(found.config.manual_peers, ["10.0.0.9"]);
        assert!(found.remote_reset);
        assert!(!found.config.allow_remote_launch);
        assert!(!found.config.auto_accept_remote_launch);
        assert!(!found.config.allow_remote_network_changes);
        assert!(found.config.applications.iter().all(|a| !a.auto_accept));
        assert_eq!(found.config.applications[0].launch, Some(true));

        // A damaged newest file falls back to the next one.
        std::fs::write(root.join("v0.10.4").join(FILE), "{").unwrap();
        let found = find(&own, &exe, None, |_| None).unwrap();
        assert_eq!(found.config.role, "Old");
        assert!(!found.remote_reset);

        // Nothing is searched once this copy has its own file.
        std::fs::write(&own, r#"{"version": 5}"#).unwrap();
        assert_eq!(find(&own, &exe, None, |_| None), None);
    }

    #[test]
    fn copies_are_searched_above_their_release_folders() {
        let up = |dir: &str| around(Path::new(dir)).map(Path::to_path_buf);
        assert_eq!(
            up("/home/u/Downloads/stage-info-portable-v1/stage-info-portable-v1"),
            Some(PathBuf::from("/home/u/Downloads"))
        );
        assert_eq!(
            up("/c/ConfigCentral/apps/gh/stage-info/versions/0.11.0"),
            Some(PathBuf::from("/c/ConfigCentral/apps/gh"))
        );
        assert_eq!(up("/c/Tools/Stage"), Some(PathBuf::from("/c/Tools")));
    }

    #[test]
    fn startup_entry_and_user_folders_are_searched() {
        let root = scratch("elsewhere");
        let started = copy(
            &root.join("Tools/Stage Info"),
            Some(r#"{"version": 5, "role": "Timer"}"#),
        );
        let exe = copy(&root.join("deep/a/b/new"), None);
        let own = exe.with_file_name(FILE);
        let found = find(&own, &exe, Some(&started), |_| None).unwrap();
        assert_eq!(found.config.role, "Timer");

        let home = root.to_string_lossy().into_owned();
        copy(
            &root.join("Downloads/stage-info-v0.10.4/stage-info-v0.10.4"),
            Some(r#"{"version": 5, "role": "Downloaded"}"#),
        );
        let roots = search_roots(&exe, None, |k: &str| (k == "HOME").then(|| home.clone()));
        assert!(roots.contains(&(root.join("Downloads"), 3)));
        let found = recover(&candidates(&own, &roots)).unwrap();
        assert_eq!(found.config.role, "Downloaded");
    }
}
