//! Sound packs: your own sounds in place of Discord's call sounds.
//!
//! A pack is what TeamSpeak uses: a folder, a `.zip` of one, or a `.ts3_soundpack` file (a zip
//! under another name) with sound files in it. LiteCord comes with no pack and fetches none:
//! the files stay yours, and an imported pack is copied to LiteCord's settings folder.
//!
//! Two kinds are understood:
//! - TeamSpeak 3: a `settings.ini` saying which file plays for which event, such as
//!   `SOUND_CAPTURE_MUTED = play("mic_muted.wav")`;
//! - TeamSpeak 5 and 6: files named after the event, such as `mic_muted.wav`.
//!
//! A sound the pack has nothing for stays Discord's. Only the sounds LiteCord plays are kept,
//! under the name of the [`Cue`] they are for.

use crate::audio::Cue;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// The most a pack may unpack to, and its biggest sound.
const MAX_PACK: u64 = 20 << 20;
const MAX_FILE: u64 = 5 << 20;
/// What the player can decode (`audio::decode`).
const AUDIO: [&str; 5] = ["wav", "ogg", "mp3", "flac", "m4a"];

/// One file of a pack as read: its path inside the pack (with `/`) and its bytes.
pub struct File {
    pub path: String,
    pub bytes: Vec<u8>,
}

/// What each sound is called in TeamSpeak 3's `settings.ini` and in TeamSpeak 5 and 6's file
/// names, best match first. (The names come from TeamSpeak's own packs.)
struct Event {
    cue: Cue,
    ts3: &'static [&'static str],
    names: &'static [&'static str],
}

const EVENTS: [Event; 12] = [
    Event { cue: Cue::Mute, ts3: &["SOUND_CAPTURE_MUTED"], names: &["mic_muted"] },
    Event { cue: Cue::Unmute, ts3: &["SOUND_CAPTURE_UNMUTED"], names: &["mic_activated"] },
    Event { cue: Cue::Deafen, ts3: &["SOUND_PLAYBACK_MUTED"], names: &["sound_muted"] },
    Event { cue: Cue::Undeafen, ts3: &["SOUND_PLAYBACK_UNMUTED"], names: &["sound_resumed"] },
    Event { cue: Cue::Join, ts3: &["CONNECTION_CONNECTED", "YOU_SWITCHED_CHANNEL"], names: &["connected", "channel_switched"] },
    Event { cue: Cue::Leave, ts3: &["CONNECTION_DISCONNECTED"], names: &["disconnected"] },
    Event {
        cue: Cue::UserJoin,
        ts3: &[
            "CLIENT_SWITCHED_TO_CURRENT_CHANNEL_APPEARS",
            "CLIENT_SWITCHED_TO_CURRENT_CHANNEL_STAYS",
            "CLIENT_MOVED_TO_CURRENT_CHANNEL_APPEARS",
            "CLIENT_CONNECTION_CONNECTED_CURRENT_CHANNEL",
        ],
        names: &["neutral_switched_tocurrentchannel", "neutral_moved_tocurrentchannel", "neutral_connection_connected_currentchannel", "client_joined"],
    },
    Event {
        cue: Cue::UserLeave,
        ts3: &[
            "CLIENT_SWITCHED_FROM_CURRENT_CHANNEL_DISAPPEARS",
            "CLIENT_SWITCHED_FROM_CURRENT_CHANNEL_STAYS",
            "CLIENT_MOVED_FROM_CURRENT_CHANNEL_DISAPPEARS",
            "CLIENT_CONNECTION_DISCONNECTED_CURRENT_CHANNEL",
        ],
        names: &["neutral_switched_awayfromcurrentchannel", "neutral_moved_awayfromcurrentchannel", "neutral_connection_disconnected_currentchannel", "client_left"],
    },
    Event { cue: Cue::UserMoved, ts3: &["YOU_WERE_MOVED_TO_DIFFERENT_CHANNEL"], names: &["you_were_moved"] },
    Event { cue: Cue::StreamStarted, ts3: &[], names: &["stream_started"] },
    Event { cue: Cue::StreamEnded, ts3: &[], names: &["stream_stopped"] },
    Event { cue: Cue::Message, ts3: &["CHAT_RECEIVED_MESSAGE_CLIENT", "CHAT_RECEIVED_MESSAGE_CHANNEL"], names: &["chat_message_inbound", "chat_inbound"] },
];

