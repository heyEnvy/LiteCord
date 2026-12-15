//! Settings → Developer → LiteCord: LiteCord's own switches (once the
//! Experimental tab). Spam Warnings and Detect Running Games start on; the
//! rest start off. Cameras on macOS shows on macOS only.

use crate::app::LiteCord;
use crate::style::Theme;
use eframe::egui::{self, Ui};

impl LiteCord {
    pub(super) fn litecord_switches(&mut self, ui: &mut Ui, t: &Theme) {
        let ex = self.prefs.experiments.clone();
        let mut changed = false;

        let desc = "Warns you when what you're doing looks like spam or a bot to Discord: sending messages very fast, the same text over and over, lots of friend requests, new DMs or server joins in a short time, heavy use of Discord's API, or Discord answering \"too many requests\". Discord suspends accounts for these patterns. Nothing is sent anywhere; LiteCord only watches its own requests.";
        if let Some(v) = super::settings::toggle_row(ui, t, "Spam Warnings", desc, ex.spam_warnings) {
            self.prefs.experiments.spam_warnings = v;
            changed = true;
        }

        let desc = "Tells Discord which emoji you send and react with, so Frequently Used is the same in LiteCord and in Discord's apps (LiteCord always reads Discord's list; this also writes to it). Sent half a minute after your last emoji, the way Discord's app sends it.";
        if let Some(v) = super::settings::toggle_row(ui, t, "Sync Frequently Used emoji", desc, ex.emoji_sync) {
            self.prefs.experiments.emoji_sync = v;
            changed = true;
        }

        if cfg!(target_os = "macos") {
            let desc = "Lets LiteCord use your Mac's cameras: built-in, USB and Continuity Camera (your iPhone). Pick one in Voice & Video → Camera, then turn it on in a call with the camera button. New and not yet tried on a real Mac, so it may not work. macOS asks for camera access the first time.";
            if let Some(v) = super::settings::toggle_row(ui, t, "Cameras on macOS", desc, ex.macos_cameras) {
                self.prefs.experiments.macos_cameras = v;
                self.forget_camera_devices();
                changed = true;
            }
        }

        let desc = "Shows the game you're playing as your activity, as Discord's desktop app does: the programs running on this computer are matched against Discord's list of detectable games and the games you add in Settings → Registered Games. Discord web can't see running programs, so only Discord's desktop app shows a detected game. Once a day LiteCord downloads Discord's list from Discord's CDN, the same file Discord's apps use. Nothing runs and nothing is downloaded while this is off.";
        if let Some(v) = super::settings::toggle_row(ui, t, "Detect Running Games", desc, ex.game_detection) {
            self.prefs.experiments.game_detection = v;
            changed = true;
        }

        let desc = "Records every request LiteCord sends (to Discord's API, Spotify, and for pictures and media) and lists them live in a window you can keep open while you use LiteCord, with how many went out in the last minute. Kept in memory only, never saved, and forgotten when switched off.";
        if let Some(v) = super::settings::toggle_row(ui, t, "Request Log", desc, ex.request_log) {
            self.prefs.experiments.request_log = v;
            self.request_log.open = v;
            changed = true;
        }
        if self.prefs.experiments.request_log {
            let label = if self.request_log.open { "Close Request Log" } else { "Open Request Log" };
            if super::settings::secondary_button(ui, t, crate::i18n::tr(label)).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                self.request_log.open = !self.request_log.open;
            }
        }
        if changed {
            self.save_prefs();
        }
    }
}
