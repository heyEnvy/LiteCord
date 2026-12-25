//! Permanent Windows entry point. The versioned package is also what old clients install.
#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg(not(windows))]
fn main() {}

#[cfg(windows)]
fn main() {
    std::process::exit(web::run());
}

#[cfg(windows)]
mod web {
    use sha2::{Digest, Sha256};
    use std::{fs, io::Write, path::Path, time::Duration};
    use windows::core::{w, HSTRING};
    use windows::Win32::{
        System::Com::{
            CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_INPROC_SERVER,
            COINIT_APARTMENTTHREADED,
        },
        UI::Shell::{CLSID_ProgressDialog, IProgressDialog, PROGDLG_NOTIME},
        UI::WindowsAndMessaging::{MessageBoxW, MB_ICONERROR},
    };

    include!("../../../update_signature.rs");
    const RELEASES: &str = "https://github.com/heyEnvy/LiteCord/releases";
    type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

    fn numbers(s: &str) -> Option<[u32; 3]> {
        let mut parts = s.split('.');
        let mut result = [0; 3];
        for part in &mut result {
            let text = parts.next()?;
            *part = text.parse().ok()?;
            if part.to_string() != text {
                return None;
            }
        }
        parts.next().is_none().then_some(result)
    }

    fn version(page: &str) -> Result<&str> {
        let v = page
            .strip_prefix(RELEASES)
            .and_then(|s| s.strip_prefix("/tag/v"))
            .ok_or("Unexpected release page")?;
        if numbers(v).ok_or("Invalid release version")?
            < numbers(env!("CARGO_PKG_VERSION")).unwrap()
        {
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

    async fn download(file: &Path, dialog: Option<&IProgressDialog>) -> Result<()> {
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
        let url = format!("{RELEASES}/download/v{v}/LiteCordSetup-{v}.exe");
        let sum = sidecar(&client, format!("{url}.sha256")).await?;
        let sig = sidecar(&client, format!("{url}.sig")).await?;
        let hash = check(&sum, &sig, v)?;
        if let Some(d) = dialog {
            unsafe {
                d.SetLine(
                    1,
                    &HSTRING::from(format!("Downloading LiteCord {v}")),
                    false,
                    None,
                )?;
            }
        }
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
            if let Some(d) = dialog {
                if total > 0 {
                    unsafe {
                        d.SetProgress64(done, total)?;
                    }
                }
            }
        }
        out.flush()?;
        if format!("{:x}", digest.finalize()) != hash {
            return Err("Download checksum mismatch.".into());
        }
        Ok(())
    }

    struct Work(std::path::PathBuf);
    impl Drop for Work {
        fn drop(&mut self) {
            let _ = fs::remove_file(self.0.join("setup.exe"));
            let _ = fs::remove_dir(&self.0);
        }
    }

    fn install(silent: bool) -> Result<i32> {
        let mut id = [0; 16];
        getrandom::getrandom(&mut id).map_err(|_| "Cannot prepare a temporary folder")?;
        let dir = std::env::temp_dir().join(format!("LiteCord-{:032x}", u128::from_le_bytes(id)));
        fs::create_dir(&dir)?;
        let work = Work(dir);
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
            let mut task = std::pin::pin!(download(&file, dialog.as_ref()));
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

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn accepts_only_stable_versions_from_our_repository() {
            let base = format!("{RELEASES}/tag/v");
            let current = env!("CARGO_PKG_VERSION");
            assert_eq!(version(&format!("{base}{current}")).unwrap(), current);
            assert_eq!(version(&format!("{base}10.2.0")).unwrap(), "10.2.0");
            for bad in [
                "1.0.0",
                "2.0.0-rc",
                "2.0.0/extra",
                "2.0.0?x",
                "2.0",
                "2.00.0",
            ] {
                assert!(version(&format!("{base}{bad}")).is_err());
            }
            assert!(version("https://example.com/releases/tag/v10.2.0").is_err());
        }

        #[test]
        fn unsigned_downloads_are_refused() {
            assert!(check(&"a".repeat(64), &"0".repeat(128), "1.2.1").is_err());
            assert!(check("", "", "1.2.1").is_err());
        }
    }
}