/// A cue without a sound of its own in a pack plays another cue's: a viewer joining or leaving
/// a stream sounds like someone joining or leaving the call.
const FALLBACKS: [(Cue, Cue); 2] = [(Cue::StreamUserJoined, Cue::UserJoin), (Cue::StreamUserLeft, Cue::UserLeave)];

/// The name a cue's file has in an imported pack.
fn slug(cue: Cue) -> String {
    format!("{cue:?}").to_lowercase()
}

fn extension(path: &str) -> Option<String> {
    let ext = path.rsplit_once('.')?.1.to_lowercase();
    AUDIO.contains(&ext.as_str()).then_some(ext)
}

fn base_name(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

fn dir_of(path: &str) -> &str {
    path.rsplit_once('/').map_or("", |(dir, _)| dir)
}

/// Reads a pack: a folder, or a zip (`.zip`, `.ts3_soundpack`). Only the sounds and
/// `settings.ini` are kept, and a pack bigger than [`MAX_PACK`] is refused.
pub fn read(path: &Path) -> Result<Vec<File>, String> {
    let keep = |name: &str| extension(name).is_some() || base_name(name).eq_ignore_ascii_case("settings.ini");
    let mut files = Vec::new();
    let mut total = 0u64;
    let mut add = |name: String, size: u64, read: &mut dyn FnMut() -> Result<Vec<u8>, String>| -> Result<(), String> {
        if !keep(&name) || size > MAX_FILE {
            return Ok(());
        }
        total += size;
        if total > MAX_PACK {
            return Err(format!("This sound pack is bigger than {} MB.", MAX_PACK >> 20));
        }
        files.push(File { path: name.replace('\\', "/"), bytes: read()? });
        Ok(())
    };
    if path.is_dir() {
        fn walk(dir: &Path, prefix: &str, depth: u8, add: &mut dyn FnMut(String, u64, &mut dyn FnMut() -> Result<Vec<u8>, String>) -> Result<(), String>) -> Result<(), String> {
            let entries = std::fs::read_dir(dir).map_err(|e| format!("Couldn't read {}: {e}", dir.display()))?;
            for entry in entries.flatten() {
                let name = format!("{prefix}{}", entry.file_name().to_string_lossy());
                let Ok(meta) = entry.metadata() else { continue };
                if meta.is_dir() {
                    if depth < 4 {
                        walk(&entry.path(), &format!("{name}/"), depth + 1, add)?;
                    }
                } else {
                    let file = entry.path();
                    add(name, meta.len(), &mut || std::fs::read(&file).map_err(|e| format!("Couldn't read {}: {e}", file.display())))?;
                }
            }
            Ok(())
        }
        walk(path, "", 0, &mut add)?;
    } else {
        let file = std::fs::File::open(path).map_err(|e| format!("Couldn't open {}: {e}", path.display()))?;
        let mut zip = zip::ZipArchive::new(file).map_err(|_| "That isn't a sound pack: pick a folder, a .zip or a .ts3_soundpack file.".to_string())?;
        for i in 0..zip.len() {
            let Ok(mut entry) = zip.by_index(i) else { continue };
            if entry.is_dir() {
                continue;
            }
            let (name, size) = (entry.name().to_string(), entry.size());
            add(name, size, &mut || {
                let mut bytes = Vec::with_capacity(size as usize);
                std::io::Read::read_to_end(&mut std::io::Read::take(&mut entry, MAX_FILE + 1), &mut bytes).map_err(|e| format!("Couldn't unpack a sound: {e}"))?;
                Ok(bytes)
            })?;
        }
    }
    Ok(files)
}

/// A TeamSpeak 3 `settings.ini`: each `KEY = play("file")` as (KEY, file). Other lines (`say(…)`
/// speaks the event in a voice, which LiteCord doesn't) are skipped. `${clientType}`, which
/// names a different file for friends and blocked people, is the neutral one.
fn parse_ini(text: &str) -> Vec<(String, String)> {
    text.lines()
        .filter_map(|line| {
            let (key, value) = line.split_once('=')?;
            let value = value.trim().strip_prefix("play(")?;
            let file = value.split('"').nth(1)?;
            Some((key.trim().to_uppercase(), file.replace("${clientType}", "neutral")))
        })
        .collect()
}

/// The file of `files` called `wanted` in the folder `dir` of the pack (or anywhere in it).
fn find<'a>(files: &'a [File], dir: &str, wanted: &str) -> Option<&'a File> {
    let wanted = wanted.replace('\\', "/").trim_start_matches("./").to_lowercase();
    let full = if dir.is_empty() { wanted.clone() } else { format!("{}/{wanted}", dir.to_lowercase()) };
    files
        .iter()
        .find(|f| extension(&f.path).is_some() && f.path.to_lowercase() == full)
        .or_else(|| files.iter().find(|f| extension(&f.path).is_some() && base_name(&f.path).to_lowercase() == base_name(&wanted)))
}

