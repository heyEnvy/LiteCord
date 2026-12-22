//! Voice channels: joining (op 4), collecting the two halves of the voice
//! credentials (your own VOICE_STATE_UPDATE's session and VOICE_SERVER_UPDATE's
//! token / endpoint), running the call through the `voice` crate, the
//! "Voice Connected" panel above the user panel (with its connection stats),
//! and the Voice & Video preferences. The call view is in `ui/call.rs`.

use crate::app::LiteCord;
use crate::backend::Command;
use crate::style::{bold_font, icon_font, rgba, Theme};
use crate::ui::SizedOffScreen;
use discord::model::Id;
use eframe::egui::{self, pos2, vec2, Align2, Color32, FontId, Frame, Margin, Order, Rect, RichText, Sense, Stroke, Ui};
use serde_json::Value;
use std::collections::{HashSet, VecDeque};
use std::time::{Duration, Instant};

/// Ping samples kept for the stats graph: five minutes at the voice heartbeat's 5 s.
const PING_HISTORY: usize = 60;
/// What the stats graph spans.
const GRAPH_WINDOW: Duration = Duration::from_secs(300);
/// Discord's "connected" green (also the speaking ring).
pub const VOICE_GREEN: Color32 = Color32::from_rgb(0x23, 0xa5, 0x5a);
/// The Voice Connected box over the account row, as Discord's (.container_9U6LUN
/// with enlarged targets): 6 px on top, the status and channel lines, a gap,
/// the 32 px call buttons, then 12 px down to the separator.
pub const VOICE_PANEL_H: f32 = 6.0 + 44.0 + 7.0 + 32.0 + 12.0;
/// The line Rencord's CallTimer adds under the channel in the Voice Connected panel.
pub const CALL_TIMER_LINE: f32 = 16.0;
const VOICE_YELLOW: Color32 = Color32::from_rgb(0xf0, 0xb2, 0x32);
const VOICE_RED: Color32 = Color32::from_rgb(0xf2, 0x3f, 0x43);
/// Segoe Fluent Icons used by the voice UI.
pub const SIGNAL: &str = "\u{EC3B}";
pub const HANG_UP: &str = "\u{E778}";
pub const WAVEFORM: &str = "\u{F61F}";
/// Where the Noise Suppression popout keeps whether it's open.
const NOISE_POPOUT: &str = "noise_suppression_popout";
/// Discord's Noise Suppression popout text, without its Krisp.
const NOISE_TEXT: &str =
    "Enable noise suppression! Make some noise—like clapping your hands—while speaking. Your friends will hear nothing but your beautiful voice.";
pub const LOCK: &str = "\u{E72E}";

/// Joining: how long Discord gets to give you a working call.
const JOIN_TIMEOUT: Duration = Duration::from_secs(20);
/// Waits before each automatic rejoin after a call dropped (like Discord's client).
const REJOIN_BACKOFF: [Duration; 5] =
    [Duration::from_secs(1), Duration::from_secs(2), Duration::from_secs(4), Duration::from_secs(8), Duration::from_secs(15)];
/// How long a rejoin waits for Discord to confirm you left before joining anyway.
const LEAVE_WAIT: Duration = Duration::from_secs(3);
/// Discord ended the call itself and the gateway says what comes next: close
/// 4014 (moved or disconnected by a moderator, or the channel deleted) and 4022
/// (call terminated, also sent when a bot moves you).
fn dropped_by_discord(reason: &str) -> bool {
    reason.ends_with("disconnected this device from the call") || reason.ends_with("(4022)")
}

/// How long a call Discord dropped (close 4014) waits to hear where you went.
const MOVE_WAIT: Duration = Duration::from_secs(5);
/// A call that stayed up this long starts its next drop from the first attempt again.
const STABLE_AFTER: Duration = Duration::from_secs(30);

/// Call generations: each `VoiceConnect` gets a new one and its events carry it, so the
/// last call's late "disconnected" (after a channel switch or a voice server move) can't
/// end the new one.
fn next_gen() -> u64 {
    static GEN: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    GEN.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

/// An automatic rejoin in progress: leave (op 4 with no channel), wait for Discord to
/// confirm (it ignores a join for a channel it thinks you're in), then join again.
pub struct Rejoin {
    /// When to send the leave.
    pub due: Instant,
    /// When the leave went out.
    pub left_at: Option<Instant>,
    pub departed: bool,
    pub why: String,
}

/// What a VOICE_STATE_UPDATE about yourself says to the call.
#[derive(Debug, PartialEq)]
enum OwnState {
    /// About another server's call, or the channel you just switched away from.
    Ignore,
    /// Another of your devices; `joined`: it is in a voice channel.
    OtherDevice { joined: bool },
    /// You're in no channel.
    Gone,
    /// You're in this channel (not the call's: somebody moved you).
    In(Id),
}

/// `answered`: Discord has confirmed the join of `channel`.
fn own_voice_state(guild: Option<Id>, channel: Id, answered: bool, my_session: Option<&str>, d: &Value) -> OwnState {
    // Another of your devices (the official app on your phone…) has its own
    // voice state: only this session's is about this call.
    let at = Id::from_value(&d["channel_id"]);
    if matches!((d["session_id"].as_str(), my_session), (Some(s), Some(mine)) if s != mine) {
        return OwnState::OtherDevice { joined: at.is_some() };
    }
    if Id::from_value(&d["guild_id"]) != guild {
        return OwnState::Ignore;
    }
    match at {
        None => OwnState::Gone,
        Some(c) if c != channel && !answered => OwnState::Ignore,
        Some(c) => OwnState::In(c),
    }
}

/// Same-guild channel switches reuse the existing voice server when Discord
/// doesn't send a new VOICE_SERVER_UPDATE (same RTC region).
fn reusable_server(prev: Option<&VoiceSession>, guild: Option<Id>) -> Option<(String, String)> {
    let prev = prev?;
    if guild.is_some() && prev.guild == guild && prev.rejoin.is_none() {
        prev.server.clone()
    } else {
        None
    }
}

/// A DM / group DM call as Discord announced it (CALL_CREATE / CALL_UPDATE).
pub struct DmCall {
    /// Who is still being rung.
    pub ringing: Vec<Id>,
}

pub struct VoiceSession {
    pub guild: Option<Id>,
    pub channel: Id,
    /// Generation of the running call (see `next_gen`).
    pub gen: u64,
    /// When LiteCord last asked to join (op 4), for the join timeout.
    pub joined_at: Instant,
    /// Rejoins since the call last stayed up for `STABLE_AFTER`.
    pub attempt: usize,
    pub rejoin: Option<Rejoin>,
    /// A leave LiteCord sent itself (rejoin): its "left the channel" update isn't the end.
    pub leave_pending: bool,
    /// When the current connection came up (the call timer keeps `connected_at`).
    pub up_since: Option<Instant>,
    pub session_id: Option<String>,
    /// (token, endpoint) from VOICE_SERVER_UPDATE.
    pub server: Option<(String, String)>,
    /// The call is running on the voice server.
    pub started: bool,
    pub connected: bool,
    /// Discord closed the call's socket (moved or disconnected by a moderator): the
    /// gateway says which.
    pub dropped: bool,
    pub ping: Option<u32>,
    /// Who is talking right now (user ids).
    pub speaking: HashSet<u64>,
    /// Voice gateway heartbeat round trips (`VoiceEvent::Ping`), oldest first.
    pub pings: VecDeque<(Instant, u32)>,
    /// The connection stats popover is open.
    pub stats_open: bool,
    /// When the call connected (the call view's timer).
    pub connected_at: Option<Instant>,
    /// Where connecting stands (`VoiceEvent::Progress`), shown while not connected.
    pub phase: &'static str,
    /// The main gateway session this call was joined under. A READY for a *new* session
    /// takes the voice session with it (rejoin); the READY of the session LiteCord joined
    /// under (joining right after connecting) does not.
    pub gateway_session: Option<String>,
    /// The outgoing bitrate last handed to the call (`voice_bitrate`).
    pub bitrate_sent: Option<u32>,
}

/// The most a voice channel's bitrate counts for at each server boost level, in bit/s
/// (Discord: 96 kbit/s unboosted, 128 / 256 / 384 at levels 1-3; VIP servers 384).
fn bitrate_limit(premium_tier: u8, vip: bool) -> u32 {
    match premium_tier {
        _ if vip => 384_000,
        0 => 96_000,
        1 => 128_000,
        2 => 256_000,
        _ => 384_000,
    }
}

/// Signal colour for a ping, like Discord's: green, yellow from 150 ms, red from 300 ms.
pub fn ping_color(ms: Option<u32>) -> Color32 {
    match ms {
        Some(ms) if ms >= 300 => VOICE_RED,
        Some(ms) if ms >= 150 => VOICE_YELLOW,
        _ => VOICE_GREEN,
    }
}

/// Disconnect reasons that come back identically on every attempt, so an automatic rejoin
/// only costs time: the channel runs without DAVE end-to-end encryption (LiteCord joins
/// only encrypted calls), Discord refused the credentials, or the endpoint was unusable.
fn permanent_failure(reason: &str) -> bool {
    reason.contains("encryption was not negotiated")
        || reason.contains("encryption downgrade")
        || reason.contains("Unsupported DAVE protocol version")
        || reason.contains("(4004)")
        || reason.contains("(4001)")
        || reason.contains("(4002)")
        || reason.contains("(4012)")
        || reason.contains("(4016)")
        || reason.contains("(4017)")
        || reason.contains("(4020)")
        || reason.contains("Invalid Discord voice endpoint")
        || reason.contains("outside Discord media")
        || reason.contains("transport encryption is unavailable")
}

/// A permanent failure, said the way a person reads it.
fn explain_failure(reason: &str) -> String {
    if reason.contains("encryption was not negotiated") || reason.contains("encryption downgrade") {
        crate::i18n::tr("this channel isn't running end-to-end encryption (someone in it, often a bot, doesn't support it). LiteCord only joins encrypted calls.").into()
    } else {
        reason.to_string()
    }
}

/// "c-lhr09-6118dde8.discord.media:443" → "c-lhr09-6118dde8" (the name Discord shows).
fn endpoint_name(endpoint: &str) -> String {
    let host = endpoint.trim().trim_start_matches("wss://");
    let host = host.split([':', '/']).next().unwrap_or(host);
    host.strip_suffix(".discord.media").unwrap_or(host).to_string()
}

/// Game Overlay > Display Names: when a name shows beside its avatar.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum OverlayNames {
    #[default]
    Always,
    /// Only while they speak.
    Speaking,
    Never,
}

/// Voice & Video choices, saved in `<config>/voice.json` (per device, like Discord's).
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct VoicePrefs {
    /// Chosen microphone (`voice::AudioDevice::id`); `None` follows Windows' default.
    pub input_device: Option<String>,
    /// Its name, shown while it's unplugged.
    pub input_name: Option<String>,
    pub output_device: Option<String>,
    pub output_name: Option<String>,
    /// Microphone volume, 0–100 %.
    pub input_volume: f32,
    /// Speaker volume, 0–200 %.
    pub output_volume: f32,
    /// Input profile: Voice Isolation (noise suppression) or Studio (none).
    pub voice_isolation: bool,
    /// Input Profile → Custom's "Automatic Gain Control"; the other profiles decide it
    /// (on with Voice Isolation, off in Studio), as in Discord.
    pub automatic_gain_control: bool,
    /// Input Profile → Custom's "Echo Cancellation"; the other profiles decide it (on with
    /// Voice Isolation, off in Studio), as in Discord.
    pub echo_cancellation: bool,
    /// "Listen to Microphone": hear your own microphone while a call captures it.
    pub listen_to_mic: bool,
    /// Input sensitivity: the level (dBFS, -70 to 0) above which your microphone is sent.
    pub input_sensitivity: f32,
    /// "Automatically determine input sensitivity" as chosen; `None` (never chosen) is on
    /// only while `input_sensitivity` is still the default, so a level set by hand before
    /// this setting existed is kept. See [`VoicePrefs::auto_sensitivity`].
    pub automatic_sensitivity: Option<bool>,
    /// Chimes on mute, deafen, join and leave (Discord's "Sounds").
    pub sounds: bool,
    /// "User Volume" per person (0–200 %), like Discord's right-click slider.
    pub user_volumes: std::collections::HashMap<u64, f32>,
    /// "Stream Volume" per streamer (0–200 %), kept for their next stream like Discord's.
    pub stream_volumes: std::collections::HashMap<u64, f32>,
    /// Streamers whose stream plays silent for you (a stream's "Mute"), kept like the volume.
    pub stream_mutes: HashSet<u64>,
    /// Discord's "Stream Attenuation" (on by default): watched streams play lower while
    /// someone else in the call talks, by `stream_attenuation_strength` percent (50 by default).
    pub stream_attenuation: bool,
    pub stream_attenuation_strength: f32,
    /// The microphone's equalizer in dB: bass, mid, treble (0 leaves a band alone).
    pub equalizer: [f32; 3],
    /// People muted for you only (Discord's local "Mute").
    pub local_mutes: HashSet<u64>,
    /// People whose soundboard sounds don't play for you ("Mute Soundboard").
    pub local_soundboard_mutes: HashSet<u64>,
    /// People whose camera is hidden on your screen ("Disable Video").
    pub disabled_videos: HashSet<u64>,
    /// Call view "Show Non-Video Participants".
    pub show_non_video: bool,
    /// Voice channels whose call view doesn't show its chat's new messages (Discord's
    /// "Show New Message Previews", on unless turned off for that channel).
    pub message_previews_off: HashSet<u64>,
    /// "Don't ask again" ticked in the "Are you sure?" that hiding your own camera asks.
    pub skip_hide_own_video_alert: bool,
    /// Voice & Video "Stream Info Overlay" turned off: no Stream Info card on a hovered stream.
    pub hide_stream_info: bool,
    /// Soundboard Volume (0–100 %): how loud sounds play for you.
    pub soundboard_volume: f32,
    /// How often you played each sound (the picker's "Frequently Used").
    pub sound_uses: std::collections::HashMap<u64, u32>,
    /// Input mode: Push to Talk (send only while `ptt_key` is held) instead of
    /// voice activity. The key is a Windows virtual-key code (0: not set yet).
    pub push_to_talk: bool,
    pub ptt_key: u32,
    /// System > Custom Keybinds: Toggle Mute and Toggle Deafen (Windows), a
    /// virtual key with `overlay::MOD_*` modifier bits, as recorded by
    /// `overlay::combo_pressed`; key 0: not set.
    pub toggle_mute_key: u32,
    pub toggle_mute_mods: u32,
    pub toggle_deafen_key: u32,
    pub toggle_deafen_mods: u32,
    /// Input Profile → Custom: the processing switches are yours to set.
    pub custom_profile: bool,
    /// Chosen camera (`voice::CameraDevice::id`) and its name; `None`: the first one.
    pub camera_device: Option<String>,
    pub camera_device_name: Option<String>,
    /// Show your picture and ask before the camera is turned on.
    pub always_preview_video: bool,
    /// "Video Hardware Acceleration": streams and cameras encoded and decoded on the GPU.
    pub video_hardware_acceleration: bool,
    /// Go Live's Stream Mode, by Discord's preset numbers: 1 Gaming (smoother
    /// video), 2 Screenshare (clearer text), 3 Custom (golive.rs `PRESET_*`).
    pub stream_preset: u8,
    /// Custom's Screen Resolution (720, 1080, 1440, or 0 for Source) and Frame Rate.
    pub stream_resolution: u32,
    pub stream_fps: u32,
    /// Go Live's "Mute stream audio": share the picture without the computer's sound.
    pub mute_stream_audio: bool,
    /// Game Overlay (Windows, `overlay.rs`): your call shown over games.
    /// Off until it is turned on.
    pub game_overlay: bool,
    /// Only while a game is in front, not over the desktop or other apps.
    pub overlay_only_in_games: bool,
    /// "Display Users: Only while speaking".
    pub overlay_only_speaking: bool,
    pub overlay_names: OverlayNames,
    /// "Avatar Size: Large Avatars" (32 px instead of 24).
    pub overlay_large_avatars: bool,
    /// "Toggle overlay lock": a Windows virtual-key code and its modifiers
    /// (`overlay::MOD_*`). Shift + ` by default, like Discord's.
    pub overlay_lock_key: u32,
    pub overlay_lock_mods: u32,
    /// Where the overlay was put (screen pixels); `None`: the top left of the main screen.
    pub overlay_pos: Option<(i32, i32)>,
    /// Pop out the always-on-top voice mini-window automatically when joining a call.
    pub mini_window_auto_open: bool,
    /// Show only currently speaking members in the voice mini-window.
    pub mini_window_only_speaking: bool,
    /// Last saved screen position (points) of the voice mini-window.
    pub mini_window_pos: Option<(f32, f32)>,
    /// Voice mini-window background transparency (0.0 = solid, 80.0 = very transparent).
    pub mini_window_transparency: f32,
    /// Mirror only your own camera preview (off = true "what you see is what they see").
    pub camera_mirror_preview: bool,
    /// Flip your outgoing camera horizontally (affects both preview and stream).
    pub camera_flip: bool,
    /// Camera brightness adjustment (-100.0 ..= 100.0).
    pub camera_brightness: f32,
    /// Camera exposure adjustment (-100.0 ..= 100.0).
    pub camera_exposure: f32,
    /// Camera contrast adjustment (-100.0 ..= 100.0).
    pub camera_contrast: f32,
    /// Camera saturation adjustment (-100.0 ..= 100.0).
    pub camera_saturation: f32,
}

