//! Reusable online installers. Each run pins one signed build to the latest stable tag.
#![cfg_attr(windows, windows_subsystem = "windows")]

#[path = "../../../release.rs"]
mod release;

fn main() {
    std::process::exit(web::run());
}

mod web {
    use super::release::{self, RELEASES};
    use sha2::{Digest, Sha256};
    use std::{fs, io::Write, path::Path, time::Duration};
    #[cfg(windows)]
    use windows::core::{w, HSTRING};
    #[cfg(windows)]
    use windows::Win32::{
        System::Com::{
            CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_INPROC_SERVER,
            COINIT_APARTMENTTHREADED,
        },
        UI::Shell::{CLSID_ProgressDialog, IProgressDialog, PROGDLG_NOTIME},
        UI::WindowsAndMessaging::{MessageBoxW, MB_ICONERROR},
    };

    include!("../../../update_signature.rs");
    type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

    fn version(page: &str) -> Result<&str> {
        let v = release::version(page).ok_or("Invalid LiteCord release page or version")?;
        if release::numbers(v) < release::numbers(env!("CARGO_PKG_VERSION")) {
            return Err("The latest release is older than this installer.".into());
        }
        Ok(v)
    }

    async fn sidecar(client: &reqwest::Client, url: String) -> Result<String> {
        let mut r = client.get(url).send().await?.error_for_status()?;
        let mut bytes = Vec::new();
        while let Some(chunk) = r.chunk().await? {
            if bytes.len() + chunk.len() > 4096 {
                return Err("Invalid release metadata".into());
            }
            bytes.extend_from_slice(&chunk);
        }
        Ok(String::from_utf8(bytes)?)
    }

    fn check(sum: &str, sig: &str, v: &str) -> Result<String> {
        let hash = sum
            .split_whitespace()
            .next()
            .unwrap_or("")
            .to_ascii_lowercase();
        if hash.len() != 64
            || !hash.bytes().all(|b| b.is_ascii_hexdigit())
            || !signed_by(UPDATE_KEY.as_ref(), v, &hash, sig)
        {
            return Err("The release signature is missing or invalid.".into());
        }
        Ok(hash)
    }

    async fn download(
        file: &Path,
        progress: impl Fn(&str, u64, u64) -> Result<()>,
    ) -> Result<String> {
        let client = reqwest::Client::builder()
            .user_agent(concat!("LiteCordSetup/", env!("CARGO_PKG_VERSION")))
            .https_only(true)
            .connect_timeout(Duration::from_secs(15))
            .timeout(Duration::from_secs(45))
            .build()?;
        // Resolve once so a new release midway through a download cannot mix versions.
        let page = client
            .get(format!("{RELEASES}/latest"))
            .send()
            .await?
            .error_for_status()?;
        let v = version(page.url().as_str())?;
        let index = if cfg!(windows) {
            0
        } else if cfg!(target_os = "linux") {
            1
        } else {
            2
        };
        let url = release::url(v, &release::files(v)[index]);
        let sum = sidecar(&client, format!("{url}.sha256")).await?;
        let sig = sidecar(&client, format!("{url}.sig")).await?;
        let hash = check(&sum, &sig, v)?;
        progress(v, 0, 0)?;
        let mut response = client
            .get(url)
            .timeout(Duration::from_secs(1800))
            .send()
            .await?
            .error_for_status()?;
        let total = response.content_length().unwrap_or(0);
        let mut out = fs::File::create_new(file)?;
        let mut digest = Sha256::new();
        let mut done = 0;
        while let Some(chunk) = response.chunk().await? {
            done += chunk.len() as u64;
            if done > 512 * 1024 * 1024 {
                return Err("Download exceeds 512 MB".into());
            }
            out.write_all(&chunk)?;
            digest.update(&chunk);
            progress(v, done, total)?;
        }
        out.flush()?;
        if format!("{:x}", digest.finalize()) != hash {
            return Err("Download checksum mismatch.".into());
        }
        Ok(v.to_owned())
    }