/// Which file of the pack plays for each cue.
pub fn resolve(files: &[File]) -> Vec<(Cue, &File)> {
    let inis: Vec<(&str, Vec<(String, String)>)> = files
        .iter()
        .filter(|f| base_name(&f.path).eq_ignore_ascii_case("settings.ini"))
        .map(|f| (dir_of(&f.path), parse_ini(&String::from_utf8_lossy(&f.bytes))))
        .collect();
    let mut found: HashMap<Cue, &File> = HashMap::new();
    for event in &EVENTS {
        let by_ini = event.ts3.iter().find_map(|key| inis.iter().find_map(|(dir, ini)| ini.iter().filter(|(k, _)| k == key).find_map(|(_, file)| find(files, dir, file))));
        let by_name = || event.names.iter().find_map(|name| files.iter().find(|f| extension(&f.path).is_some() && base_name(&f.path).rsplit_once('.').is_some_and(|(stem, _)| stem.eq_ignore_ascii_case(name))));
        if let Some(file) = by_ini.or_else(by_name) {
            found.insert(event.cue, file);
        }
    }
    for (cue, like) in FALLBACKS {
        if let Some(file) = found.get(&like).copied() {
            found.entry(cue).or_insert(file);
        }
    }
    Cue::FILES.into_iter().filter_map(|cue| found.get(&cue).map(|f| (cue, *f))).collect()
}

/// A pack's name as a folder: letters, digits and a few separators.
fn clean_name(raw: &str) -> String {
    let name: String = raw.chars().map(|c| if c.is_alphanumeric() || " _-.()".contains(c) { c } else { '_' }).collect();
    name.trim().trim_matches('.').chars().take(48).collect()
}

fn packs_dir() -> Option<PathBuf> {
    crate::paths::config_dir().map(|d| d.join("soundpacks"))
}

/// The packs imported so far.
pub fn list() -> Vec<String> {
    let mut names: Vec<String> = packs_dir().and_then(|d| std::fs::read_dir(d).ok()).into_iter().flatten().flatten().filter(|e| e.path().is_dir()).map(|e| e.file_name().to_string_lossy().into_owned()).collect();
    names.sort_by_key(|n| n.to_lowercase());
    names
}

/// What an import found.
pub struct Imported {
    pub name: String,
    /// The cues the pack has a sound for (the rest stay Discord's).
    pub cues: Vec<Cue>,
}