impl Default for VoicePrefs {
    fn default() -> Self {
        // Voice Isolation is Discord's default input profile too.
        Self {
            input_device: None,
            input_name: None,
            output_device: None,
            output_name: None,
            input_volume: 100.0,
            output_volume: 100.0,
            voice_isolation: true,
            automatic_gain_control: true,
            echo_cancellation: true,
            listen_to_mic: false,
            input_sensitivity: voice::SPEAKING_THRESHOLD_DB,
            automatic_sensitivity: None,
            sounds: true,
            user_volumes: Default::default(),
            stream_volumes: Default::default(),
            stream_mutes: Default::default(),
            stream_attenuation: true,
            stream_attenuation_strength: 50.0,
            equalizer: [0.0; 3],
            local_mutes: Default::default(),
            local_soundboard_mutes: Default::default(),
            disabled_videos: Default::default(),
            show_non_video: true,
            message_previews_off: Default::default(),
            skip_hide_own_video_alert: false,
            hide_stream_info: false,
            soundboard_volume: 100.0,
            sound_uses: Default::default(),
            push_to_talk: false,
            ptt_key: 0,
            toggle_mute_key: 0,
            toggle_mute_mods: 0,
            toggle_deafen_key: 0,
            toggle_deafen_mods: 0,
            custom_profile: false,
            camera_device: None,
            camera_device_name: None,
            always_preview_video: false,
            video_hardware_acceleration: true,
            stream_preset: crate::golive::PRESET_GAMING,
            stream_resolution: 720,
            stream_fps: 30,
            mute_stream_audio: false,
            game_overlay: false,
            overlay_only_in_games: true,
            overlay_only_speaking: false,
            overlay_names: OverlayNames::Always,
            overlay_large_avatars: false,
            // Shift + ` (VK_OEM_3 with MOD_SHIFT).
            overlay_lock_key: 0xc0,
            overlay_lock_mods: 4,
            overlay_pos: None,
            mini_window_auto_open: false,
            mini_window_only_speaking: false,
            mini_window_pos: None,
            mini_window_transparency: 20.0,
            camera_mirror_preview: false,
            camera_flip: false,
            camera_brightness: 0.0,
            camera_exposure: 0.0,
            camera_contrast: 0.0,
            camera_saturation: 0.0,
        }
    }
}

impl VoicePrefs {
    pub fn camera_adjustments(&self) -> voice::CameraAdjustments {
        voice::CameraAdjustments {
            flip_horizontal: self.camera_flip,
            brightness: (self.camera_brightness / 100.0).clamp(-1.0, 1.0),
            exposure: (self.camera_exposure / 100.0).clamp(-1.0, 1.0),
            contrast: (self.camera_contrast / 100.0).clamp(-1.0, 1.0),
            saturation: (self.camera_saturation / 100.0).clamp(-1.0, 1.0),
        }
    }
    /// "Reset Voice Settings": everything back to default but your choices about
    /// particular people and sounds.
    pub fn reset(&mut self) {
        let old = std::mem::take(self);
        self.user_volumes = old.user_volumes;
        self.stream_volumes = old.stream_volumes;
        self.stream_mutes = old.stream_mutes;
        self.local_mutes = old.local_mutes;
        self.local_soundboard_mutes = old.local_soundboard_mutes;
        self.disabled_videos = old.disabled_videos;
        self.sound_uses = old.sound_uses;
        // (Keybinds, chat previews and the hide-camera question aren't voice settings.)
        self.message_previews_off = old.message_previews_off;
        self.skip_hide_own_video_alert = old.skip_hide_own_video_alert;
        self.toggle_mute_key = old.toggle_mute_key;
        self.toggle_mute_mods = old.toggle_mute_mods;
        self.toggle_deafen_key = old.toggle_deafen_key;
        self.toggle_deafen_mods = old.toggle_deafen_mods;
    }

    /// A toggle keybind as (key, modifiers), `None` while not set.
    pub fn toggle_key(&self, which: crate::hotkey::Toggle) -> Option<(u32, u32)> {
        let (key, mods) = match which {
            crate::hotkey::Toggle::Mute => (self.toggle_mute_key, self.toggle_mute_mods),
            crate::hotkey::Toggle::Deafen => (self.toggle_deafen_key, self.toggle_deafen_mods),
        };
        (key != 0).then_some((key, mods))
    }

    #[cfg(windows)]
    pub fn set_toggle_key(&mut self, which: crate::hotkey::Toggle, combo: Option<(u32, u32)>) {
        let (key, mods) = combo.unwrap_or((0, 0));
        match which {
            crate::hotkey::Toggle::Mute => (self.toggle_mute_key, self.toggle_mute_mods) = (key, mods),
            crate::hotkey::Toggle::Deafen => (self.toggle_deafen_key, self.toggle_deafen_mods) = (key, mods),
        }
    }

    /// A toggle keybind on the Push to Talk key (with or without modifiers):
    /// pressing it would also hold Push to Talk, so the toggle stays off.
    pub fn toggle_is_push_to_talk(&self, which: crate::hotkey::Toggle) -> bool {
        self.push_to_talk && self.toggle_key(which).is_some_and(|(key, _)| key == self.ptt_key)
    }

    /// Automatic input sensitivity is chosen (on out of the box, as in Discord's
    /// app). It only works with noise suppression on, whose speech detection it uses.
    pub fn auto_sensitivity(&self) -> bool {
        self.automatic_sensitivity.unwrap_or(self.input_sensitivity == voice::SPEAKING_THRESHOLD_DB)
    }

    /// Automatic input sensitivity is what decides now (chosen, and noise suppression on).
    pub fn auto_sensitivity_on(&self) -> bool {
        self.voice_isolation && self.auto_sensitivity()
    }

    /// The level marked on the microphone meters: the input sensitivity, or nothing
    /// (-100) while automatic sensitivity decides.
    pub fn meter_mark(&self) -> f32 {
        if self.auto_sensitivity_on() {
            -100.0
        } else {
            self.input_sensitivity
        }
    }

    /// The input sensitivity set by hand (which turns the automatic one off, as in Discord).
    pub fn set_input_sensitivity(&mut self, db: f32) {
        self.input_sensitivity = db;
        self.automatic_sensitivity = Some(false);
    }

    fn audio(&self) -> voice::AudioSettings {
        voice::AudioSettings {
            input_device: self.input_device.clone(),
            output_device: self.output_device.clone(),
            input_volume: self.input_volume / 100.0,
            output_volume: self.output_volume / 100.0,
            voice_isolation: self.voice_isolation,
            echo_cancellation: if self.custom_profile { self.echo_cancellation } else { self.voice_isolation },
            automatic_gain_control: if self.custom_profile { self.automatic_gain_control } else { self.voice_isolation },
            listen_to_mic: self.listen_to_mic,
            input_sensitivity_db: self.input_sensitivity,
            automatic_sensitivity: self.auto_sensitivity(),
            stream_attenuation: if self.stream_attenuation { self.stream_attenuation_strength.clamp(0.0, 100.0) / 100.0 } else { 0.0 },
            equalizer_db: self.equalizer,
        }
    }
}

/// One row of a device picker.
pub struct DeviceChoice {
    /// `None`: System Default.
    pub id: Option<String>,
    pub name: Option<String>,
    pub label: String,
    pub selected: bool,
}

/// What Discord's voice menus call the system's default device.
pub fn system_default_name() -> &'static str {
    if cfg!(windows) {
        crate::i18n::tr("Windows Default")
    } else if cfg!(target_os = "macos") {
        crate::i18n::tr("macOS Default")
    } else {
        crate::i18n::tr("System Default")
    }
}

/// Voice state outside a call: the preferences, the device list, the mic
/// test and the call view's device menu.
pub struct VoiceUi {
    pub prefs: VoicePrefs,
    /// Microphones and speakers, listed in the background.
    pub devices: Option<voice::AudioDevices>,
    listed_at: Option<Instant>,
    listing: Option<std::sync::mpsc::Receiver<voice::AudioDevices>>,
    pub mic_test: Option<voice::MicTest>,
    /// The mic test meter as drawn (dBFS; falls back smoothly).
    pub meter: f32,
    /// The Noise Suppression popover's mic test deafened you in the call
    /// (as Discord's does); stopping it undeafens you.
    pub test_deafened: bool,
    /// The open voice menu (mic / headphone chevrons, call bar, someone's right-click).
    pub menu: Option<crate::ui::voice_menu::VoiceMenu>,
    /// Frame the call view's control bar was last drawn (its menus close with it).
    pub menu_drawn: u64,
    /// Discord's "Are you sure?" before hiding your own camera, while it's up:
    /// whether its "Don't ask again" is ticked.
    pub hide_own_video_alert: Option<bool>,
}

impl VoiceUi {
    fn path() -> Option<std::path::PathBuf> {
        crate::paths::config_dir().map(|d| d.join("voice.json"))
    }

    /// Saved preferences, applied to the voice engine at once.
    pub fn load() -> Self {
        let prefs = Self::path().and_then(|p| std::fs::read_to_string(p).ok()).and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default();
        let ui = Self { prefs, devices: None, listed_at: None, listing: None, mic_test: None, meter: -100.0, test_deafened: false, menu: None, menu_drawn: 0, hide_own_video_alert: None };
        ui.apply();
        ui
    }

    /// Hand the preferences to running and future calls (cheap; fine while dragging).
    pub fn apply(&self) {
        voice::set_audio_settings(&self.prefs.audio());
        voice::set_video_hardware_acceleration(self.prefs.video_hardware_acceleration);
        voice::set_camera_adjustments(self.prefs.camera_adjustments());
        crate::camera::MIRROR_PREVIEW.store(self.prefs.camera_mirror_preview, std::sync::atomic::Ordering::Relaxed);
        // (Push to Talk without a key yet would mute you for good: voice activity until one is set.)
        crate::hotkey::set_push_to_talk((self.prefs.push_to_talk && self.prefs.ptt_key != 0).then_some(self.prefs.ptt_key));
        use crate::hotkey::Toggle;
        let toggle = |which| self.prefs.toggle_key(which).filter(|_| !self.prefs.toggle_is_push_to_talk(which));
        crate::hotkey::set_toggle_keys(toggle(Toggle::Mute), toggle(Toggle::Deafen));
    }

    /// Whether the mic test is running. One that stopped by itself (its idle
    /// stop) is dropped; one that failed is kept, for its error.
    pub fn mic_testing(&mut self) -> bool {
        if self.mic_test.as_ref().is_some_and(|m| !m.is_running() && m.error().is_none()) {
            self.mic_test = None;
        }
        self.mic_test.as_ref().is_some_and(|m| m.is_running())
    }

    /// Start or stop the mic test.
    pub fn toggle_mic_test(&mut self) {
        self.mic_test = if self.mic_testing() { None } else { Some(voice::MicTest::start()) };
        self.meter = -100.0;
    }

    /// The mic test's meter as drawn this frame (dBFS, -100 while not
    /// testing): it rises at once and falls back gently (40 dB/s).
    pub fn test_meter(&mut self, dt: f32) -> f32 {
        let level = self.mic_test.as_ref().filter(|m| m.is_running()).map(|m| m.level_db());
        self.meter = match level {
            Some(l) if l >= self.meter => l,
            Some(l) => (self.meter - 40.0 * dt.min(0.1)).max(l),
            None => -100.0,
        };
        self.meter
    }

    /// Apply and save.
    pub fn changed(&self) {
        self.apply();
        self.save_voice_prefs();
    }

    /// Save preferences to `voice.json` without re-applying audio/hotkey settings.
    pub fn save_voice_prefs(&self) {
        let Some(path) = Self::path() else { return };
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        if let Ok(s) = serde_json::to_string_pretty(&self.prefs) {
            let _ = std::fs::write(path, s);
        }
    }

