//! litecord-pack.exe: a build step, not something to ship. It makes the
//! installer: a copy of the setup program with the release litecord.exe and
//! the uninstaller (from the setup program's folder, target\release)
//! appended as a ZIP archive, which the setup program unpacks (see
//! litecord_setup::archive). They are stored, not compressed: see archive.rs.
//! With them goes the LICENSE, and LiteCord's font for the installer's window, when the
//! checkout has it (apps\litecord\fonts\rrsans, from the repository root,
//! where build-installer.cmd runs this).
//! build-installer.cmd runs it:
//!   litecord-pack.exe <setup program> <installer to write>

#[cfg(not(windows))]
fn main() {
    eprintln!("LiteCord's installer is for Windows.");
}

#[cfg(windows)]
fn main() {
    use litecord_setup::{archive, EXE, FONT_FILES, UNINSTALLER};
    use std::path::{Path, PathBuf};
    let args: Vec<PathBuf> = std::env::args_os().skip(1).map(PathBuf::from).collect();
    let [setup, out] = &args[..] else {
        eprintln!("usage: litecord-pack <setup program> <installer to write>");
        std::process::exit(2);
    };
    let read = |p: &Path| std::fs::read(p).unwrap_or_else(|e| panic!("can't read {}: {e}", p.display()));
    let dir = setup.parent().unwrap_or(Path::new("."));
    let programs = [EXE, UNINSTALLER].map(|name| (name, read(&dir.join(name))));
    let mut files: Vec<(String, Vec<u8>)> = programs.iter().map(|(name, bytes)| (name.to_string(), bytes.clone())).collect();
    // The licence must reach everyone who gets the program (from the
    // repository root, where build-installer.cmd runs this).
    files.push(("LICENSE".to_string(), read(Path::new("LICENSE"))));
    let fonts_dir = Path::new("apps/litecord/fonts/rrsans");
    if FONT_FILES.iter().all(|f| fonts_dir.join(f).is_file()) {
        files.extend(FONT_FILES.iter().map(|f| (format!("fonts/{f}"), read(&fonts_dir.join(f)))));
    } else {
        println!("No fonts in {}: the installer's window uses Segoe UI.", fonts_dir.display());
    }
    let files: Vec<(&str, &[u8])> = files.iter().map(|(name, bytes)| (name.as_str(), bytes.as_slice())).collect();
    let mut installer = read(setup);
    let setup_len = installer.len();
    archive::append(&mut installer, &files).expect("packing");
    std::fs::write(out, &installer).unwrap_or_else(|e| panic!("can't write {}: {e}", out.display()));
    // 1.1.5 went out with one flipped bit in litecord.exe and refused to
    // install: read the installer back before it can be signed or shipped.
    let intact = read(out).starts_with(&read(setup)) && archive::verify(out, &files).is_ok();
    if !intact {
        let _ = std::fs::remove_file(out);
        eprintln!("{} came out damaged and was deleted: build it again, and test this PC's memory.", out.display());
        std::process::exit(1);
    }
    let mb = |n: usize| n as f64 / 1048576.0;
    let unpacked: usize = programs.iter().map(|(_, bytes)| bytes.len()).sum();
    println!("{}: setup {:.1} MB + programs {:.1} MB packed into {:.1} MB", out.display(), mb(setup_len), mb(unpacked), mb(installer.len() - setup_len));
}