/// Imports the pack at `path` under its own name (a pack of the same name is replaced).
pub fn import(path: &Path) -> Result<Imported, String> {
    let raw = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let name = clean_name(&raw);
    if name.is_empty() {
        return Err("That sound pack has no usable name.".into());
    }
    let files = read(path)?;
    let mut kept = Vec::new();
    for (cue, file) in resolve(&files) {
        let bytes: Arc<[u8]> = Arc::from(file.bytes.clone());
        if crate::audio::decodes(&bytes) {
            kept.push((cue, extension(&file.path).unwrap_or_default(), bytes));
        } else {
            log::warn!("sound pack {name}: {} doesn't play; that sound stays Discord's", file.path);
        }
    }
    if kept.is_empty() {
        return Err("LiteCord found none of the sounds it plays in that pack. It looks for TeamSpeak's names, such as mic_muted.wav, or a settings.ini that lists them.".into());
    }
    let dir = packs_dir().ok_or("LiteCord has no settings folder.")?.join(&name);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).map_err(|e| format!("Couldn't create {}: {e}", dir.display()))?;
    for (cue, ext, bytes) in &kept {
        std::fs::write(dir.join(format!("{}.{ext}", slug(*cue))), &bytes[..]).map_err(|e| format!("Couldn't save a sound: {e}"))?;
    }
    Ok(Imported { name, cues: kept.into_iter().map(|(cue, ..)| cue).collect() })
}

/// The sounds of an imported pack.
pub fn load(name: &str) -> HashMap<Cue, Arc<[u8]>> {
    let Some(dir) = packs_dir().map(|d| d.join(clean_name(name))) else { return HashMap::new() };
    let mut sounds = HashMap::new();
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let path = entry.path();
        let stem = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        let Some(cue) = Cue::FILES.into_iter().find(|c| slug(*c) == stem) else { continue };
        if let Ok(bytes) = std::fs::read(&path) {
            sounds.insert(cue, Arc::from(bytes));
        }
    }
    sounds
}

