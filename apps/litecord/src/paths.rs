//! LiteCord's two folders: config (settings, saved accounts, the log) and
//! cache (account snapshots, pictures, sounds). Nothing else asks the system
//! where they are.
//!
//! Unit tests get neither: whatever a test reaches that would read or write
//! one finds none, so `cargo test` never touches the files of the LiteCord in
//! use. (A test that needs a folder passes a temporary one.)
//!
//! A test window (started with `LITECORD_KEEP_OTHERS`, beside the LiteCord in
//! use) gets a config folder of its own, so it never rewrites that
//! LiteCord's settings.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

fn project() -> Option<directories::ProjectDirs> {
    if cfg!(test) {
        return None;
    }
    directories::ProjectDirs::from("dev", "LiteCord", "LiteCord")
}

/// Where LiteCord kept its folders up to 1.0.0: under the name of RustCord,
/// the app it started from (and still RustCord's own folders).
fn old_project() -> Option<directories::ProjectDirs> {
    if cfg!(test) {
        return None;
    }
    directories::ProjectDirs::from("dev", "RustCord", "RustCord")
}

/// `%APPDATA%\LiteCord\LiteCord\config` on Windows, `~/.config/litecord` on
/// Linux, `~/Library/Application Support/dev.LiteCord.LiteCord` on macOS.
/// A test window's is beside it, with `-test` added (see [`test_window_config`]).
pub fn config_dir() -> Option<PathBuf> {
    static DIR: OnceLock<Option<PathBuf>> = OnceLock::new();
    DIR.get_or_init(|| {
        let config = project()?.config_dir().to_path_buf();
        if test_window() {
            return Some(test_window_config(&config));
        }
        // Not the demo's (it reads no settings) nor a test window's: either
        // could run beside the LiteCord in use, and copy what it's changing.
        if !std::env::args().any(|a| a == "--demo") {
            if let Some(old) = old_project() {
                take_over_settings(old.config_dir(), &config);
            }
        }
        Some(config)
    })
    .clone()
}

/// A test window's config folder: `config-test` beside `config`. The first
/// test window copies `config` into it, so test windows start with its
/// settings and saved accounts (the logins themselves stay in the OS
/// credential store) and keep their own changes from then on. Delete the
/// folder to start again from the current settings.
fn test_window_config(config: &Path) -> PathBuf {
    let name = config.file_name().map_or_else(|| "config".into(), |n| n.to_string_lossy().into_owned());
    let dir = config.with_file_name(format!("{name}-test"));
    if !dir.exists() {
        // Copied whole, then renamed into place: a crash, or two test windows
        // starting at once, never leave half a copy.
        let partial = dir.with_file_name(format!("{name}-test.{}.partial", std::process::id()));
        if copy_settings(config, &partial, true).is_err() || std::fs::rename(&partial, &dir).is_err() {
            let _ = std::fs::remove_dir_all(&partial);
        }
    }
    dir
}

/// The first start under LiteCord's name takes a copy of the settings it
/// kept under RustCord's ([`old_project`]): copied, never moved, as they may
/// be an installed RustCord's. Copied whole, then renamed into place; if any
/// file won't copy, nothing is, and the next start tries again.
fn take_over_settings(old: &Path, new: &Path) {
    if new.exists() || !old.is_dir() {
        return;
    }
    let partial = new.with_file_name(format!("config.{}.partial", std::process::id()));
    if copy_settings(old, &partial, false).is_err() || std::fs::rename(&partial, new).is_err() {
        let _ = std::fs::remove_dir_all(&partial);
    }
}

/// Copy a config folder's settings: everything but the logs and the
/// `LITECORD_DUMP_API` hook's saved answers. With `skip_busy` (a test
/// window's copy), a file the LiteCord in use is replacing at that moment is
/// left out; otherwise it fails the copy.
fn copy_settings(from: &Path, to: &Path, skip_busy: bool) -> std::io::Result<()> {
    std::fs::create_dir_all(to)?;
    for entry in std::fs::read_dir(from)? {
        let entry = entry?;
        let (path, name) = (entry.path(), entry.file_name());
        if path.is_dir() {
            if name != "api-dump" {
                copy_settings(&path, &to.join(&name), skip_busy)?;
            }
        } else if !path.extension().is_some_and(|x| x == "log") {
            match std::fs::copy(&path, to.join(&name)) {
                Err(e) if !skip_busy => return Err(e),
                _ => {}
            }
        }
    }
    Ok(())
}

/// A side-by-side test window (`LITECORD_KEEP_OTHERS`): it leaves other
/// copies running and keeps its own settings, log and place on screen.
pub fn test_window() -> bool {
    std::env::var_os("LITECORD_KEEP_OTHERS").is_some()
}

/// `%LOCALAPPDATA%\LiteCord\LiteCord\cache` on Windows, `~/.cache/litecord`
/// on Linux, `~/Library/Caches/dev.LiteCord.LiteCord` on macOS.
pub fn cache_dir() -> Option<PathBuf> {
    project().map(|d| d.cache_dir().to_path_buf())
}

/// The browser profile of the login and captcha pages (in the cache, wiped
/// at every start by [`forget_login_pages`]).
pub fn login_page_dir() -> Option<PathBuf> {
    cache_dir().map(|d| d.join("login-page"))
}