    struct Work(std::path::PathBuf);
    impl Work {
        fn create() -> Result<Self> {
            let mut id = [0; 16];
            getrandom::getrandom(&mut id).map_err(|_| "Cannot prepare a temporary folder")?;
            let dir =
                std::env::temp_dir().join(format!("LiteCord-{:032x}", u128::from_le_bytes(id)));
            #[cfg_attr(not(unix), allow(unused_mut))]
            let mut builder = fs::DirBuilder::new();
            #[cfg(unix)]
            std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
            builder.create(&dir)?;
            Ok(Self(dir))
        }
    }
    impl Drop for Work {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[cfg(windows)]
    fn install(silent: bool) -> Result<i32> {
        let work = Work::create()?;
        let file = work.0.join("setup.exe");
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        let dialog: Option<IProgressDialog> = if silent {
            None
        } else {
            unsafe {
                let d: IProgressDialog =
                    CoCreateInstance(&CLSID_ProgressDialog, None, CLSCTX_INPROC_SERVER)?;
                d.SetTitle(w!("LiteCord Setup"))?;
                d.SetLine(
                    1,
                    w!("Checking for the latest LiteCord release…"),
                    false,
                    None,
                )?;
                d.StartProgressDialog(None, None, PROGDLG_NOTIME, None)?;
                Some(d)
            }
        };
        let result = rt.block_on(async {
            let mut task = std::pin::pin!(download(&file, |v, done, total| {
                if let Some(d) = &dialog {
                    unsafe {
                        if done == 0 {
                            d.SetLine(
                                1,
                                &HSTRING::from(format!("Downloading LiteCord {v}")),
                                false,
                                None,
                            )?;
                        } else if total > 0 {
                            d.SetProgress64(done, total)?;
                        }
                    }
                }
                Ok(())
            }));
            loop {
                if let Some(d) = &dialog {
                    if unsafe { d.HasUserCancelled().as_bool() } {
                        return Ok(false);
                    }
                }
                if let Ok(result) =
                    tokio::time::timeout(Duration::from_millis(150), &mut task).await
                {
                    return result.map(|_| true);
                }
            }
        });
        if let Some(d) = dialog {
            unsafe {
                let _ = d.StopProgressDialog();
            }
        }
        if !result? {
            return Ok(1223);
        }
        let status = std::process::Command::new(&file)
            .args(std::env::args_os().skip(1))
            .status()?;
        Ok(status.code().unwrap_or(1))
    }

    #[cfg(windows)]
    pub fn run() -> i32 {
        let silent = litecord_setup::Options::from_args().silent;
        unsafe {
            let initialized = CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_ok();
            let result = install(silent);
            if initialized {
                CoUninitialize();
            }
            match result {
                Ok(code) => code,
                Err(e) => {
                    if !silent {
                        let message = HSTRING::from(format!("LiteCord could not be installed.\n\n{e}\n\nCheck your connection and try again."));
                        MessageBoxW(None, &message, w!("LiteCord Setup"), MB_ICONERROR);
                    }
                    1
                }
            }
        }
    }

    #[cfg(target_os = "linux")]
    fn install_package(file: &Path, v: &str) -> Result<()> {
        use std::process::Command;
        let dir = file.parent().unwrap();
        let unpack = Command::new("tar")
            .arg("-xzf")
            .arg(file)
            .arg("-C")
            .arg(dir)
            .status()?;
        if !unpack.success() {
            return Err("Could not unpack LiteCord.".into());
        }
        let script = dir.join(format!("LiteCord-{v}-linux-x86_64/install.sh"));
        if !Command::new("/bin/sh").arg(script).status()?.success() {
            return Err("Linux installation failed.".into());
        }
        Ok(())
    }