/// Deletes an imported pack.
pub fn remove(name: &str) {
    if let Some(dir) = packs_dir().map(|d| d.join(clean_name(name))) {
        let _ = std::fs::remove_dir_all(dir);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(path: &str, bytes: &[u8]) -> File {
        File { path: path.into(), bytes: bytes.to_vec() }
    }

    fn cues(files: &[File]) -> Vec<(Cue, String)> {
        resolve(files).into_iter().map(|(c, f)| (c, f.path.clone())).collect()
    }

    #[test]
    fn a_teamspeak_3_pack_maps_by_its_settings_ini() {
        let ini = "[sounds]\nSOUND_CAPTURE_MUTED = play(\"muted.wav\")\nSOUND_PLAYBACK_MUTED=say(\"Sound muted\")\n\
                   CLIENT_SWITCHED_TO_CURRENT_CHANNEL_APPEARS = play(\"${clientType}_in.wav\")\nCONNECTION_CONNECTED = play(\"a/hello.WAV\")\n";
        let files = [file("pack/settings.ini", ini.as_bytes()), file("pack/muted.wav", b"1"), file("pack/neutral_in.wav", b"2"), file("pack/friend_in.wav", b"3"), file("pack/a/hello.wav", b"4")];
        let got = cues(&files);
        assert!(got.contains(&(Cue::Mute, "pack/muted.wav".into())));
        assert!(got.contains(&(Cue::UserJoin, "pack/neutral_in.wav".into())), "the neutral file plays for ${{clientType}}");
        assert!(got.contains(&(Cue::Join, "pack/a/hello.wav".into())), "file names don't need their case");
        assert!(!got.iter().any(|(c, _)| *c == Cue::Deafen), "say() has no file to play");
    }

    #[test]
    fn a_teamspeak_5_pack_maps_by_file_name() {
        let files = [file("mic_activated.wav", b"1"), file("Sound_Muted.OGG", b"2"), file("notes.txt", b"3"), file("neutral_switched_awayfromcurrentchannel.mp3", b"4")];
        let got = cues(&files);
        assert!(got.contains(&(Cue::Unmute, "mic_activated.wav".into())));
        assert!(got.contains(&(Cue::Deafen, "Sound_Muted.OGG".into())));
        assert!(got.contains(&(Cue::UserLeave, "neutral_switched_awayfromcurrentchannel.mp3".into())));
        assert_eq!(got.iter().filter(|(c, _)| *c == Cue::Mute).count(), 0, "a sound the pack lacks stays Discord's");
    }

    #[test]
    fn viewers_of_a_stream_sound_like_people_in_the_call() {
        let files = [file("client_joined.wav", b"1"), file("client_left.wav", b"2")];
        let got = cues(&files);
        assert!(got.contains(&(Cue::StreamUserJoined, "client_joined.wav".into())));
        assert!(got.contains(&(Cue::StreamUserLeft, "client_left.wav".into())));
    }

    #[test]
    fn a_settings_ini_can_sit_below_the_pack_folder() {
        let files = [file("folder1/folder2/settings.ini", b"SOUND_CAPTURE_UNMUTED = play(\"on.wav\")"), file("folder1/folder2/on.wav", b"1"), file("other/on.wav", b"2")];
        assert_eq!(cues(&files), [(Cue::Unmute, "folder1/folder2/on.wav".to_string())]);
    }

    /// A real, playable WAV: 50 ms of a 440 Hz tone, 16-bit mono at 48 kHz.
    fn wav() -> Vec<u8> {
        let samples: Vec<i16> = (0..2400).map(|i| ((i as f32 * 440.0 * std::f32::consts::TAU / 48_000.0).sin() * 8_000.0) as i16).collect();
        let data_len = (samples.len() * 2) as u32;
        let mut out = b"RIFF".to_vec();
        out.extend((36 + data_len).to_le_bytes());
        out.extend(b"WAVEfmt ");
        out.extend(16u32.to_le_bytes());
        out.extend([1, 0, 1, 0]);
        out.extend(48_000u32.to_le_bytes());
        out.extend(96_000u32.to_le_bytes());
        out.extend([2, 0, 16, 0]);
        out.extend(b"data");
        out.extend(data_len.to_le_bytes());
        out.extend(samples.iter().flat_map(|s| s.to_le_bytes()));
        out
    }

    #[test]
    fn a_ts3_soundpack_file_is_read_mapped_and_plays() {
        use std::io::Write;
        let dir = std::env::temp_dir().join(format!("litecord-soundpack-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("My Pack.ts3_soundpack");
        {
            let mut zip = zip::ZipWriter::new(std::fs::File::create(&path).unwrap());
            let options = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
            for (name, bytes) in [
                ("package.ini", b"Name = My Pack".to_vec()),
                ("sounds/settings.ini", b"SOUND_CAPTURE_MUTED = play(\"muted.wav\")\nCLIENT_SWITCHED_TO_CURRENT_CHANNEL_APPEARS = play(\"${clientType}_in.wav\")\n".to_vec()),
                ("sounds/muted.wav", wav()),
                ("sounds/neutral_in.wav", wav()),
                ("sounds/readme.txt", b"not a sound".to_vec()),
            ] {
                zip.start_file(name, options).unwrap();
                zip.write_all(&bytes).unwrap();
            }
            zip.finish().unwrap();
        }
        let files = read(&path).unwrap();
        assert_eq!(files.len(), 3, "the settings.ini and the two sounds; nothing else is kept");
        let found = resolve(&files);
        let cues: Vec<Cue> = found.iter().map(|(c, _)| *c).collect();
        assert_eq!(cues, [Cue::Mute, Cue::UserJoin, Cue::StreamUserJoined]);
        for (_, file) in &found {
            assert!(crate::audio::decodes(&Arc::from(file.bytes.clone())), "{} plays", file.path);
        }
        assert!(read(&dir.join("missing.zip")).is_err());
        std::fs::write(dir.join("not-a-zip.zip"), b"hello").unwrap();
        assert!(read(&dir.join("not-a-zip.zip")).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn every_cue_has_its_own_file_name_and_pack_names_are_safe() {
        let mut slugs: Vec<String> = Cue::FILES.into_iter().map(slug).collect();
        slugs.sort();
        slugs.dedup();
        assert_eq!(slugs.len(), Cue::FILES.len());
        assert_eq!(clean_name("../../Evil:Pack\\x"), "_.._Evil_Pack_x".trim_matches('.'));
        assert!(!clean_name("a/b").contains('/'));
        assert_eq!(clean_name("..."), "");
    }
}