    /// Keep the device list fresh while something shows it: listed in the
    /// background, again every few seconds (devices come and go).
    pub fn want_devices(&mut self, ctx: &egui::Context) {
        if let Some(rx) = &self.listing {
            match rx.try_recv() {
                Ok(list) => {
                    self.devices = Some(list);
                    self.listing = None;
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => return,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => self.listing = None,
            }
        }
        if self.listed_at.is_some_and(|at| at.elapsed() < Duration::from_secs(5)) {
            return;
        }
        self.listed_at = Some(Instant::now());
        let (tx, rx) = std::sync::mpsc::channel();
        let ctx = ctx.clone();
        let spawned = std::thread::Builder::new().name("litecord-audio-devices".into()).spawn(move || {
            let _ = tx.send(voice::audio_devices());
            ctx.request_repaint();
        });
        if spawned.is_ok() {
            self.listing = Some(rx);
        }
    }

    /// The microphone / speaker the system uses by default, once the devices are listed.
    pub fn default_device_name(&self, input: bool) -> Option<&str> {
        self.devices.as_ref().and_then(|d| if input { d.default_input.as_deref() } else { d.default_output.as_deref() })
    }

    /// The voice popover's second line for a device row (Discord's): the
    /// device, or for the system's default "Windows Default (Speakers
    /// (Realtek))" on Windows and the plain "macOS Default" / "System
    /// Default" elsewhere, which Discord shows without the device.
    pub fn device_subtitle(&self, input: bool) -> String {
        let id = if input { &self.prefs.input_device } else { &self.prefs.output_device };
        if id.is_some() {
            return self.device_label(input);
        }
        match self.default_device_name(input).filter(|_| cfg!(windows)) {
            Some(name) => crate::i18n::trf("{defaultDeviceName} ({deviceName})", &[("defaultDeviceName", &system_default_name()), ("deviceName", &name)]),
            None => system_default_name().into(),
        }
    }

    /// The picker's current text: "System Default – Speakers (FxSound)" or the device.
    pub fn device_label(&self, input: bool) -> String {
        let (id, name) = if input { (&self.prefs.input_device, &self.prefs.input_name) } else { (&self.prefs.output_device, &self.prefs.output_name) };
        let list = self.devices.as_ref();
        match id {
            None => match list.and_then(|d| if input { d.default_input.clone() } else { d.default_output.clone() }) {
                Some(default) => crate::i18n::trf("System Default – {name}", &[("name", &default)]),
                None => crate::i18n::tr("System Default").into(),
            },
            Some(id) => {
                let devices = list.map(|d| if input { &d.inputs } else { &d.outputs });
                match devices.and_then(|l| l.iter().find(|d| d.id == *id)) {
                    Some(d) => d.name.clone(),
                    None if list.is_some() => crate::i18n::trf("{name} (disconnected)", &[("name", &name.as_deref().unwrap_or(crate::i18n::tr("Unknown device")))]),
                    None => name.clone().unwrap_or_else(|| crate::i18n::tr("Unknown device").into()),
                }
            }
        }
    }

    /// Rows for a microphone / speaker picker: System Default, then each device.
    pub fn device_choices(&self, input: bool) -> Vec<DeviceChoice> {
        let current = if input { &self.prefs.input_device } else { &self.prefs.output_device };
        let default_name = self.devices.as_ref().and_then(|d| if input { d.default_input.clone() } else { d.default_output.clone() });
        let mut out = vec![DeviceChoice {
            id: None,
            name: None,
            label: default_name.map_or_else(|| crate::i18n::tr("System Default").into(), |n| crate::i18n::trf("System Default – {name}", &[("name", &n)])),
            selected: current.is_none(),
        }];
        if let Some(d) = &self.devices {
            for dev in if input { &d.inputs } else { &d.outputs } {
                out.push(DeviceChoice { id: Some(dev.id.clone()), name: Some(dev.name.clone()), label: dev.name.clone(), selected: current.as_deref() == Some(dev.id.as_str()) });
            }
        }
        // A chosen device that's unplugged stays listed (and selected).
        if let Some(id) = current.as_ref().filter(|id| !out.iter().any(|c| c.id.as_ref() == Some(*id))) {
            out.push(DeviceChoice { id: Some(id.clone()), name: None, label: self.device_label(input), selected: true });
        }
        out
    }

    /// Pick a microphone / speaker (`None`: System Default); applied to a running call.
    pub fn choose_device(&mut self, input: bool, id: Option<String>, name: Option<String>) {
        let (slot, label) = if input { (&mut self.prefs.input_device, &mut self.prefs.input_name) } else { (&mut self.prefs.output_device, &mut self.prefs.output_name) };
        if *slot == id {
            return;
        }
        *slot = id;
        if name.is_some() || slot.is_none() {
            *label = name;
        }
        self.changed();
    }

    pub fn set_voice_isolation(&mut self, on: bool) {
        if self.prefs.voice_isolation != on {
            self.prefs.voice_isolation = on;
            self.changed();
        }
    }

    pub fn set_sounds(&mut self, on: bool) {
        if self.prefs.sounds != on {
            self.prefs.sounds = on;
            self.changed();
        }
    }

    /// Someone's "User Volume" (percent, 100 unless changed).
    pub fn user_volume(&self, user: Id) -> f32 {
        self.prefs.user_volumes.get(&user.0).copied().unwrap_or(100.0)
    }

    pub fn locally_muted(&self, user: Id) -> bool {
        self.prefs.local_mutes.contains(&user.0)
    }

    pub fn soundboard_muted(&self, user: Id) -> bool {
        self.prefs.local_soundboard_mutes.contains(&user.0)
    }

    pub fn video_disabled(&self, user: Id) -> bool {
        self.prefs.disabled_videos.contains(&user.0)
    }

    /// What the call plays them at (0.0–2.0): their volume, or 0 while muted for you.
    pub fn playback_gain(&self, user: Id) -> f32 {
        if self.locally_muted(user) {
            0.0
        } else {
            self.user_volume(user) / 100.0
        }
    }
}

impl LiteCord {
    /// The bitrate to send at in `channel`: its own setting, capped by its server's boost
    /// level, 64 kbit/s where it has none (DM calls).
    fn voice_bitrate(&self, guild: Option<Id>, channel: Id) -> u32 {
        let wanted = self.store.channels.get(&channel).and_then(|c| c.bitrate).unwrap_or(64_000);
        let limit = guild.and_then(|g| self.store.guilds.get(&g)).map_or(u32::MAX, |g| {
            let vip = g.guild.features.as_ref().is_some_and(|f| f.iter().any(|f| f == "VIP_REGIONS"));
            bitrate_limit(g.guild.premium_tier.unwrap_or(0), vip)
        });
        wanted.min(limit).max(8_000)
    }

    /// How loud Discord's sounds play before each sound's own level (`Cue::gain`): the
    /// output volume times Notifications → Notification Volume.
    pub fn cue_volume(&self) -> f32 {
        self.voice_ui.prefs.output_volume / 100.0 * self.prefs.notification_gain()
    }

    /// Discord's voice cue for `cue`, if sounds are on.
    pub fn voice_cue(&mut self, cue: crate::audio::Cue) {
        if self.voice_ui.prefs.sounds && self.prefs.sounds_allowed() && !self.prefs.notifications.muted_cues.iter().any(|c| c == cue.name()) {
            self.audio.cue(cue, self.cue_volume());
        }
    }

    /// CALL_CREATE / CALL_UPDATE / CALL_DELETE: a call in one of your DMs.
    pub fn call_dispatch(&mut self, name: &str, d: &Value) {
        let Some(channel) = Id::from_value(&d["channel_id"]) else { return };
        if name == "CALL_DELETE" {
            log::info!("call: the call in {channel} ended");
            self.calls.remove(&channel);
            self.dismissed_calls.remove(&channel);
            return;
        }
        // Who is already in it (CALL_CREATE carries their voice states).
        for state in d["voice_states"].as_array().into_iter().flatten() {
            self.store.voice_state_update(state);
        }
        let ringing: Vec<Id> = d["ringing"].as_array().into_iter().flatten().filter_map(Id::from_value).collect();
        let me = self.store.me_id();
        log::info!("call: {name} in {channel}, ringing {} ({})", ringing.len(), if me.is_some_and(|m| ringing.contains(&m)) { "including you" } else { "not you" });
        self.calls.insert(channel, DmCall { ringing });
    }

    /// The DM header's video call button: the call, with the camera on once
    /// you're connected (Windows only, where LiteCord has a camera).
    pub fn start_dm_video_call(&mut self, channel: Id) {
        let already_in = self.voice.as_ref().is_some_and(|v| v.channel == channel);
        self.start_dm_call(channel);
        if self.demo {
            return;
        }
        if already_in {
            if self.camera.on.is_none() && !self.camera.pending {
                self.toggle_camera();
            }
        } else {
            self.camera_when_connected = Some(channel);
        }
    }

    /// The DM header's call button: start the call (Discord rings the others once your
    /// side is up), or join / show the one that's running.
    pub fn start_dm_call(&mut self, channel: Id) {
        if self.voice.as_ref().is_some_and(|v| v.channel == channel) {
            self.open_call_view();
            return;
        }
        if self.demo {
            self.toast(crate::i18n::tr("Voice needs a real account (this is the demo)."), true);
            return;
        }
        let running = self.calls.contains_key(&channel) || self.store.voice.get(&channel).is_some_and(|l| !l.is_empty());
        self.dismissed_calls.remove(&channel);
        if running {
            self.join_voice(channel);
            return;
        }
        // As Discord's client does: ask whether the DM can be rung, then join and ring.
        log::info!("call: asking Discord whether {channel} can be rung");
        self.call_check = Some(channel);
        self.api("call-check", reqwest::Method::GET, format!("/channels/{channel}/call"), None);
    }

    /// Someone is calling: the DM whose call rings you (not one you're in or dismissed).
    pub fn incoming_call(&self) -> Option<Id> {
        let me = self.store.me_id()?;
        let in_voice = self.voice.as_ref().map(|v| v.channel);
        self.calls
            .iter()
            .filter(|(channel, call)| call.ringing.contains(&me) && in_voice != Some(**channel) && !self.dismissed_calls.contains(*channel))
            .map(|(channel, _)| *channel)
            .min()
    }

    /// Answer the call in `channel`.
    pub fn accept_call(&mut self, channel: Id) {
        self.dismissed_calls.remove(&channel);
        self.join_voice(channel);
        self.open_call_view();
    }

    /// Decline: Discord stops ringing this account (the call itself goes on).
    pub fn decline_call(&mut self, channel: Id) {
        log::info!("call: declining the call in {channel}");
        self.dismissed_calls.insert(channel);
        if crate::diagnostics::dev_var_os("LITECORD_DEV_CALL").is_some() {
            return;
        }
        self.api("call-stop-ringing", reqwest::Method::POST, format!("/channels/{channel}/call/stop-ringing"), Some(serde_json::json!({})));
    }

    /// A DM shows its call area: a call is running there, or you're in voice there.
    pub fn dm_call_visible(&self, channel: Id) -> bool {
        self.calls.contains_key(&channel) || self.voice.as_ref().is_some_and(|v| v.channel == channel) || self.store.voice.get(&channel).is_some_and(|l| !l.is_empty())
    }

    /// Rings the others once a call you started is connected, and keeps Discord's looping
    /// call sounds going: "ringing" while someone calls you, "calling" while you wait alone
    /// in a call that still rings somebody. Cheap; runs every frame.
    pub fn calls_tick(&mut self) {
        // Developer aid for screenshots: LITECORD_DEV_CALL=connected shows the Voice
        // Connected panel as if you were in a call in the open channel; incoming |
        // outgoing pretends the open DM has a call that rings you / the other person.
        // Nothing is sent, and joins stay blocked.
        if let (Ok("connected"), None, Some(channel)) = (crate::diagnostics::dev_var("LITECORD_DEV_CALL").as_deref(), self.voice.as_ref(), self.current_channel) {
            let now = Instant::now();
            self.voice = Some(VoiceSession {
                guild: self.current_guild,
                channel,
                gen: next_gen(),
                joined_at: now,
                attempt: 0,
                rejoin: None,
                leave_pending: false,
                up_since: Some(now),
                session_id: None,
                server: None,
                started: true,
                connected: true,
                dropped: false,
                ping: Some(30),
                speaking: HashSet::new(),
                pings: VecDeque::new(),
                stats_open: false,
                connected_at: Some(now),
                phase: "",
                gateway_session: None,
                bitrate_sent: None,
            });
        }
        if let (Ok(kind), Some(channel), Some(me)) = (crate::diagnostics::dev_var("LITECORD_DEV_CALL"), self.current_channel.filter(|_| self.current_guild.is_none()), self.store.me_id()) {
            if kind != "connected" && !self.calls.contains_key(&channel) && !self.dismissed_calls.contains(&channel) {
                let other = self.store.channels.get(&channel).and_then(|c| c.recipients.first().map(|u| u.id));
                let ringing = if kind == "incoming" { vec![me] } else { other.into_iter().collect() };
                self.calls.insert(channel, DmCall { ringing });
            }
        }
        if let Some(channel) = self.ring_when_connected {
            match self.voice.as_ref() {
                Some(v) if v.channel == channel && v.connected => {
                    self.ring_when_connected = None;
                    log::info!("call: ringing the others in {channel}");
                    self.api("call-ring", reqwest::Method::POST, format!("/channels/{channel}/call/ring"), Some(serde_json::json!({ "recipients": null })));
                }
                Some(v) if v.channel == channel => {}
                _ => self.ring_when_connected = None,
            }
        }
        if let Some(channel) = self.camera_when_connected {
            match self.voice.as_ref() {
                Some(v) if v.channel == channel && v.connected => {
                    self.camera_when_connected = None;
                    if self.camera.on.is_none() && !self.camera.pending {
                        self.toggle_camera();
                    }
                }
                Some(v) if v.channel == channel => {}
                _ => self.camera_when_connected = None,
            }
        }
        if let Some(answer) = self.api_take("call-check") {
            if let Some(channel) = self.call_check.take() {
                match answer {
                    Ok(v) => {
                        let ringable = v["ringable"].as_bool().unwrap_or(false);
                        log::info!("call: {channel} ringable: {ringable}");
                        self.join_voice(channel);
                        if ringable {
                            self.ring_when_connected = Some(channel);
                        }
                    }
                    Err(e) => {
                        log::warn!("call: Discord refused the call in {channel}: {e}");
                        self.toast(crate::i18n::trf("You can't call this person: {e}", &[("e", &e)]), true);
                    }
                }
            }
        }
        if let Some(Err(e)) = self.api_take("call-ring") {
            log::warn!("call: ringing failed: {e}");
            self.toast(crate::i18n::trf("Couldn't ring: {e}", &[("e", &e)]), true);
        }
        if let Some(Err(e)) = self.api_take("call-stop-ringing") {
            log::warn!("call: declining failed: {e}");
        }
        let calling = self.voice.as_ref().is_some_and(|v| {
            v.guild.is_none() && self.calls.get(&v.channel).is_some_and(|c| !c.ringing.is_empty()) && self.store.voice.get(&v.channel).map_or(0, Vec::len) < 2
        });
        let ring = if !self.voice_ui.prefs.sounds {
            None
        } else if self.incoming_call().is_some() {
            Some(crate::audio::Cue::Ringing)
        } else if calling {
            Some(crate::audio::Cue::Calling)
        } else {
            None
        };
        // (The screenshot aid stays silent: it must not ring into a real call.)
        let ring = ring.filter(|_| crate::diagnostics::dev_var_os("LITECORD_DEV_CALL").is_none());
        // Notifications → Sounds: Incoming Ring, and the switch for all sounds.
        let ring = ring.filter(|c| self.prefs.sounds_allowed() && (*c != crate::audio::Cue::Ringing || self.prefs.notifications.sound_ring) && !self.prefs.notifications.muted_cues.iter().any(|m| m == c.name()));
        self.audio.set_ring(ring, self.cue_volume());
    }

    /// Every five seconds while online: what Spotify is playing goes into your
    /// presence ("Listening to Spotify"), like Discord's own client does for a
    /// connected Spotify account. Off with "Share your detected activities".
    pub fn spotify_tick(&mut self) {
        if self.demo || self.conn != crate::app::ConnState::Online || self.spotify_at.is_some_and(|at| at.elapsed() < Duration::from_secs(5)) {
            return;
        }
        let Some(user) = self.store.me_id() else { return };
        self.spotify_at = Some(Instant::now());
        let share = self.sharing_activity();
        let fresh = std::mem::take(&mut self.spotify_fresh);
        self.backend.send(Command::SpotifyPoll { share, user, fresh });
    }

    /// Discord's "Share my activity" is on, as far as is known: not until the
    /// account's settings have arrived (READY doesn't carry them), so a game
    /// already running at start-up isn't shown while the answer is on its way.
    pub fn sharing_activity(&self) -> bool {
        matches!(self.api_results.get("us:settings"), Some(Ok(_))) && self.discord_setting("show_current_game", true)
    }