/// Delete what the login and captcha pages' browser engine left on disk.
/// The pages are incognito and never see the token, but a profile from an
/// earlier login (before they had a folder of their own: next to the
/// program, or in the settings folder's parent) once held one in plain
/// text. Run before any page opens.
pub fn forget_login_pages() {
    let mut dirs: Vec<PathBuf> = login_page_dir().into_iter().collect();
    if cfg!(windows) {
        // WebView2's default profile folders.
        dirs.extend(std::env::current_exe().ok().map(|exe| exe.with_file_name(format!("{}.WebView2", exe.file_name().unwrap_or_default().to_string_lossy()))));
        dirs.extend(config_dir().and_then(|c| Some(c.parent()?.parent()?.join("EBWebView"))));
        // Up to 1.0.0's, under RustCord's name.
        dirs.extend(old_project().and_then(|d| Some(d.config_dir().parent()?.parent()?.join("EBWebView"))));
    }
    for dir in dirs.iter().filter(|d| d.exists()) {
        match std::fs::remove_dir_all(dir) {
            Ok(()) => log::info!("paths: cleared a login page's browser profile"),
            Err(e) => log::warn!("paths: couldn't clear a login page's browser profile ({e})"),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    /// No folder for tests, and no other way to find the real ones: a module
    /// that asked `directories` itself would hand a test the user's files.
    #[test]
    fn tests_never_reach_the_real_folders() {
        assert_eq!((super::config_dir(), super::cache_dir()), (None, None));
        let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let this = src.join("paths.rs");
        let mut dirs = vec![src];
        let mut asking: Vec<PathBuf> = Vec::new();
        while let Some(dir) = dirs.pop() {
            for path in std::fs::read_dir(&dir).unwrap().flatten().map(|e| e.path()) {
                if path.is_dir() {
                    dirs.push(path);
                } else if path != this && path.extension().is_some_and(|x| x == "rs") && std::fs::read_to_string(&path).unwrap().contains("ProjectDirs") {
                    asking.push(path);
                }
            }
        }
        assert!(asking.is_empty(), "these find LiteCord's folders without crate::paths: {asking:?}");
    }

    /// The settings kept under LiteCord's name are copied once, whole, and
    /// left where they were; a LiteCord folder already there is never touched.
    #[test]
    fn the_first_start_copies_the_old_settings_and_leaves_them() {
        let root = std::env::temp_dir().join(format!("litecord-take-over-{}", std::process::id()));
        let (old, new) = (root.join("RustCord").join("config"), root.join("LiteCord").join("config"));
        std::fs::create_dir_all(old.join("accounts").join("1")).unwrap();
        for (file, text) in [("prefs.json", r#"{"zoom":1.5}"#), ("accounts.json", "[1]"), ("accounts/1/nav.json", "{}"), ("litecord.log", "log")] {
            std::fs::write(old.join(file), text).unwrap();
        }

        super::take_over_settings(&old, &new);
        let read = |dir: &Path, file: &str| std::fs::read_to_string(dir.join(file)).ok();
        let copied = (read(&new, "prefs.json"), read(&new, "accounts.json"), read(&new, "accounts/1/nav.json"), read(&new, "litecord.log"));
        let kept = read(&old, "prefs.json");
        // Changed since: the next start leaves both folders as they are.
        std::fs::write(new.join("prefs.json"), "{}").unwrap();
        std::fs::write(old.join("prefs.json"), r#"{"zoom":2.0}"#).unwrap();
        super::take_over_settings(&old, &new);
        let after = read(&new, "prefs.json");
        let leftovers = std::fs::read_dir(new.parent().unwrap()).unwrap().count();
        let _ = std::fs::remove_dir_all(&root);
        assert_eq!(copied, (Some(r#"{"zoom":1.5}"#.into()), Some("[1]".into()), Some("{}".into()), None));
        assert_eq!((kept.as_deref(), after.as_deref(), leftovers), (Some(r#"{"zoom":1.5}"#), Some("{}"), 1));
    }

    /// Nothing to copy from: no folder is made.
    #[test]
    fn no_old_settings_make_no_folder() {
        let root = std::env::temp_dir().join(format!("litecord-take-over-none-{}", std::process::id()));
        super::take_over_settings(&root.join("old"), &root.join("new"));
        assert!(!root.exists());
    }

    /// A test window's folder starts as a copy of the settings, then stays
    /// its own: a second test window doesn't copy over what the first changed.
    #[test]
    fn a_test_window_gets_its_own_copy_of_the_settings() {
        let root = std::env::temp_dir().join(format!("litecord-test-window-config-{}", std::process::id()));
        let config = root.join("config");
        std::fs::create_dir_all(config.join("accounts").join("1")).unwrap();
        std::fs::create_dir_all(config.join("api-dump")).unwrap();
        for (file, text) in [("prefs.json", "{}"), ("accounts.json", "[]"), ("accounts/1/nav.json", "{}"), ("litecord.log", "log"), ("api-dump/0.json", "{}")] {
            std::fs::write(config.join(file), text).unwrap();
        }

        let dir = super::test_window_config(&config);
        assert_eq!(dir, root.join("config-test"));
        let copied = |file: &str| dir.join(file).exists();
        assert!(copied("prefs.json") && copied("accounts.json") && copied("accounts/1/nav.json"));
        assert!(!copied("litecord.log") && !copied("api-dump"));

        std::fs::write(dir.join("prefs.json"), r#"{"zoom":1.5}"#).unwrap();
        assert_eq!(super::test_window_config(&config), dir);
        let prefs = std::fs::read_to_string(dir.join("prefs.json")).unwrap();
        let config_prefs = std::fs::read_to_string(config.join("prefs.json")).unwrap();
        let leftovers = std::fs::read_dir(&root).unwrap().count();
        let _ = std::fs::remove_dir_all(&root);
        assert_eq!((prefs.as_str(), config_prefs.as_str(), leftovers), (r#"{"zoom":1.5}"#, "{}", 2));
    }
}