    #[cfg(target_os = "macos")]
    fn install_package(file: &Path, _: &str) -> Result<()> {
        let output = std::process::Command::new("/bin/sh")
            .args([
                "-c",
                include_str!("../../../../packaging/macos/install.sh"),
                "LiteCord",
            ])
            .arg(file)
            .arg(file.with_file_name("mount"))
            .output()?;
        if !output.status.success() {
            return Err(String::from_utf8_lossy(&output.stderr)
                .trim()
                .to_owned()
                .into());
        }
        Ok(())
    }

    #[cfg(unix)]
    fn install() -> Result<()> {
        let work = Work::create()?;
        let file = work.0.join(if cfg!(target_os = "macos") {
            "package.dmg"
        } else {
            "package.tar.gz"
        });
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        eprintln!("Checking for the latest LiteCord release...");
        let v = rt.block_on(download(&file, |v, done, _| {
            if done == 0 {
                eprintln!("Downloading LiteCord {v}...");
            }
            Ok(())
        }))?;
        install_package(&file, &v)
    }

    #[cfg(target_os = "linux")]
    pub fn run() -> i32 {
        if std::env::args_os().nth(1).as_deref() == Some(std::ffi::OsStr::new("--uninstall")) {
            return std::process::Command::new("/bin/sh")
                .args([
                    "-c",
                    include_str!("../../../../packaging/linux/install.sh"),
                    "LiteCord",
                    "--uninstall",
                ])
                .status()
                .ok()
                .and_then(|s| s.code())
                .unwrap_or(1);
        }
        match install() {
            Ok(()) => 0,
            Err(e) => {
                eprintln!("LiteCord could not be installed: {e}");
                1
            }
        }
    }

    #[cfg(target_os = "macos")]
    pub fn run() -> i32 {
        use std::process::Command;
        let mut prompt = Command::new("/usr/bin/osascript");
        prompt.args(["-e", r#"display dialog "Quit LiteCord before continuing. Download and install the latest LiteCord for this Mac?" with title "LiteCord Setup" buttons {"Cancel", "Install"} default button "Install" cancel button "Cancel""#]);
        if !prompt.status().is_ok_and(|s| s.success()) {
            return 1;
        }
        let _ = Command::new("/usr/bin/osascript").args(["-e", r#"display notification "Downloading and verifying the latest release..." with title "LiteCord Setup""#]).status();
        let (message, code) = match install() {
            Ok(()) => (
                "LiteCord is installed. Open it from Applications.".to_owned(),
                0,
            ),
            Err(e) => (format!("LiteCord could not be installed.\n\n{e}"), 1),
        };
        // Pass the message as data. It may include a network or filesystem error.
        let _ = Command::new("/usr/bin/osascript").args(["-e", "on run argv", "-e",
            r#"display dialog (item 1 of argv) with title "LiteCord Setup" buttons {"OK"} default button "OK""#,
            "-e", "end run", "--", &message]).status();
        code
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn refuses_downgrades() {
            let base = format!("{RELEASES}/tag/v");
            let current = env!("CARGO_PKG_VERSION");
            assert_eq!(version(&format!("{base}{current}")).unwrap(), current);
            assert!(version(&format!("{base}1.0.0")).is_err());
        }

        #[test]
        fn verifies_the_published_windows_package_and_rejects_replays() {
            let hash = "815c128f584750ca1d8b36b39f4a10cd0fe43ac640cf9caeeca82257dd4633df";
            let sig = "68938050442465434d1efd6ae9b6862def08bdf90f23193d80fdfa721a6cc207cd3606660721ba7986b65e3b76b18e93fa55d9ff6581283ff5b0790f0d9a5402";
            assert_eq!(check(hash, sig, "1.2.1").unwrap(), hash);
            assert!(check(hash, sig, "1.2.2").is_err());
            assert!(check(&"0".repeat(64), sig, "1.2.1").is_err());
        }

        #[test]
        fn unsigned_downloads_are_refused() {
            assert!(check(&"a".repeat(64), &"0".repeat(128), "1.2.1").is_err());
            assert!(check("", "", "1.2.1").is_err());
        }
    }
}