    /// Put the games' Rich Presence in your presence, unless "Share your detected
    /// activities with others" is off. Only sends when something changed.
    ///
    /// Any program on the PC can connect and change its activity as often as it
    /// likes, and each change can mean API requests (its name, its pictures) and a
    /// presence update. So, as Discord's own client does, at most 5 updates go out
    /// in 20 seconds (a change past that goes out when the limit allows, see
    /// `rpc_tick`), with the 4 games that connected last. The game detected
    /// running is brought up to date first (`sync_detected_game`).
    pub fn sync_rpc_presence(&mut self) {
        const RPC_SENDS: usize = 5;
        const RPC_WINDOW: Duration = Duration::from_secs(20);
        const MAX_GAMES: usize = 4;
        self.sync_detected_game();
        let share = self.sharing_activity();
        let mut now: Vec<(String, serde_json::Value)> = if share { self.rpc_activities.values().rev().take(MAX_GAMES).cloned().collect() } else { Vec::new() };
        now.reverse();
        if self.rpc_sent.as_ref() == Some(&now) {
            self.rpc_due = None;
            return;
        }
        // Nothing to clear on a fresh session.
        if self.rpc_sent.is_none() && now.is_empty() {
            self.rpc_sent = Some(now);
            return;
        }
        let at = Instant::now();
        while self.rpc_sends.front().is_some_and(|sent| at.duration_since(*sent) >= RPC_WINDOW) {
            self.rpc_sends.pop_front();
        }
        if self.rpc_sends.len() >= RPC_SENDS {
            let due = self.rpc_sends[0] + RPC_WINDOW;
            self.rpc_due = Some(due);
            self.ctx.request_repaint_after(due.saturating_duration_since(at));
            return;
        }
        self.rpc_sends.push_back(at);
        self.rpc_due = None;
        self.rpc_sent = Some(now.clone());
        self.backend.send(Command::RpcActivities(now));
    }

    /// A game's change held back by `sync_rpc_presence`'s limit goes out once it's due.
    pub fn rpc_tick(&mut self) {
        if self.rpc_due.is_some_and(|due| due <= Instant::now()) {
            self.sync_rpc_presence();
        }
        // Your settings didn't load (see `sharing_activity`): ask again. (The
        // answer sets the next try, or clears it.)
        if self.conn == crate::app::ConnState::Online && self.settings_retry.is_some_and(|(at, _)| at <= Instant::now()) && !self.api_busy("us:settings") {
            self.api("us:settings", reqwest::Method::GET, "/users/@me/settings", None);
        }
    }

    /// Set someone's "User Volume" (percent); applied to the call at once, saved on `save`.
    pub fn set_user_volume(&mut self, user: Id, percent: f32, save: bool) {
        let percent = percent.clamp(0.0, 200.0);
        if (percent - 100.0).abs() < 0.5 {
            self.voice_ui.prefs.user_volumes.remove(&user.0);
        } else {
            self.voice_ui.prefs.user_volumes.insert(user.0, percent);
        }
        self.backend.send(Command::VoiceUserVolume { user, volume: self.voice_ui.playback_gain(user) });
        if save {
            self.voice_ui.changed();
        }
    }

    /// Discord's local "Mute": you stop hearing them; nobody else is affected.
    pub fn toggle_local_mute(&mut self, user: Id) {
        if !self.voice_ui.prefs.local_mutes.remove(&user.0) {
            self.voice_ui.prefs.local_mutes.insert(user.0);
        }
        self.backend.send(Command::VoiceUserVolume { user, volume: self.voice_ui.playback_gain(user) });
        self.voice_ui.changed();
    }

    /// "Mute Soundboard": their sounds stop playing for you only.
    pub fn toggle_soundboard_mute(&mut self, user: Id) {
        if !self.voice_ui.prefs.local_soundboard_mutes.remove(&user.0) {
            self.voice_ui.prefs.local_soundboard_mutes.insert(user.0);
        }
        self.voice_ui.changed();
    }

    /// "Disable Video": their camera is hidden on your screen only.
    pub fn toggle_user_video(&mut self, user: Id) {
        if !self.voice_ui.prefs.disabled_videos.remove(&user.0) {
            self.voice_ui.prefs.disabled_videos.insert(user.0);
        }
        self.camera.set_hidden(&self.voice_ui.prefs.disabled_videos);
        self.voice_ui.changed();
    }

    /// Join (or switch to) a voice channel. Clicking the channel you're
    /// already in opens the call view.
    pub fn join_voice(&mut self, channel: Id) {
        // The screenshot aid never touches the account's real voice connection.
        if crate::diagnostics::dev_var_os("LITECORD_DEV_CALL").is_some() {
            log::info!("voice: LITECORD_DEV_CALL is set; not joining {channel}");
            return;
        }
        if self.demo {
            self.toast(crate::i18n::tr("Voice needs a real account (this is the demo)."), true);
            return;
        }
        // (Picking a voice channel is using Discord, for being away.)
        crate::presence::active();
        let guild = self.store.channels.get(&channel).and_then(|c| c.guild_id);
        // A server you're previewing can't be talked in (Discord's client
        // allows a lurker no Connect).
        if guild.is_some_and(|g| self.store.lurking.contains(&g)) {
            self.toast(crate::i18n::tr("You are in preview mode. Join this server to talk."), true);
            return;
        }
        if self.voice.as_ref().is_some_and(|v| v.channel == channel) {
            self.open_call_view();
            return;
        }
        // Discord ignores a join it refuses: say so, and keep the call you're in.
        // (Who's in voice is live in the open server and the one you're in a call in.)
        let seats_known = guild.is_some() && (guild == self.current_guild || self.voice.as_ref().is_some_and(|v| v.guild == guild));
        if let Some(why) = self.store.channels.get(&channel).and_then(|c| self.store.voice_join_refused(c, seats_known)) {
            self.toast(crate::i18n::tr(why), true);
            return;
        }
        let reused_server = reusable_server(self.voice.as_ref(), guild);
        if self.voice.is_some() {
            // Streams belong to the channel you're leaving.
            self.end_streams();
            self.backend.send(Command::VoiceDisconnect);
        }
        self.voice = Some(VoiceSession {
            guild,
            channel,
            gen: next_gen(),
            joined_at: Instant::now(),
            attempt: 0,
            rejoin: None,
            leave_pending: false,
            up_since: None,
            session_id: None,
            server: reused_server,
            started: false,
            connected: false,
            dropped: false,
            ping: None,
            speaking: HashSet::new(),
            pings: VecDeque::with_capacity(PING_HISTORY),
            stats_open: false,
            connected_at: None,
            phase: "",
            gateway_session: self.store.session_id.clone(),
            bitrate_sent: None,
        });
        // The call's server sends its voice changes one by one from here on,
        // whichever server is open.
        if let Some(guild) = guild {
            self.backend.send(Command::SubscribeGuild(guild));
        }
        // Saved per-person volumes and local mutes ride along with every call.
        let people: HashSet<u64> = self.voice_ui.prefs.user_volumes.keys().chain(self.voice_ui.prefs.local_mutes.iter()).copied().collect();
        for user in people {
            self.backend.send(Command::VoiceUserVolume { user: Id(user), volume: self.voice_ui.playback_gain(Id(user)) });
        }
        log::info!("voice: joining channel {channel} (mute {} deaf {})", self.self_mute, self.self_deaf);
        if self.voice_ui.prefs.mini_window_auto_open {
            self.voice_mini_open = true;
        }
        self.backend.send(Command::VoiceState { guild, channel: Some(channel), mute: self.call_muted(), deaf: self.self_deaf });
    }

    /// Show the call you're in: the voice channel's page (a DM call shows the DM).
    pub fn open_call_view(&mut self) {
        let Some((guild, channel)) = self.voice.as_ref().map(|v| (v.guild, v.channel)) else { return };
        self.current_guild = guild;
        self.select_channel(Some(channel));
    }

