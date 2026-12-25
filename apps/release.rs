//! Public releases determine the version. Never follow a package URL from release notes.
pub const RELEASES: &str = "https://github.com/heyEnvy/LiteCord/releases";
const PACKAGES: &str = "https://github.com/heyEnvy/LiteCord-packages/releases/download";

pub fn numbers(s: &str) -> Option<[u32; 3]> {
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

pub fn version(page: &str) -> Option<&str> {
    let v = page.strip_prefix(RELEASES)?.strip_prefix("/tag/v")?;
    numbers(v)?;
    Some(v)
}

pub fn files(v: &str) -> [String; 3] {
    [
        format!("LiteCordSetup-{v}.exe"),
        format!("LiteCord-{v}-linux-x86_64.tar.gz"),
        format!("LiteCord-{v}-macos-universal.dmg"),
    ]
}

pub fn url(v: &str, name: &str) -> String {
    format!("{PACKAGES}/v{v}/{name}")
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_our_stable_tags() {
        let base = format!("{RELEASES}/tag/v");
        assert_eq!(version(&format!("{base}10.2.0")), Some("10.2.0"));
        for bad in [
            "2.0.0-rc",
            "2.0.0/extra",
            "2.0.0?x",
            "2.0",
            "2.00.0",
            "+2.0.0",
        ] {
            assert_eq!(version(&format!("{base}{bad}")), None);
        }
        assert_eq!(version("https://example.com/releases/tag/v10.2.0"), None);
    }

    #[test]
    fn one_version_for_all_three_packages() {
        for (name, expected) in files("1.20.3").iter().zip([
            "LiteCordSetup-1.20.3.exe",
            "LiteCord-1.20.3-linux-x86_64.tar.gz",
            "LiteCord-1.20.3-macos-universal.dmg",
        ]) {
            assert_eq!(name, expected);
            assert_eq!(url("1.20.3", name), format!("https://github.com/heyEnvy/LiteCord-packages/releases/download/v1.20.3/{expected}"));
        }
    }
}