    /// Discord's Noise Suppression popout over Voice Connected's waveform
    /// button (web's NOISE_CANCELLATION_POPOUT): 244 px wide, 16 px in, 8 px
    /// apart: the switch (LiteCord's Voice Isolation), what it does, the mic
    /// test, and what powers it. Discord's text, without its Krisp: LiteCord
    /// suppresses noise with DeepFilterNet3. Closes on a click outside or Esc.
    fn noise_suppression_popout(&mut self, ctx: &egui::Context, button: Rect) {
        let t = self.theme.clone();
        let strong = bold_font(14.0);
        let mut on = self.voice_ui.prefs.voice_isolation;
        // Like Discord's, a test in the call deafens you. Undeafening ends
        // the test; a test that ends by itself undeafens you.
        let mut testing = self.voice_ui.mic_testing();
        if self.voice_ui.test_deafened && !(testing && self.self_deaf) {
            if testing {
                self.voice_ui.mic_test = None;
                testing = false;
            }
            self.end_test_deafen();
        }
        let mut toggle_test = false;
        let area = egui::Area::new(egui::Id::new(NOISE_POPOUT))
            .order(Order::Foreground)
            .pivot(Align2::CENTER_BOTTOM)
            .fixed_pos(button.center_top() - vec2(0.0, 8.0))
            .constrain(true)
            .show(ctx, |ui| {
                let shadow = egui::epaint::Shadow { offset: vec2(0.0, 4.0), blur: 12.0, spread: 0.0, color: Color32::from_black_alpha(80) };
                Frame::none().fill(t.bg_floating).rounding(4.0).stroke(Stroke::new(1.0_f32, t.border_subtle)).shadow(shadow).inner_margin(Margin::same(16.0)).show(ui, |ui| {
                    ui.set_width(244.0 - 32.0);
                    ui.spacing_mut().item_spacing.y = 8.0;
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(crate::i18n::tr("Noise Suppression")).font(crate::style::medium(16.0)).color(t.header_primary));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| crate::ui::toggle_switch(ui, &mut on, &t));
                    });
                    ui.label(RichText::new(crate::i18n::tr(NOISE_TEXT)).size(14.0).color(t.text_normal));
                    ui.label(RichText::new(crate::i18n::tr("Mic Test")).font(strong.clone()).color(t.header_primary));
                    ui.horizontal(|ui| {
                        let mut r = crate::ui::button::Button::secondary(if testing { "Stop" } else { "Test" }).size(crate::ui::button::Size::Sm).show(ui, &t);
                        if !testing && self.voice.is_some() {
                            r = r.on_hover_text(crate::i18n::tr("You'll be muted and deafened in your voice session during Mic Testing."));
                        }
                        toggle_test = r.clicked();
                        let meter = self.voice_ui.test_meter(ui.input(|i| i.stable_dt));
                        crate::ui::mic_meter(ui, meter, self.voice_ui.prefs.meter_mark(), ui.available_width());
                    });
                    if let Some(e) = self.voice_ui.mic_test.as_ref().and_then(|m| m.error()) {
                        ui.label(RichText::new(crate::i18n::tr(e)).size(12.0).color(t.danger));
                    }
                    ui.label(RichText::new(crate::i18n::tr("Powered by")).font(strong.clone()).color(t.header_primary));
                    ui.label(RichText::new("DeepFilterNet3").size(14.0).color(t.text_normal));
                });
            });
        if testing {
            ctx.request_repaint_after(Duration::from_millis(33));
        }
        if on != self.voice_ui.prefs.voice_isolation {
            self.voice_ui.set_voice_isolation(on);
        }
        if toggle_test {
            if testing {
                self.stop_popout_mic_test();
            } else {
                if self.voice.is_some() && !self.self_deaf {
                    self.toggle_self_deaf();
                    self.voice_ui.test_deafened = true;
                }
                self.voice_ui.toggle_mic_test();
            }
        }
        // (A click on the button itself toggles it there.)
        let on_button = ctx.input(|i| i.pointer.interact_pos()).is_some_and(|p| button.contains(p));
        if (area.response.clicked_elsewhere() && !on_button) || ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.close_noise_popout();
        }
    }

    /// Whether the Noise Suppression popout is open.
    fn noise_popout_open(&self) -> bool {
        self.ctx.data(|d| d.get_temp::<bool>(egui::Id::new(NOISE_POPOUT)).unwrap_or(false))
    }

    /// Close the Noise Suppression popout; its mic test stops with it.
    fn close_noise_popout(&mut self) {
        self.ctx.data_mut(|d| d.remove::<bool>(egui::Id::new(NOISE_POPOUT)));
        self.stop_popout_mic_test();
    }

    /// Stop the popout's mic test, undeafening you if it deafened you.
    fn stop_popout_mic_test(&mut self) {
        self.voice_ui.mic_test = None;
        self.end_test_deafen();
    }

    /// Undeafen you if the popout's mic test deafened you (and you still are).
    fn end_test_deafen(&mut self) {
        if std::mem::take(&mut self.voice_ui.test_deafened) && self.voice.is_some() && self.self_deaf {
            self.toggle_self_deaf();
        }
    }

    fn clear_call_state(&mut self) {
        self.end_streams();
        self.stop_camera();
        self.camera.focused = None;
        if std::mem::take(&mut self.camera.full) != crate::golive::Full::Off {
            self.size_window(crate::golive::Full::Off);
        }
        if self.voice_mini_open {
            self.voice_mini_open = false;
            reset_mini_window_hwnd();
        }
    }

    pub fn leave_voice(&mut self) {
        // The Noise Suppression popout and its mic test go with the call
        // (you stay deafened if the test deafened you, as in Discord).
        if self.noise_popout_open() || self.voice_ui.test_deafened {
            self.ctx.data_mut(|d| d.remove::<bool>(egui::Id::new(NOISE_POPOUT)));
            self.voice_ui.mic_test = None;
            self.voice_ui.test_deafened = false;
        }
        self.ring_when_connected = None;
        self.camera_when_connected = None;
        self.clear_call_state();
        let Some(v) = self.voice.take() else { return };
        if crate::diagnostics::dev_var_os("LITECORD_DEV_CALL").is_some() {
            return;
        }
        // (Leaving one is too.)
        crate::presence::active();
        log::info!("voice: leaving channel {}", v.channel);
        self.voice_cue(crate::audio::Cue::Leave);
        self.backend.send(Command::VoiceDisconnect);
        self.backend.send(Command::VoiceState { guild: v.guild, channel: None, mute: self.call_muted(), deaf: self.self_deaf });
    }

    /// Mute / deafen changed in the user panel.
    pub fn voice_mute_changed(&mut self) {
        // Kept for the next start, also outside a call.
        if (self.prefs.self_mute, self.prefs.self_deaf) != (self.self_mute, self.self_deaf) {
            self.prefs.self_mute = self.self_mute;
            self.prefs.self_deaf = self.self_deaf;
            self.save_prefs();
        }
        if self.voice.is_some() {
            // Deafening mutes too, as in Discord's own voice states.
            log::info!("voice: self mute {} deaf {}", self.call_muted(), self.self_deaf);
            self.backend.send(Command::VoiceSelfState { mute: self.call_muted(), deaf: self.self_deaf });
        }
    }

    /// A moderator's Server Mute / Server Deafen on you in the call you're in:
    /// (muted, deafened). Discord shows them on your own buttons too.
    pub fn server_muted_me(&self) -> (bool, bool) {
        let f = self.voice.as_ref().zip(self.store.me_id()).map(|(v, me)| self.store.voice_flags_in(v.channel, me)).unwrap_or_default();
        (f.server_mute || f.server_deaf, f.server_deaf)
    }

    /// Whether the call you're in has you muted: by yourself, by being deafened, or
    /// while a voice message is recorded (which leaves your own choice as it is).
    pub fn call_muted(&self) -> bool {
        crate::ui::voice_messages::muted_in_call(self.self_mute || self.self_deaf, self.voice.is_some(), self.voice_messages.mutes_call())
    }

    /// The mic button (user panel, call view): unmuting while deafened
    /// undeafens too, like Discord.
    pub fn toggle_self_mute(&mut self) {
        // (A click there meant to unmute would change what comes back afterwards.)
        if self.voice.is_some() && self.voice_messages.mutes_call() {
            self.toast(crate::i18n::tr("You're muted in the call while you record a voice message."), false);
            return;
        }
        if self.self_deaf {
            self.self_deaf = false;
            self.self_mute = false;
            self.voice_cue(crate::audio::Cue::Undeafen);
        } else {
            self.self_mute = !self.self_mute;
            self.voice_cue(if self.self_mute { crate::audio::Cue::Mute } else { crate::audio::Cue::Unmute });
        }
        self.voice_mute_changed();
    }

    pub fn toggle_self_deaf(&mut self) {
        self.self_deaf = !self.self_deaf;
        self.voice_cue(if self.self_deaf { crate::audio::Cue::Deafen } else { crate::audio::Cue::Undeafen });
        self.voice_mute_changed();
    }

    /// VOICE_STATE_UPDATE / VOICE_SERVER_UPDATE: your side of the call.
    pub fn voice_dispatch(&mut self, name: &str, d: &Value) {
        let me = self.store.me_id();
        let my_session = self.store.session_id.clone();
        let mut moved = false;
        let Some(v) = self.voice.as_mut() else { return };
        match name {
            "VOICE_STATE_UPDATE" if Id::from_value(&d["user_id"]) == me => {
                match own_voice_state(v.guild, v.channel, v.session_id.is_some(), my_session.as_deref(), d) {
                    OwnState::Ignore => return,
                    OwnState::OtherDevice { joined } => {
                        if joined && (v.connected || v.dropped) {
                            // Joined voice elsewhere: Discord moves the call there (like the official app).
                            log::info!("voice: joined on another device; leaving here");
                            self.backend.send(Command::VoiceDisconnect);
                            self.voice = None;
                            self.clear_call_state();
                            self.toast(crate::i18n::tr("You joined voice on another device."), false);
                        }
                        return;
                    }
                    // LiteCord's own leave during a rejoin: not the end of the call.
                    OwnState::Gone if v.leave_pending => {
                        v.leave_pending = false;
                        if let Some(r) = v.rejoin.as_mut() {
                            r.departed = true;
                        }
                        return;
                    }
                    // Disconnected by a moderator, or left elsewhere.
                    OwnState::Gone => {
                        self.backend.send(Command::VoiceDisconnect);
                        self.voice = None;
                        self.clear_call_state();
                        self.voice_cue(crate::audio::Cue::Leave);
                        return;
                    }
                    OwnState::In(c) => {
                        // Moved to another channel by someone: Discord's "moved" sound.
                        if v.channel != c {
                            moved = v.connected_at.is_some();
                            v.channel = c;
                            v.speaking.clear();
                            // A connection still being set up was for the old channel.
                            v.started &= v.connected;
                        }
                        if let Some(s) = d["session_id"].as_str() {
                            if v.session_id.is_none() {
                                log::info!("voice: own voice state after {} ms", v.joined_at.elapsed().as_millis());
                            }
                            v.session_id = Some(s.to_string());
                        }
                    }
                }
            }
            "VOICE_SERVER_UPDATE" => {
                let ours = Id::from_value(&d["guild_id"]).map_or(v.guild.is_none(), |g| Some(g) == v.guild);
                if !ours {
                    return;
                }
                // A null endpoint means "wait for the next one".
                if let (Some(token), Some(endpoint)) = (d["token"].as_str(), d["endpoint"].as_str()) {
                    log::info!("voice: voice server {} after {} ms", endpoint_name(endpoint), v.joined_at.elapsed().as_millis());
                    v.server = Some((token.to_string(), endpoint.to_string()));
                    v.started = false;
                } else {
                    log::info!("voice: voice server update without an endpoint (waiting for the next one)");
                }
            }
            _ => return,
        }
        if moved {
            if let Some(channel) = self.voice.as_ref().map(|v| v.channel) {
                log::info!("voice: moved to channel {channel}");
                self.backend.send(Command::VoiceMoved(channel));
            }
            self.end_streams();
            self.voice_cue(crate::audio::Cue::UserMoved);
        }
        self.maybe_start_call();
    }

    fn maybe_start_call(&mut self) {
        let Some(user) = self.store.me_id() else { return };
        let Some(v) = self.voice.as_mut() else { return };
        if v.started {
            return;
        }
        if v.rejoin.is_some() {
            return;
        }
        let (Some(session_id), Some((token, endpoint))) = (v.session_id.clone(), v.server.clone()) else { return };
        v.started = true;
        v.connected = false;
        v.dropped = false;
        // The join timeout counts from this connection attempt (a voice server move
        // mid-call starts a new one).
        v.joined_at = Instant::now();
        // A new generation: the call it replaces (voice server move) ends quietly.
        v.gen = next_gen();
        let server = v.guild.unwrap_or(v.channel);
        log::info!("voice: connecting to {} (call {}, {} ms after the join)", endpoint_name(&endpoint), v.gen, v.joined_at.elapsed().as_millis());
        self.backend.send(Command::VoiceConnect { gen: v.gen, user, session_id, token, endpoint, server, channel: v.channel });
    }

    /// The call dropped (or never came up): rejoin automatically, waiting a little longer
    /// each time; after `REJOIN_BACKOFF.len()` tries in a row, give up and say why.
    fn schedule_rejoin(&mut self, why: String) {
        let Some(v) = self.voice.as_mut() else { return };
        if v.attempt >= REJOIN_BACKOFF.len() {
            log::warn!("voice: giving up after {} rejoins: {why}", v.attempt);
            self.toast(crate::i18n::trf("Couldn't reconnect to voice: {why}", &[("why", &why)]), true);
            self.leave_voice();
            return;
        }
        let wait = REJOIN_BACKOFF[v.attempt];
        v.attempt += 1;
        let streaming = self.go_live.is_some() || !self.watching.is_empty();
        let Some(v) = self.voice.as_mut() else { return };
        log::info!("voice: rejoin {} in {:?}: {why}", v.attempt, wait);
        // Stop the old call; its late events belong to an old generation.
        v.gen = next_gen();
        v.started = false;
        v.connected = false;
        v.dropped = false;
        v.session_id = None;
        v.server = None;
        v.speaking.clear();
        v.rejoin = Some(Rejoin { due: Instant::now() + wait, left_at: None, departed: false, why });
        self.backend.send(Command::VoiceDisconnect);
        // Streams ride on the call: they end with it (rejoin, then share again).
        if streaming {
            self.end_streams();
            self.toast(crate::i18n::tr("Voice reconnecting: the stream stopped."), false);
        }
    }

    /// A new gateway session (READY after the old one expired) took the voice
    /// session with it: rejoin the channel you were in.
    pub fn voice_after_ready(&mut self) {
        // Already in voice from another device (or an earlier session)?
        if let Some(me) = self.store.me_id() {
            if let Some((ch, _)) = self.store.voice.iter().find(|(_, users)| users.contains(&me)) {
                log::info!("voice: this account is in voice elsewhere (channel {ch})");
            }
        }
        let same_session = self.voice.as_ref().is_some_and(|v| v.gateway_session.is_some() && v.gateway_session == self.store.session_id);
        if same_session {
            // The READY of the session the join was sent on: the voice state stands.
            return;
        }
        if self.voice.as_ref().is_some_and(|v| v.rejoin.is_none()) {
            if let Some(v) = self.voice.as_mut() {
                // Not a failure of the call itself: don't spend the backoff on it.
                v.attempt = v.attempt.saturating_sub(1);
                v.gateway_session = self.store.session_id.clone();
            }
            self.schedule_rejoin(crate::i18n::tr("the connection to Discord was renewed").into());
        }
    }

    /// Drives rejoins and the join timeout; cheap, runs every frame.
    pub fn voice_tick(&mut self) {
        let now = Instant::now();
        // Send at the channel's bitrate, as Discord clients do; it can change mid-call.
        if let Some(v) = self.voice.as_ref() {
            let bitrate = self.voice_bitrate(v.guild, v.channel);
            if v.bitrate_sent != Some(bitrate) {
                self.backend.send(Command::VoiceBitrate(bitrate));
                if let Some(v) = self.voice.as_mut() {
                    v.bitrate_sent = Some(bitrate);
                }
            }
        }
        let mut wake: Option<Duration> = None;
        let mut timed_out = false;
        let mut unheard = false;
        let muted = self.call_muted();
        if let Some(v) = self.voice.as_mut() {
            if let Some(r) = v.rejoin.as_mut() {
                match r.left_at {
                    None if now >= r.due => {
                        r.left_at = Some(now);
                        v.leave_pending = true;
                        self.backend.send(Command::VoiceState { guild: v.guild, channel: None, mute: muted, deaf: self.self_deaf });
                        wake = Some(Duration::from_millis(200));
                    }
                    None => wake = Some(r.due - now),
                    Some(at) if r.departed || now >= at + LEAVE_WAIT => {
                        log::info!("voice: rejoining ({})", r.why);
                        v.rejoin = None;
                        v.joined_at = now;
                        self.backend.send(Command::VoiceState { guild: v.guild, channel: Some(v.channel), mute: muted, deaf: self.self_deaf });
                        wake = Some(Duration::from_millis(500));
                    }
                    Some(_) => wake = Some(Duration::from_millis(200)),
                }
            } else if v.dropped {
                if now >= v.joined_at + MOVE_WAIT {
                    unheard = true;
                } else {
                    wake = Some(v.joined_at + MOVE_WAIT - now);
                }
            } else if !v.connected {
                if now >= v.joined_at + JOIN_TIMEOUT {
                    timed_out = true;
                } else {
                    wake = Some(v.joined_at + JOIN_TIMEOUT - now);
                }
            } else if v.attempt > 0 && v.up_since.is_some_and(|at| now >= at + STABLE_AFTER) {
                v.attempt = 0;
            }
        }
        if unheard {
            self.toast(crate::i18n::trf("Voice disconnected: {r}", &[("r", &"Discord disconnected this device from the call")]), true);
            self.leave_voice();
        }
        if timed_out {
            let why = match self.voice.as_ref() {
                Some(v) if v.session_id.is_none() => crate::i18n::tr("Discord didn't answer the join (no permission, or the channel is full?)"),
                Some(v) if v.server.is_none() => crate::i18n::tr("Discord didn't assign a voice server"),
                _ => crate::i18n::tr("the voice server didn't answer"),
            };
            // A join Discord left unanswered twice (one retry, for a request lost
            // on a connection that was dropping) in a call that never came up
            // won't be answered later either: give up rather than retry for
            // minutes. Rejoins of a call that was up keep retrying.
            if self.voice.as_ref().is_some_and(|v| v.session_id.is_none() && v.connected_at.is_none() && v.attempt >= 1) {
                log::warn!("voice: giving up on the join: {why}");
                self.toast(crate::i18n::trf("Couldn't join voice: {why}", &[("why", &why)]), true);
                self.leave_voice();
            } else {
                self.schedule_rejoin(why.to_string());
                wake = Some(Duration::from_millis(500));
            }
        }
        if let Some(w) = wake {
            self.ctx.request_repaint_after(w.max(Duration::from_millis(16)));
        }
    }

    pub fn on_voice_event(&mut self, gen: u64, e: voice::VoiceEvent) {
        let Some(v) = self.voice.as_mut() else { return };
        // A call LiteCord already replaced or stopped.
        if gen != v.gen {
            return;
        }
        match e {
            voice::VoiceEvent::Connected => {
                log::info!("voice: connected (call {gen}) {} ms after the join", v.joined_at.elapsed().as_millis());
                v.connected = true;
                let first = v.connected_at.is_none();
                v.connected_at.get_or_insert_with(Instant::now);
                v.up_since = Some(Instant::now());
                if first {
                    self.voice_cue(crate::audio::Cue::Join);
                }
            }
            voice::VoiceEvent::Speaking { user_id, speaking } => {
                // (Talking in a call is using Discord, for being away.)
                if speaking && self.store.me_id().is_some_and(|me| me.0 == user_id) {
                    crate::presence::active();
                }
                if speaking {
                    v.speaking.insert(user_id);
                } else {
                    v.speaking.remove(&user_id);
                }
            }
            voice::VoiceEvent::Ping(ms) => {
                v.ping = Some(ms);
                if v.pings.len() >= PING_HISTORY {
                    v.pings.pop_front();
                }
                v.pings.push_back((Instant::now(), ms));
            }
            voice::VoiceEvent::Progress(phase) => {
                log::info!("voice: {phase} (call {gen}, {} ms after the join)", v.joined_at.elapsed().as_millis());
                v.phase = phase;
            }
            // Others coming and going, once you're in (the roster at join time is silent).
            // (Discord stays quiet in channels of more than 25 people.)
            voice::VoiceEvent::UserJoined(_) | voice::VoiceEvent::UserLeft(_) if v.connected => {
                let people = self.store.voice.get(&v.channel).map_or(0, Vec::len);
                if people <= 25 {
                    self.voice_cue(if matches!(e, voice::VoiceEvent::UserJoined(_)) { crate::audio::Cue::UserJoin } else { crate::audio::Cue::UserLeave });
                }
            }
            voice::VoiceEvent::UserJoined(_) | voice::VoiceEvent::UserLeft(_) => {}
            voice::VoiceEvent::Disconnected { reason } => {
                log::info!("voice: disconnected ({reason:?}, call {gen})");
                match reason {
                    // LiteCord stopped it itself.
                    None => {}
                    // Close 4014: moved or disconnected by a moderator, or the channel was
                    // deleted; close 4022: call terminated, which a bot's move sends too.
                    // Send nothing, as Discord's client: a move brings a new voice server,
                    // anything else a voice state with no channel. (A rejoin left the new
                    // channel empty for a moment: join-to-create bots deleted it.)
                    Some(r) if dropped_by_discord(&r) => {
                        v.started = false;
                        v.connected = false;
                        v.dropped = true;
                        v.server = None;
                        v.speaking.clear();
                        v.joined_at = Instant::now();
                    }
                    // Discord ended this device's call on purpose (rate limited): don't fight it.
                    Some(r) if r.contains("disconnected this device") => {
                        let channel = v.channel;
                        self.voice = None;
                        self.clear_call_state();
                        self.voice_cue(crate::audio::Cue::Leave);
                        self.toast(crate::i18n::trf("Voice disconnected: {r}", &[("r", &r)]), true);
                        let guild = self.store.channels.get(&channel).and_then(|c| c.guild_id);
                        self.backend.send(Command::VoiceState { guild, channel: None, mute: self.call_muted(), deaf: self.self_deaf });
                    }
                    // A failure that a rejoin can't fix (the channel can't be joined the way
                    // LiteCord joins calls): say so at once instead of retrying for a minute.
                    Some(r) if permanent_failure(&r) => {
                        log::warn!("voice: not retrying: {r}");
                        self.toast(crate::i18n::trf("Couldn't join voice: {why}", &[("why", &explain_failure(&r))]), true);
                        self.leave_voice();
                    }
                    // Everything else (server restart, timeouts, network change…): rejoin.
                    Some(r) => self.schedule_rejoin(r),
                }
            }
        }
    }

    /// Is `user` talking in the call you're in?
    pub fn is_speaking(&self, user: Id) -> bool {
        self.voice.as_ref().is_some_and(|v| v.speaking.contains(&user.0))
    }

    /// When Rencord's CallTimer counts from: the call's connection, while
    /// it's up and the plugin is on (the panel is a line taller then).
    pub fn call_timer_since(&self) -> Option<Instant> {
        self.rencord.enabled(rencord::plugins::ui_plugins::CALL_TIMER_ID)?;
        self.voice.as_ref().filter(|v| v.connected)?.connected_at
    }

    /// Discord's "Voice Connected" box: status (hover for the ping, click for
    /// the connection stats), channel / server (click for the call view),
    /// voice isolation and disconnect. Returns true if it drew something.
    /// The rows stack with no gaps of their own: [`VOICE_PANEL_H`] adds them up.
    pub fn voice_panel(&mut self, ui: &mut Ui, t: &Theme) -> bool {
        let Some(v) = self.voice.as_ref() else { return false };
        ui.spacing_mut().item_spacing.y = 0.0;
        let (connected, ping, stats_open) = (v.connected, v.ping, v.stats_open);
        let rejoining = v.rejoin.is_some() || v.attempt > 0 && !connected;
        let channel = self.store.channels.get(&v.channel).map(crate::store::Store::channel_label).unwrap_or_default();
        // Discord: "channel / server", and for a DM call just "@name".
        let place_line = match v.guild.and_then(|g| self.store.guilds.get(&g)) {
            Some(g) => format!("{channel} / {}", g.guild.name),
            None => format!("@{channel}"),
        };
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 44.0), Sense::hover());
        let phase = v.phase;
        let (label, color) = if connected {
            (crate::i18n::tr("Voice Connected"), ping_color(ping))
        } else if rejoining {
            (crate::i18n::tr("Reconnecting…"), VOICE_YELLOW)
        } else if phase == "securing" {
            (crate::i18n::tr("Securing…"), VOICE_YELLOW)
        } else {
            (crate::i18n::tr("RTC Connecting…"), VOICE_YELLOW)
        };
        let bold = bold_font(14.0);
        let label_w = ui.painter().layout_no_wrap(label.into(), bold.clone(), color).size().x;
        let status = Rect::from_min_size(pos2(rect.left(), rect.top() + 1.0), vec2(label_w + 30.0, 22.0));
        let sresp = ui.interact(status, egui::Id::new("voice_status"), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
        if sresp.hovered() || stats_open {
            ui.painter().rect_filled(status, 4.0, t.bg_hover);
        }
        ui.painter().text(pos2(status.left() + 12.0, status.center().y), Align2::CENTER_CENTER, SIGNAL, icon_font(13.0), color);
        ui.painter().text(pos2(status.left() + 24.0, status.center().y), Align2::LEFT_CENTER, label, bold, color);
        // Rencord's CallTimer (Vencord's): how long you've been in the call,
        // on a line of its own under the channel.
        let call_time = self.call_timer_since().zip(self.rencord.enabled(rencord::plugins::ui_plugins::CALL_TIMER_ID)).map(|(at, p)| {
            rencord::plugins::ui_plugins::call_time(at.elapsed().as_secs(), p.settings.text("format") == "human")
        });
        let tip = match ping {
            Some(ms) => format!("{ms} ms"),
            None => crate::i18n::tr("Measuring ping…").into(),
        };
        let sresp = if stats_open { sresp } else { sresp.on_hover_text(tip) };
        let toggle_stats = sresp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked();
        // Channel / server: opens the call view.
        let line = Rect::from_min_max(pos2(rect.left(), rect.top() + 24.0), pos2(rect.right() - 76.0, rect.bottom()));
        let lresp = ui.interact(line, egui::Id::new("voice_channel_line"), Sense::click());
        let fg = if lresp.hovered() { t.interactive_hover } else { t.text_muted };
        let p = ui.painter_at(line);
        let text = p.text(pos2(line.left() + 6.0, line.center().y), Align2::LEFT_CENTER, place_line, FontId::proportional(12.5), fg);
        if lresp.hovered() {
            p.hline(text.x_range(), text.bottom() - 1.0, Stroke::new(1.0_f32, fg));
        }
        let open_view = lresp.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(crate::i18n::tr("Open the call")).clicked();
        // Voice isolation, then hang up.
        let iso_on = self.voice_ui.prefs.voice_isolation;
        let iso = Rect::from_center_size(pos2(rect.right() - 52.0, rect.center().y), vec2(32.0, 32.0));
        let iresp = ui.interact(iso, egui::Id::new("voice_isolation_toggle"), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
        if iresp.hovered() {
            ui.painter().rect_filled(iso, 6.0, t.bg_hover);
        }
        let ic = if iresp.hovered() { t.header_primary } else { t.interactive_normal };
        ui.painter().text(iso.center(), Align2::CENTER_CENTER, WAVEFORM, icon_font(16.0), ic);
        if !iso_on {
            ui.painter().line_segment([iso.center() + vec2(-8.0, -8.0), iso.center() + vec2(8.0, 8.0)], Stroke::new(2.0_f32, ic));
        }
        // Discord's Noise Suppression popout (no tooltip while it's open).
        let popout = self.noise_popout_open();
        crate::ui::a11y(&iresp, egui::WidgetType::Button, crate::i18n::tr("Noise Suppression"));
        let iresp = if popout { iresp } else { iresp.on_hover_text(crate::i18n::tr("Noise Suppression")) };
        if iresp.clicked() {
            if popout {
                self.close_noise_popout();
            } else {
                self.ctx.data_mut(|d| d.insert_temp(egui::Id::new(NOISE_POPOUT), true));
            }
        }
        if self.noise_popout_open() {
            self.noise_suppression_popout(ui.ctx(), iso);
        }
        let hang = Rect::from_center_size(pos2(rect.right() - 18.0, rect.center().y), vec2(32.0, 32.0));
        let resp = ui.interact(hang, egui::Id::new("voice_hangup"), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
        crate::ui::a11y(&resp, egui::WidgetType::Button, crate::i18n::tr("Disconnect"));
        if resp.hovered() {
            ui.painter().rect_filled(hang, 6.0, t.bg_hover);
        }
        ui.painter().text(hang.center(), Align2::CENTER_CENTER, HANG_UP, icon_font(17.0), if resp.hovered() { t.header_primary } else { t.interactive_normal });
        if resp.on_hover_text(crate::i18n::tr("Disconnect")).clicked() {
            self.leave_voice();
            return true;
        }
        if let Some(time) = call_time {
            let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), CALL_TIMER_LINE), Sense::hover());
            ui.painter().text(pos2(row.left() + 6.0, row.center().y), Align2::LEFT_CENTER, format!("Connected for {time}"), FontId::monospace(12.0), t.text_muted);
            ui.ctx().request_repaint_after(Duration::from_secs(1));
        }
        // Discord's row of call buttons under it: camera, Share Your Screen and the
        // Soundboard and voice mini-window (Activities aren't in LiteCord, so they aren't shown).
        ui.add_space(7.0);
        let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), 32.0), Sense::hover());
        let w = (row.width() - 24.0) / 4.0;
        let cam = Rect::from_min_size(row.min, vec2(w, 32.0));
        let cr = ui.interact(cam, egui::Id::new("voice_panel_camera"), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
        let cam_on = self.camera.on.is_some();
        let cam_ready = self.voice.as_ref().is_some_and(|v| v.connected);
        let fill = if cam_on { VOICE_GREEN } else { crate::ui::soundboard::button_fill(self.camera.pending, cr.hovered(), t) };
        ui.painter().rect_filled(cam, 8.0, fill);
        ui.painter().rect_stroke(cam, 8.0, Stroke::new(1.0_f32, rgba(151, 151, 159, 10)));
        let fg = if cam_on { Color32::WHITE } else if cam_ready { t.header_primary } else { t.text_muted };
        ui.painter().text(cam.center(), Align2::CENTER_CENTER, crate::camera::CAMERA, icon_font(18.0), fg);
        let tip = if cam_on { "Turn Off Camera" } else if self.camera.pending { "Starting your camera…" } else if cam_ready { "Turn On Camera" } else { "Turn On Camera (once you're connected)" };
        let tip = crate::i18n::tr(tip);
        crate::ui::a11y(&cr, egui::WidgetType::Button, tip);
        let camera_clicked = cr.on_hover_text(tip).clicked() && cam_ready;
        let live = self.go_live.is_some();
        let can_share = live || self.can_go_live();
        let share = Rect::from_min_size(pos2(cam.right() + 8.0, row.top()), vec2(w, 32.0));
        let sr = ui.interact(share, egui::Id::new("voice_panel_share"), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
        let fill = if live { crate::golive::LIVE_RED } else { crate::ui::soundboard::button_fill(false, sr.hovered(), t) };
        ui.painter().rect_filled(share, 8.0, fill);
        ui.painter().rect_stroke(share, 8.0, Stroke::new(1.0_f32, rgba(151, 151, 159, 10)));
        let fg = if live { Color32::WHITE } else if can_share { t.header_primary } else { t.text_muted };
        ui.painter().text(share.center(), Align2::CENTER_CENTER, crate::golive::SCREEN, icon_font(18.0), fg);
        let tip = if live {
            "Stop Streaming"
        } else if can_share {
            "Share Your Screen"
        } else if self.golive_ui.picking.is_some() {
            "Waiting for your desktop's screen picker…"
        } else {
            "Share Your Screen (once you're connected)"
        };
        // (Named after what it does now: "Stop Streaming" while live.)
        let tip = crate::i18n::tr(tip);
        crate::ui::a11y(&sr, egui::WidgetType::Button, tip);
        let share_clicked = sr.on_hover_text(tip).clicked();
        let sb = Rect::from_min_size(pos2(share.right() + 8.0, row.top()), vec2(w, 32.0));
        let br = ui.interact(sb, egui::Id::new("voice_panel_soundboard"), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
        crate::ui::a11y(&br, egui::WidgetType::Button, crate::i18n::tr("Open Soundboard"));
        let sb_open = self.soundboard_open();
        ui.painter().rect_filled(sb, 8.0, crate::ui::soundboard::button_fill(sb_open, br.hovered(), t));
        ui.painter().rect_stroke(sb, 8.0, Stroke::new(1.0_f32, rgba(151, 151, 159, 10)));
        ui.painter().text(sb.center(), Align2::CENTER_CENTER, crate::ui::soundboard::SOUNDBOARD, icon_font(18.0), t.header_primary);
        self.soundboard_anchor(sb);
        if br.on_hover_text(crate::i18n::tr("Open Soundboard")).clicked() {
            self.toggle_soundboard(sb);
        }
        let mini = Rect::from_min_size(pos2(sb.right() + 8.0, row.top()), vec2(w, 32.0));
        let mr = ui.interact(mini, egui::Id::new("voice_panel_mini_window"), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
        let mini_tip = crate::i18n::tr(if self.voice_mini_open { "Close voice mini-window" } else { "Pop out voice mini-window" });
        crate::ui::a11y(&mr, egui::WidgetType::Button, mini_tip);
        ui.painter().rect_filled(mini, 8.0, crate::ui::soundboard::button_fill(self.voice_mini_open, mr.hovered(), t));
        ui.painter().rect_stroke(mini, 8.0, Stroke::new(1.0_f32, rgba(151, 151, 159, 10)));
        ui.painter().text(mini.center(), Align2::CENTER_CENTER, crate::style::icon::OPEN_EXTERNAL, icon_font(16.0), t.header_primary);
        if mr.on_hover_text(mini_tip).clicked() {
            self.voice_mini_open = !self.voice_mini_open;
            if !self.voice_mini_open {
                reset_mini_window_hwnd();
            }
        }
        if share_clicked {
            // Watching streams: Discord's menu with "Stop Watching — name" for each.
            // While you stream, the same menu has Change Quality, Change Source and Stop Streaming.
            if self.offers_stop_watching() || live {
                self.toggle_voice_menu(crate::ui::voice_menu::VoiceMenuKind::ManageStreams, share);
            } else {
                self.open_share_picker();
            }
        }
        self.voice_menu_anchor(crate::ui::voice_menu::VoiceMenuKind::ManageStreams, share);
        self.voice_menu_anchor(crate::ui::voice_menu::VoiceMenuKind::StreamQuality, share);
        if camera_clicked {
            self.toggle_camera();
        }
        if open_view {
            self.open_call_view();
        }
        if let Some(v) = self.voice.as_mut() {
            if toggle_stats {
                v.stats_open = !v.stats_open;
            }
            if v.stats_open {
                self.voice_stats_popover(ui.ctx(), t, rect, status);
            }
        }
        true
    }

    /// Discord's connection stats (click "Voice Connected"): ping over the last
    /// minutes, the voice server, average / last ping and the encryption.
    fn voice_stats_popover(&mut self, ctx: &egui::Context, t: &Theme, panel: Rect, status: Rect) {
        let Some(v) = self.voice.as_ref() else { return };
        let pings: Vec<(Instant, u32)> = v.pings.iter().copied().collect();
        let server = v.server.as_ref().map(|(_, e)| endpoint_name(e)).filter(|s| !s.is_empty());
        let (connected, last) = (v.connected, v.ping);
        let average = (!pings.is_empty()).then(|| pings.iter().map(|(_, ms)| u64::from(*ms)).sum::<u64>() / pings.len() as u64);
        let area = egui::Area::new(egui::Id::new("voice_stats"))
            .order(Order::Foreground)
            .pivot(Align2::LEFT_BOTTOM)
            .fixed_pos(pos2(panel.left() - 6.0, panel.top() - 14.0))
            .sized_off_screen(ctx)
            .show(ctx, |ui| {
                Frame::none()
                    .fill(t.bg_floating)
                    .rounding(10.0)
                    .stroke(Stroke::new(1.0_f32, t.border_subtle))
                    .shadow(egui::epaint::Shadow { offset: vec2(0.0, 6.0), blur: 20.0, spread: 0.0, color: Color32::from_black_alpha(120) })
                    .inner_margin(Margin::same(12.0))
                    .show(ui, |ui| {
                        ui.set_width(276.0);
                        ui.spacing_mut().item_spacing.y = 2.0;
                        ping_graph(ui, t, &pings);
                        ui.add_space(10.0);
                        let title = server.unwrap_or_else(|| crate::i18n::tr("Voice server").into());
                        ui.label(RichText::new(title).font(bold_font(15.0)).color(t.header_primary));
                        ui.add_space(2.0);
                        let ms = |v: Option<u64>| v.map_or_else(|| "–".to_string(), |v| format!("{v} ms"));
                        for (name, value) in [(crate::i18n::tr("Average ping"), ms(average)), (crate::i18n::tr("Last ping"), ms(last.map(u64::from)))] {
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 4.0;
                                ui.label(RichText::new(crate::i18n::trf("{name}:", &[("name", &name)])).size(13.0).color(t.text_muted));
                                ui.label(RichText::new(value).size(13.0).color(t.text_normal));
                            });
                        }
                        ui.add_space(6.0);
                        ui.add(egui::Label::new(RichText::new(crate::i18n::tr("You may notice delayed audio at 250 ms or higher. If it doesn't settle, disconnect and join again.")).size(12.0).color(t.text_muted)).wrap());
                        ui.add_space(8.0);
                        let y = ui.cursor().top();
                        ui.painter().hline(ui.max_rect().x_range(), y, Stroke::new(1.0_f32, t.border_subtle));
                        ui.add_space(8.0);
                        let (glyph_color, title, sub) = if connected {
                            (VOICE_GREEN, crate::i18n::tr("Secure Connection"), crate::i18n::tr("End-to-end encrypted (DAVE): only people in the call can hear it."))
                        } else {
                            (t.text_muted, crate::i18n::tr("Securing connection…"), crate::i18n::tr("Setting up end-to-end encryption (DAVE)."))
                        };
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 6.0;
                            ui.label(RichText::new(LOCK).font(icon_font(13.0)).color(glyph_color));
                            ui.label(RichText::new(title).size(13.0).color(glyph_color));
                        });
                        ui.add(egui::Label::new(RichText::new(sub).size(12.0).color(t.text_muted)).wrap());
                    });
            });
        // Click elsewhere or Escape closes it (the status line toggles it itself).
        let outside = ctx.input(|i| i.pointer.any_pressed() && i.pointer.interact_pos().is_some_and(|p| !area.response.rect.contains(p) && !status.contains(p)));
        if outside || ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            if let Some(v) = self.voice.as_mut() {
                v.stats_open = false;
            }
        }
    }

    /// Compact always-on-top pop-out window showing who is in the call / speaking,
    /// with Mute, Deafen, and Disconnect buttons. Destroyed immediately when closed
    /// or outside a call so it costs zero RAM/CPU when not in use.
    pub fn voice_mini_window_ui(&mut self, ctx: &egui::Context) {
        let Some(v) = self.voice.as_ref() else {
            self.voice_mini_open = false;
            reset_mini_window_hwnd();
            return;
        };
        if !self.voice_mini_open {
            reset_mini_window_hwnd();
            return;
        }
        let channel = v.channel;
        let guild = v.guild;
        let connected = v.connected;
        let only_speaking = self.voice_ui.prefs.mini_window_only_speaking;
        let me = self.store.me_id();
        let channel_users = self.store.voice.get(&channel).map(Vec::as_slice).unwrap_or(&[]);
        let member_ids = select_mini_members(me, channel_users, &v.speaking, only_speaking);
        let channel_name = self
            .store
            .channels
            .get(&channel)
            .and_then(|c| c.name.as_deref())
            .filter(|n| !n.is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| crate::i18n::tr("Voice").into());
        let members: Vec<(Id, String, Option<String>, bool, bool, bool)> = member_ids
            .into_iter()
            .map(|uid| {
                let is_me = Some(uid) == me;
                let user = if is_me { self.store.me.as_ref() } else { self.store.users.get(&uid) };
                let name = self
                    .store
                    .nick_in(guild, Some(channel), uid)
                    .or_else(|| user.map(|u| u.display_name().to_string()))
                    .unwrap_or_else(|| uid.0.to_string());
                let avatar = user.and_then(|u| u.avatar_url(64));
                let speaking = self.is_speaking(uid);
                let (muted, deafened) = if is_me {
                    (self.call_muted(), self.self_deaf)
                } else {
                    let f = self.store.voice_flags_in(channel, uid);
                    (f.muted || f.deafened, f.deafened)
                };
                (uid, name, avatar, speaking, muted, deafened)
            })
            .collect();

        let t = self.theme.clone();
        let self_mute = self.call_muted();
        let self_deaf = self.self_deaf;
        let saved_pos = self.voice_ui.prefs.mini_window_pos;
        let transparency = self.voice_ui.prefs.mini_window_transparency.clamp(0.0, 80.0);
        let bg_alpha = ((1.0 - transparency / 100.0) * 255.0).round() as u8;
        let bg_fill = Color32::from_rgba_unmultiplied(t.bg_floating.r(), t.bg_floating.g(), t.bg_floating.b(), bg_alpha);
        let border_color = Color32::from_rgba_unmultiplied(t.border_subtle.r(), t.border_subtle.g(), t.border_subtle.b(), bg_alpha.max(70));
        let row_count = members.len().clamp(1, 8);
        let list_h = row_count as f32 * 30.0 + row_count.saturating_sub(1) as f32 * 2.0;
        // Exact sum with item_spacing = 0: 20 margins + 26 header + 8 gap + list_h + 8 gap + 20 slider + 8 gap + 32 buttons.
        let height = 20.0 + 26.0 + 8.0 + list_h + 8.0 + 20.0 + 8.0 + 32.0;
        let mut builder = egui::ViewportBuilder::default()
            .with_title("LiteCord Voice")
            .with_decorations(false)
            .with_transparent(true)
            .with_always_on_top()
            .with_resizable(false)
            .with_taskbar(false)
            .with_inner_size(vec2(252.0, height));
        if let Some((x, y)) = saved_pos.filter(|(x, y)| x.is_finite() && y.is_finite() && *x > -10000.0 && *y > -10000.0) {
            builder = builder.with_position(pos2(x, y));
        }

        let mut close = false;
        let mut toggle_filter = false;
        let mut toggle_mute = false;
        let mut toggle_deaf = false;
        let mut disconnect = false;
        let mut new_pos: Option<(f32, f32)> = None;
        let mut new_transparency: Option<(f32, bool)> = None;

        ctx.show_viewport_immediate(egui::ViewportId::from_hash_of("voice_mini_window"), builder, |vctx, _class| {
            ensure_mini_window_transparent(!t.light);
            if vctx.input(|i| i.viewport().close_requested()) {
                close = true;
            }
            if let Some(inner) = vctx.input(|i| i.viewport().inner_rect) {
                if (inner.height() - height).abs() >= 2.0 || (inner.width() - 252.0).abs() >= 2.0 {
                    vctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(vec2(252.0, height)));
                }
            }
            if !vctx.input(|i| i.pointer.any_down()) {
                if let Some(outer) = vctx.input(|i| i.viewport().outer_rect) {
                    let p = outer.min;
                    if p.x.is_finite() && p.y.is_finite() && p.x > -10000.0 && p.y > -10000.0 {
                        let pos = (p.x.round(), p.y.round());
                        if saved_pos.is_none_or(|(sx, sy)| (sx - pos.0).abs() >= 1.0 || (sy - pos.1).abs() >= 1.0) {
                            new_pos = Some(pos);
                        }
                    }
                }
            }
            egui::CentralPanel::default()
                .frame(Frame::none().fill(bg_fill).rounding(10.0).stroke(Stroke::new(1.0_f32, border_color)).inner_margin(Margin::same(10.0)))
                .show(vctx, |ui| {
                    ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
                    // Draggable header: status dot + channel name + filter & close buttons.
                    let (hdr, _) = ui.allocate_exact_size(vec2(ui.available_width(), 26.0), Sense::hover());
                    let close_rect = Rect::from_center_size(pos2(hdr.right() - 11.0, hdr.center().y), vec2(22.0, 22.0));
                    let filter_rect = Rect::from_center_size(pos2(close_rect.left() - 15.0, hdr.center().y), vec2(22.0, 22.0));
                    let drag_rect = Rect::from_min_max(hdr.min, pos2(filter_rect.left() - 6.0, hdr.max.y));
                    let drag = ui.interact(drag_rect, egui::Id::new("mini_voice_drag"), Sense::drag());
                    if drag.drag_started() {
                        vctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
                    }
                    let dot_color = if connected { VOICE_GREEN } else { VOICE_YELLOW };
                    ui.painter().circle_filled(pos2(hdr.left() + 6.0, hdr.center().y), 4.0, dot_color);
                    let title_rect = Rect::from_min_max(pos2(hdr.left() + 16.0, hdr.top()), pos2(drag_rect.right(), hdr.bottom()));
                    ui.painter_at(title_rect).text(
                        pos2(title_rect.left(), title_rect.center().y),
                        Align2::LEFT_CENTER,
                        &channel_name,
                        bold_font(13.0),
                        t.header_primary,
                    );

                    let fr = ui.interact(filter_rect, egui::Id::new("mini_voice_filter"), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
                    if fr.hovered() || only_speaking {
                        ui.painter().rect_filled(filter_rect, 4.0, t.bg_hover);
                    }
                    let filter_icon = if only_speaking { crate::style::icon::VOICE } else { crate::style::icon::PEOPLE };
                    let filter_tip = crate::i18n::tr(if only_speaking { "Showing speaking only (click for all)" } else { "Showing all in call (click for speaking only)" });
                    crate::ui::a11y(&fr, egui::WidgetType::Button, filter_tip);
                    ui.painter().text(
                        filter_rect.center(),
                        Align2::CENTER_CENTER,
                        filter_icon,
                        icon_font(13.0),
                        if only_speaking || fr.hovered() { t.header_primary } else { t.interactive_normal },
                    );
                    if fr.on_hover_text(filter_tip).clicked() {
                        toggle_filter = true;
                    }

                    let cr = ui.interact(close_rect, egui::Id::new("mini_voice_close"), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
                    if cr.hovered() {
                        ui.painter().rect_filled(close_rect, 4.0, t.bg_hover);
                    }
                    crate::ui::a11y(&cr, egui::WidgetType::Button, crate::i18n::tr("Close"));
                    ui.painter().text(
                        close_rect.center(),
                        Align2::CENTER_CENTER,
                        crate::style::icon::CLOSE,
                        icon_font(12.0),
                        if cr.hovered() { t.header_primary } else { t.interactive_normal },
                    );
                    if cr.on_hover_text(crate::i18n::tr("Close")).clicked() {
                        close = true;
                    }

                    ui.add_space(8.0);
                    egui::ScrollArea::vertical().max_height(list_h).auto_shrink([false, false]).show(ui, |ui| {
                        ui.spacing_mut().item_spacing = vec2(0.0, 2.0);
                        if members.is_empty() {
                            let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 30.0), Sense::hover());
                            ui.painter().text(r.center(), Align2::CENTER_CENTER, crate::i18n::tr("No one is speaking"), FontId::proportional(12.5), t.text_muted);
                        } else {
                            for (_uid, name, avatar, speaking, muted, deafened) in &members {
                                let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), 30.0), Sense::hover());
                                if *speaking {
                                    ui.painter().rect_filled(row, 6.0, rgba(35, 165, 90, 38));
                                }
                                let av = Rect::from_center_size(pos2(row.left() + 15.0, row.center().y), vec2(22.0, 22.0));
                                crate::ui::paint_avatar(ui, av, avatar.clone(), name);
                                if *speaking {
                                    crate::ui::avatar_stroke(ui.painter(), av, 1.5, Stroke::new(2.0_f32, VOICE_GREEN));
                                }
                                let mut right = row.right() - 6.0;
                                if *deafened {
                                    ui.painter().text(pos2(right - 8.0, row.center().y), Align2::CENTER_CENTER, crate::style::icon::DEAFENED, icon_font(13.0), VOICE_RED);
                                    right -= 18.0;
                                }
                                if *muted {
                                    ui.painter().text(pos2(right - 8.0, row.center().y), Align2::CENTER_CENTER, crate::style::icon::MIC_OFF, icon_font(13.0), VOICE_RED);
                                    right -= 18.0;
                                }
                                let name_rect = Rect::from_min_max(pos2(av.right() + 9.0, row.top()), pos2(right, row.bottom()));
                                ui.painter_at(name_rect).text(
                                    pos2(name_rect.left(), name_rect.center().y),
                                    Align2::LEFT_CENTER,
                                    name,
                                    if *speaking { bold_font(13.0) } else { FontId::proportional(13.0) },
                                    if *speaking { t.header_primary } else { t.text_normal },
                                );
                            }
                        }
                    });

                    ui.add_space(8.0);
                    // Inline transparency slider (0% solid .. 80% transparent).
                    let (trow, _) = ui.allocate_exact_size(vec2(ui.available_width(), 20.0), Sense::hover());
                    let label_w = 34.0;
                    let srect = Rect::from_min_max(trow.min, pos2(trow.right() - label_w, trow.max.y));
                    let sresp = ui.interact(srect, egui::Id::new("mini_voice_transparency"), Sense::click_and_drag()).on_hover_cursor(egui::CursorIcon::PointingHand);
                    let track = Rect::from_min_max(pos2(srect.left() + 5.0, srect.center().y - 2.0), pos2(srect.right() - 5.0, srect.center().y + 2.0));
                    let mut tr_val = transparency;
                    if let Some(p) = sresp.interact_pointer_pos().filter(|_| sresp.dragged() || sresp.is_pointer_button_down_on() || sresp.clicked()) {
                        tr_val = (((p.x - track.left()) / track.width()).clamp(0.0, 1.0) * 80.0).round();
                        new_transparency = Some((tr_val, sresp.drag_stopped() || sresp.clicked()));
                    } else if sresp.drag_stopped() {
                        new_transparency = Some((tr_val, true));
                    }
                    let frac = (tr_val / 80.0).clamp(0.0, 1.0);
                    let kx = track.left() + frac * track.width();
                    ui.painter().rect_filled(track, 2.0, rgba(255, 255, 255, 45));
                    ui.painter().rect_filled(Rect::from_min_max(track.min, pos2(kx, track.bottom())), 2.0, t.accent);
                    ui.painter().circle_filled(pos2(kx, track.center().y), 5.0, Color32::WHITE);
                    ui.painter().text(pos2(trow.right() - 2.0, trow.center().y), Align2::RIGHT_CENTER, format!("{tr_val:.0}%"), FontId::proportional(11.0), t.text_muted);
                    sresp.on_hover_text(crate::i18n::tr("Background transparency"));

                    ui.add_space(8.0);
                    let (bar, _) = ui.allocate_exact_size(vec2(ui.available_width(), 32.0), Sense::hover());
                    let bw = (bar.width() - 12.0) / 3.0;
                    let btns = [
                        (
                            "mini_voice_mute",
                            if self_mute { crate::style::icon::MIC_OFF } else { crate::style::icon::MIC },
                            crate::i18n::tr(if self_mute { "Unmute" } else { "Mute" }),
                            self_mute,
                            false,
                        ),
                        (
                            "mini_voice_deaf",
                            if self_deaf { crate::style::icon::DEAFENED } else { crate::style::icon::HEADPHONES },
                            crate::i18n::tr(if self_deaf { "Undeafen" } else { "Deafen" }),
                            self_deaf,
                            false,
                        ),
                        ("mini_voice_leave", HANG_UP, crate::i18n::tr("Disconnect"), false, true),
                    ];
                    for (idx, (id_str, glyph, tip, active_red, is_danger)) in btns.into_iter().enumerate() {
                        let r = Rect::from_min_size(pos2(bar.left() + idx as f32 * (bw + 6.0), bar.top()), vec2(bw, 32.0));
                        let resp = ui.interact(r, egui::Id::new(id_str), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
                        crate::ui::a11y(&resp, egui::WidgetType::Button, tip);
                        let fill = if is_danger && resp.hovered() {
                            VOICE_RED
                        } else if active_red {
                            rgba(242, 63, 67, 45)
                        } else {
                            crate::ui::soundboard::button_fill(false, resp.hovered(), &t)
                        };
                        let fg = if is_danger && resp.hovered() {
                            Color32::WHITE
                        } else if active_red {
                            VOICE_RED
                        } else if resp.hovered() {
                            t.header_primary
                        } else {
                            t.interactive_normal
                        };
                        ui.painter().rect_filled(r, 6.0, fill);
                        ui.painter().text(r.center(), Align2::CENTER_CENTER, glyph, icon_font(16.0), fg);
                        if resp.on_hover_text(tip).clicked() {
                            match idx {
                                0 => toggle_mute = true,
                                1 => toggle_deaf = true,
                                _ => disconnect = true,
                            }
                        }
                    }
                });
        });

        if let Some(pos) = new_pos {
            self.voice_ui.prefs.mini_window_pos = Some(pos);
            self.voice_ui.save_voice_prefs();
        }
        if let Some((tr_val, save)) = new_transparency {
            self.voice_ui.prefs.mini_window_transparency = tr_val;
            if save {
                self.voice_ui.changed();
            }
        }
        if toggle_filter {
            self.voice_ui.prefs.mini_window_only_speaking = !self.voice_ui.prefs.mini_window_only_speaking;
            self.voice_ui.changed();
        }
        if toggle_mute {
            self.toggle_self_mute();
        }
        if toggle_deaf {
            self.toggle_self_deaf();
        }
        if disconnect {
            self.voice_mini_open = false;
            reset_mini_window_hwnd();
            self.leave_voice();
        } else if close {
            self.voice_mini_open = false;
            reset_mini_window_hwnd();
        }
    }
}

/// Ordered member list for the voice mini-window: `me` first, then others in
/// channel order, optionally filtered to currently speaking users.
fn select_mini_members(me: Option<Id>, channel_users: &[Id], speaking: &HashSet<u64>, only_speaking: bool) -> Vec<Id> {
    let others = channel_users.iter().copied().filter(move |u| Some(*u) != me);
    me.into_iter().chain(others).filter(|u| !only_speaking || speaking.contains(&u.0)).collect()
}

#[cfg(windows)]
static MINI_WINDOW_HWND: std::sync::atomic::AtomicIsize = std::sync::atomic::AtomicIsize::new(0);
#[cfg(windows)]
static MINI_WINDOW_DARK: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);

fn reset_mini_window_hwnd() {
    #[cfg(windows)]
    {
        MINI_WINDOW_HWND.store(0, std::sync::atomic::Ordering::Relaxed);
        MINI_WINDOW_DARK.store(0, std::sync::atomic::Ordering::Relaxed);
    }
}

/// Enable DWM per-pixel alpha on Windows for the "LiteCord Voice" child viewport
/// (without it, transparent OpenGL backgrounds blend over opaque black).
fn ensure_mini_window_transparent(dark: bool) {
    #[cfg(windows)]
    {
        use std::sync::atomic::Ordering::Relaxed;
        use windows_sys::Win32::UI::WindowsAndMessaging::FindWindowW;
        let want_dark: u8 = if dark { 2 } else { 1 };
        let mut hwnd = MINI_WINDOW_HWND.load(Relaxed);
        if hwnd == 0 {
            let title: Vec<u16> = "LiteCord Voice\0".encode_utf16().collect();
            hwnd = unsafe { FindWindowW(std::ptr::null(), title.as_ptr()) } as isize;
            if hwnd != 0 {
                MINI_WINDOW_HWND.store(hwnd, Relaxed);
                MINI_WINDOW_DARK.store(0, Relaxed);
            }
        }
        if hwnd != 0 && MINI_WINDOW_DARK.load(Relaxed) != want_dark {
            MINI_WINDOW_DARK.store(want_dark, Relaxed);
            crate::backdrop::set(hwnd, true, dark, true, crate::features::GlassBlur::Off);
        }
    }
    #[cfg(not(windows))]
    let _ = dark;
}

/// Ping over the last five minutes: a green line with a soft fill, ms on the
/// right, clock times underneath.
fn ping_graph(ui: &mut Ui, t: &Theme, pings: &[(Instant, u32)]) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 104.0), Sense::hover());
    let p = ui.painter_at(rect);
    p.rect_filled(rect, 8.0, t.bg_tertiary);
    let plot = Rect::from_min_max(rect.min + vec2(10.0, 10.0), rect.max - vec2(30.0, 22.0));
    let small = FontId::proportional(10.5);
    let peak = pings.iter().map(|(_, ms)| *ms).max().unwrap_or(0);
    // A round top: 20, 40, 60, 80, 100, 150, 200, 300, 400, 500, 1000…
    let top = [20u32, 40, 60, 80, 100, 150, 200, 300, 400, 500, 1000, 2000, 5000].into_iter().find(|v| *v >= peak).unwrap_or(peak.max(1));
    for (frac, value) in [(0.0, 0), (0.5, top / 2), (1.0, top)] {
        let y = plot.bottom() - frac * plot.height();
        p.hline(plot.x_range(), y, Stroke::new(1.0_f32, t.border_subtle));
        p.text(pos2(rect.right() - 8.0, y), Align2::RIGHT_CENTER, value.to_string(), small.clone(), t.text_muted);
    }
    let now = Instant::now();
    let window = GRAPH_WINDOW.as_secs_f32();
    let x_at = |ago: f32| plot.right() - ago / window * plot.width();
    // Every other whole minute under the graph, in the app's clock format.
    let wall = chrono::Local::now();
    let into_minute = f32::from(chrono::Timelike::second(&wall) as u8);
    for k in 0..5 {
        let ago = into_minute + 60.0 * k as f32;
        let x = x_at(ago);
        if x < plot.left() + 20.0 {
            break;
        }
        let at = wall - chrono::Duration::seconds(ago as i64);
        if chrono::Timelike::minute(&at) % 2 != 0 || x > plot.right() - 16.0 {
            continue;
        }
        let label = crate::dates::format(&at, crate::dates::Format::Time);
        p.text(pos2(x, plot.bottom() + 11.0), Align2::CENTER_CENTER, label, small.clone(), t.text_muted);
    }
    let points: Vec<egui::Pos2> = pings
        .iter()
        .map(|(at, ms)| (now.saturating_duration_since(*at).as_secs_f32(), *ms))
        .filter(|(ago, _)| *ago <= window)
        .map(|(ago, ms)| pos2(x_at(ago), plot.bottom() - (ms as f32 / top as f32).min(1.0) * plot.height()))
        .collect();
    match points.len() {
        0 => {
            p.text(plot.center(), Align2::CENTER_CENTER, crate::i18n::tr("Measuring…"), FontId::proportional(12.0), t.text_muted);
        }
        1 => {
            p.circle_filled(points[0], 3.0, VOICE_GREEN);
        }
        _ => {
            // Soft fill under the line (fades towards the baseline).
            let mut mesh = egui::Mesh::default();
            let (high, low) = (rgba(0x23, 0xa5, 0x5a, 70), rgba(0x23, 0xa5, 0x5a, 0));
            for pt in &points {
                mesh.colored_vertex(*pt, high);
                mesh.colored_vertex(pos2(pt.x, plot.bottom()), low);
            }
            for i in 0..points.len() as u32 - 1 {
                let k = i * 2;
                mesh.add_triangle(k, k + 1, k + 2);
                mesh.add_triangle(k + 1, k + 2, k + 3);
            }
            p.add(egui::Shape::mesh(mesh));
            p.add(egui::Shape::line(points.clone(), Stroke::new(2.0_f32, VOICE_GREEN)));
            if let Some(last) = points.last() {
                p.circle_filled(*last, 3.0, VOICE_GREEN);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bot_move_waits_for_the_new_call_instead_of_rejoining() {
        assert!(dropped_by_discord("Discord disconnected this device from the call"));
        assert!(dropped_by_discord("Discord voice call was terminated (4022)"));
        assert!(!dropped_by_discord("Discord voice disconnected this device: rate limited (4021)"));
        assert!(!dropped_by_discord("Discord voice session timed out; rejoin the call (4009)"));
    }

    #[test]
    fn per_person_choices_are_saved_and_survive_a_reset() {
        let mut prefs = VoicePrefs { input_volume: 40.0, ..Default::default() };
        prefs.local_soundboard_mutes.insert(2);
        prefs.disabled_videos.insert(3);
        prefs.stream_mutes.insert(4);
        prefs.message_previews_off.insert(5);
        prefs.stream_attenuation_strength = 80.0;
        let saved = serde_json::to_string(&prefs).unwrap();
        assert_eq!(serde_json::from_str::<VoicePrefs>(&saved).unwrap(), prefs);
        // A file from before these choices existed still loads, with Discord's defaults.
        let old: VoicePrefs = serde_json::from_str("{}").unwrap();
        assert!(old.disabled_videos.is_empty() && old.stream_mutes.is_empty() && old.message_previews_off.is_empty());
        assert!(old.stream_attenuation && old.stream_attenuation_strength == 50.0);
        assert!((old.audio().stream_attenuation - 0.5).abs() < 1e-6);
        prefs.reset();
        assert_eq!(prefs.input_volume, 100.0);
        assert_eq!(prefs.stream_attenuation_strength, 50.0);
        assert!(prefs.local_soundboard_mutes.contains(&2) && prefs.disabled_videos.contains(&3));
        assert!(prefs.stream_mutes.contains(&4) && prefs.message_previews_off.contains(&5));
    }

    #[test]
    fn your_own_voice_state_is_read_against_the_call() {
        let (guild, here, there) = (Some(Id(1)), Id(10), Id(11));
        let state = |g: u64, c: Option<u64>, session: &str| serde_json::json!({ "guild_id": g.to_string(), "channel_id": c.map(|c| c.to_string()), "session_id": session });
        let read = |answered: bool, d: Value| own_voice_state(guild, here, answered, Some("mine"), &d);
        assert_eq!(read(true, state(1, Some(10), "mine")), OwnState::In(here));
        // A moderator moved you.
        assert_eq!(read(true, state(1, Some(11), "mine")), OwnState::In(there));
        assert_eq!(read(true, state(1, None, "mine")), OwnState::Gone);
        // Switching channels: late news of the one you left, before the answer to the join.
        assert_eq!(read(false, state(1, Some(11), "mine")), OwnState::Ignore);
        assert_eq!(read(false, state(1, Some(10), "mine")), OwnState::In(here));
        // Switching servers: leaving the old one isn't the end of the new call.
        assert_eq!(read(false, state(2, None, "mine")), OwnState::Ignore);
        assert_eq!(read(true, state(2, Some(20), "phone")), OwnState::OtherDevice { joined: true });
        assert_eq!(read(true, state(1, None, "phone")), OwnState::OtherDevice { joined: false });
    }

    #[test]
    fn endpoint_names_match_discords() {
        assert_eq!(endpoint_name("c-lhr09-6118dde8.discord.media:443"), "c-lhr09-6118dde8");
        assert_eq!(endpoint_name("wss://rotterdam1234.discord.media"), "rotterdam1234");
        assert_eq!(ping_color(Some(23)), VOICE_GREEN);
        assert_eq!(ping_color(Some(400)), VOICE_RED);
    }

    #[test]
    fn only_deterministic_failures_skip_the_rejoin() {
        assert!(permanent_failure("Required DAVE version 1 encryption was not negotiated"));
        assert!(permanent_failure("Discord requested a voice encryption downgrade; call stopped"));
        assert!(permanent_failure("Discord voice authentication failed; the voice token is invalid (4004)"));
        assert!(!permanent_failure("Voice connection timed out"));
        assert!(!permanent_failure("Discord voice session timed out; rejoin the call (4009)"));
        assert!(!permanent_failure("Discord voice connection closed; rejoin the call"));
        assert!(explain_failure("Required DAVE version 1 encryption was not negotiated").contains("end-to-end"));
        assert_eq!(explain_failure("Voice UDP send failed"), "Voice UDP send failed");
    }

    #[test]
    fn prefs_survive_missing_fields_and_map_to_gains() {
        let p: VoicePrefs = serde_json::from_str(r#"{"output_volume": 150}"#).unwrap();
        assert!(p.voice_isolation && p.input_device.is_none() && p.sounds);
        let a = p.audio();
        assert_eq!((a.input_volume, a.output_volume), (1.0, 1.5));
        // Echo Cancellation: on with Voice Isolation (the default), off in Studio, and
        // Custom's own switch.
        assert!(a.echo_cancellation);
        let studio = VoicePrefs { voice_isolation: false, ..p.clone() };
        assert!(!studio.audio().echo_cancellation);
        let custom = VoicePrefs { custom_profile: true, voice_isolation: false, echo_cancellation: true, ..p };
        assert!(custom.audio().echo_cancellation);
    }

    #[test]
    fn the_default_device_row_names_the_device_like_discord() {
        let mut ui = VoiceUi { prefs: VoicePrefs::default(), devices: None, listed_at: None, listing: None, mic_test: None, meter: -100.0, test_deafened: false, menu: None, menu_drawn: 0, hide_own_video_alert: None };
        let word = system_default_name();
        assert_eq!(ui.device_subtitle(true), word);
        let mic = voice::AudioDevice { id: "mic".into(), name: "Микрофон (HK2)".into() };
        ui.devices = Some(voice::AudioDevices { inputs: vec![mic], outputs: vec![], default_input: Some("Микрофон (HK2)".into()), default_output: None });
        // Discord names the device only on Windows.
        let expected = if cfg!(windows) { format!("{word} (Микрофон (HK2))") } else { word.to_string() };
        assert_eq!(ui.device_subtitle(true), expected);
        assert_eq!(ui.device_subtitle(false), word);
        assert_eq!(ui.default_device_name(true), Some("Микрофон (HK2)"));
        // A chosen device is named as it is.
        ui.prefs.input_device = Some("mic".into());
        assert_eq!(ui.device_subtitle(true), "Микрофон (HK2)");
    }

    #[test]
    fn automatic_sensitivity_keeps_a_level_set_by_hand() {
        // Out of the box (or never moved): automatic, while noise suppression is on.
        let p = VoicePrefs::default();
        assert!(p.auto_sensitivity_on() && p.audio().automatic_sensitivity && p.meter_mark() == -100.0);
        assert!(!VoicePrefs { voice_isolation: false, ..p.clone() }.auto_sensitivity_on());
        // A level set before the switch existed stays in charge.
        let moved: VoicePrefs = serde_json::from_str(r#"{"input_sensitivity": -40.0}"#).unwrap();
        assert!(!moved.auto_sensitivity() && moved.meter_mark() == -40.0);
        // Moving the slider turns it off, even back at the default level.
        let mut p = p;
        p.set_input_sensitivity(voice::SPEAKING_THRESHOLD_DB);
        assert!(!p.auto_sensitivity() && p.automatic_sensitivity == Some(false));
    }

    #[test]
    fn same_guild_switch_reuses_voice_server() {
        let mut s = VoiceSession {
            guild: Some(Id(1)),
            channel: Id(10),
            gen: 1,
            joined_at: Instant::now(),
            attempt: 0,
            rejoin: None,
            leave_pending: false,
            up_since: None,
            session_id: Some("sid".into()),
            server: Some(("tok".into(), "us-east.discord.media".into())),
            started: true,
            connected: true,
            dropped: false,
            ping: None,
            speaking: HashSet::new(),
            pings: VecDeque::new(),
            stats_open: false,
            connected_at: None,
            phase: "",
            gateway_session: None,
            bitrate_sent: None,
        };
        assert_eq!(reusable_server(Some(&s), Some(Id(1))), s.server);
        assert_eq!(reusable_server(Some(&s), Some(Id(2))), None);
        assert_eq!(reusable_server(Some(&s), None), None);
        s.rejoin = Some(Rejoin { due: Instant::now(), left_at: None, departed: false, why: String::new() });
        assert_eq!(reusable_server(Some(&s), Some(Id(1))), None);
    }

    #[test]
    fn mini_window_members_puts_me_first_and_filters_speaking() {
        let users = [Id(2), Id(1), Id(3)];
        let speaking = HashSet::from([3u64]);
        assert_eq!(select_mini_members(Some(Id(1)), &users, &speaking, false), vec![Id(1), Id(2), Id(3)]);
        assert_eq!(select_mini_members(Some(Id(1)), &users, &speaking, true), vec![Id(3)]);
        assert_eq!(select_mini_members(None, &users, &speaking, true), vec![Id(3)]);
    }
}
