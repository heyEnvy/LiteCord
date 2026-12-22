//! Two chats side by side: "Open in Split View" (a channel's, DM's or chat
//! tab's menu) keeps that chat open to the right of the open one, whichever
//! server or DM the left side goes to. A thread opened beside its channel
//! takes the same place until it's closed. The right side is drawn by
//! `LiteCord::voice_chat_panel`.

use crate::app::LiteCord;
use crate::store::Store;
use discord::model::Id;
use eframe::egui::{self, pos2, Order, Rect, Ui};

/// The narrowest either chat gets in split view: room for most names, their
/// tag and the time on one line.
pub const CHAT_MIN: f32 = 400.0;

#[derive(Default)]
pub struct SplitView {
    /// The chat opened in split view (kept in nav.json), whether or not
    /// there's room for it now.
    pub chat: Option<Id>,
    /// What the right side shows this frame: a thread or `chat`.
    pub shown: Option<Id>,
    /// Where it was last drawn.
    pub rect: Option<Rect>,
    /// The right side was used last (clicked, or its message box focused):
    /// typing, Page Up and mentions go there.
    pub active: bool,
    /// The window has room for `chat` beside the open one.
    pub fits: bool,
    /// The server (or None, a DM) of the message list being drawn, which may
    /// not be the open one.
    pub drawing: std::cell::Cell<Option<Option<Id>>>,
}

impl SplitView {
    /// The chats on screen: `left`, and what shows beside it.
    pub fn on_screen(&self, left: Option<Id>) -> impl Iterator<Item = Id> {
        [left, self.shown].into_iter().flatten()
    }
}

/// What the right side shows beside `left`: a thread of either chat over the
/// split chat, and never the left chat a second time.
fn right_side(store: &Store, left: Option<Id>, thread: Option<Id>, split: Option<Id>, fits: bool) -> Option<Id> {
    let split = split.filter(|s| fits && store.can_split(*s));
    let parent = |t: &Id| store.channels.get(t).and_then(|c| c.parent_id);
    thread
        .filter(|t| parent(t).is_some_and(|p| Some(p) == left || Some(p) == split))
        .or(split)
        .filter(|c| Some(*c) != left)
}

impl LiteCord {
    /// Works out the right side for this frame, `width` being what both
    /// chats share; `covered`: search or a new thread has its place.
    pub(super) fn place_split(&mut self, covered: bool, guild_page: bool, width: f32) {
        self.split.fits = width >= 2.0 * CHAT_MIN;
        let thread = self.thread_panel.filter(|_| !guild_page);
        let now = right_side(&self.store, self.current_channel, thread, self.split.chat, self.split.fits).filter(|_| !covered);
        if std::mem::replace(&mut self.split.shown, now) == now {
            return;
        }
        match now {
            Some(c) => {
                self.chat_shown(c);
                self.subscribe_split();
            }
            None => self.split.active = false,
        }
    }

    /// Discord only sends a server's messages and typing one by one while
    /// it's subscribed to, and the right side's may not be the open one.
    pub(crate) fn subscribe_split(&self) {
        if let Some(guild) = self.split.shown.and_then(|c| self.store.channels.get(&c)).and_then(|c| c.guild_id) {
            self.backend.send(crate::backend::Command::SubscribeGuild(guild));
        }
    }

    /// The menu row for `ch` (label, enabled), if its chat can go there.
    pub(super) fn split_row(&self, ch: Id) -> Option<(&'static str, bool)> {
        if self.split.chat == Some(ch) {
            return Some(("Close Split View", true));
        }
        self.store.can_split(ch).then(|| ("Open in Split View", self.current_channel != Some(ch)))
    }

    pub(super) fn toggle_split(&mut self, ch: Id) {
        if self.split.chat == Some(ch) {
            self.set_split(None);
            return;
        }
        self.set_split(Some(ch));
        // (Search and an open thread have its place.)
        self.search = None;
        self.set_thread(None);
        self.split.active = true;
        if !self.split.fits {
            self.toast(crate::i18n::tr("Make the window wider to see both chats."), false);
        }
    }

    /// The right side's ×: a thread goes back to the split chat under it.
    pub(super) fn close_right_side(&mut self, shown: Id) {
        let thread = self.thread_panel == Some(shown);
        if thread {
            self.set_thread(None);
        }
        if !thread || self.split.chat == Some(shown) {
            self.set_split(None);
        }
    }

    pub(crate) fn set_split(&mut self, chat: Option<Id>) {
        if let Some(old) = std::mem::replace(&mut self.split.chat, chat) {
            self.chat_closed(old);
        }
        self.nav_dirty.set(Some(std::time::Instant::now()));
    }

    /// The thread beside its channel (None: closed).
    pub(crate) fn set_thread(&mut self, thread: Option<Id>) {
        if let Some(old) = std::mem::replace(&mut self.thread_panel, thread) {
            self.chat_closed(old);
        }
    }

    /// Whether a thread of `parent` opens over the split chat, which is its
    /// channel, leaving the left side as it is.
    pub(super) fn thread_over_split(&self, parent: Id) -> bool {
        self.split.fits && self.split.chat == Some(parent) && self.current_channel != Some(parent)
    }

    /// Whether `ch`'s chat is on screen, on either side.
    pub(crate) fn chat_open(&self, ch: Id) -> bool {
        self.split.on_screen(self.current_channel).any(|c| c == ch)
    }

    /// The chat used last: what's typed with nothing focused goes there.
    pub(crate) fn active_chat(&self) -> Option<Id> {
        self.split.shown.filter(|_| self.split.active || self.current_channel.is_none()).or(self.current_channel)
    }

    /// Called as each side is drawn: a press on it makes it the one in use
    /// (not one on a menu or popout over it).
    pub(super) fn note_side_press(&mut self, ui: &Ui, right: bool) {
        let pressed = ui.input(|i| i.pointer.any_pressed().then(|| i.pointer.interact_pos()).flatten());
        if let Some(p) = pressed.filter(|p| ui.max_rect().contains(*p)) {
            if ui.ctx().layer_id_at(p).is_none_or(|l| l.order == Order::Background) {
                self.split.active = right;
            }
        }
    }

    /// The chat files dragged over the window go to: the one under the mouse.
    pub(crate) fn drop_chat(&self, ctx: &egui::Context) -> Option<Id> {
        let Some(right) = self.split.shown else { return self.current_channel };
        // (The window hears nothing of the mouse during a drag: Windows says
        // where it is; elsewhere it's the chat used last.)
        let ppp = ctx.pixels_per_point();
        let mouse = crate::tray::cursor_in_window(self.hwnd).map(|(x, y)| pos2(x as f32 / ppp, y as f32 / ppp));
        match (mouse.or_else(|| ctx.input(|i| i.pointer.latest_pos())), self.split.rect) {
            (Some(p), Some(r)) if r.contains(p) => Some(right),
            (Some(_), Some(_)) => self.current_channel,
            _ => self.active_chat(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// Server 10 (text 11, forum 12, voice 13, thread 14 of 11), server 20
    /// (text 21, thread 24 of 21) and DM 30.
    fn store() -> Store {
        let mut s = Store::default();
        s.me = Some(discord::model::User { id: Id(1), ..Default::default() });
        for (g, channels) in [
            ("10", json!([{ "id": "11", "type": 0, "name": "a" }, { "id": "12", "type": 15, "name": "f" }, { "id": "13", "type": 2, "name": "v" }])),
            ("20", json!([{ "id": "21", "type": 0, "name": "b" }])),
        ] {
            let everyone = json!([{ "id": g, "name": "@everyone", "permissions": "1024" }]);
            let id = s.upsert_guild(&json!({ "id": g, "name": g, "roles": everyone, "channels": channels })).unwrap();
            s.my_roles.insert(id, vec![]);
        }
        s.upsert_channel(&json!({ "id": "14", "type": 11, "name": "t", "guild_id": "10", "parent_id": "11" }));
        s.upsert_channel(&json!({ "id": "24", "type": 11, "name": "t", "guild_id": "20", "parent_id": "21" }));
        s.upsert_channel(&json!({ "id": "30", "type": 1, "recipients": [{ "id": "2", "username": "u" }] }));
        s
    }

    #[test]
    fn the_right_side_is_a_thread_over_the_split_chat_and_never_the_left_one() {
        let s = store();
        let right = |left: u64, thread: Option<u64>, split: Option<u64>| right_side(&s, Some(Id(left)), thread.map(Id), split.map(Id), true).map(|c| c.0);
        assert_eq!(right(11, None, None), None);
        assert_eq!(right(11, None, Some(30)), Some(30));
        // Another server's channel, and with the left side on no chat at all.
        assert_eq!(right(11, None, Some(21)), Some(21));
        assert_eq!(right_side(&s, None, None, Some(Id(30)), true), Some(Id(30)));
        // A thread of the left chat, or of the split one, goes over it.
        assert_eq!(right(11, Some(14), Some(30)), Some(14));
        assert_eq!(right(11, Some(24), Some(21)), Some(24));
        // One left behind (its channel isn't open) doesn't.
        assert_eq!(right(21, Some(14), Some(30)), Some(30));
        // The left chat never shows twice.
        assert_eq!(right(30, None, Some(30)), None);
        assert_eq!(right(24, Some(24), Some(21)), None);
    }

    #[test]
    fn too_narrow_a_window_shows_threads_but_no_split_chat() {
        let s = store();
        let right = |thread: Option<Id>| right_side(&s, Some(Id(11)), thread, Some(Id(21)), false);
        assert_eq!(right(None), None);
        assert_eq!(right(Some(Id(24))), None);
        assert_eq!(right(Some(Id(14))), Some(Id(14)));
    }

    /// Being on screen is what marks a chat read (`auto_ack`): one hidden by
    /// a narrow window, or by a thread over it, stays unread.
    #[test]
    fn both_chats_on_screen_are_read_and_a_hidden_one_is_not() {
        let read = |thread: Option<Id>, fits: bool| -> Vec<u64> {
            let mut s = store();
            for (channel, message) in [("11", "100"), ("14", "150"), ("30", "200")] {
                s.channels.get_mut(&Id(channel.parse().unwrap())).unwrap().last_message_id = Some(Id(message.parse().unwrap()));
                s.read_states.entry(Id(channel.parse().unwrap())).or_default().last_read = Some(Id(1));
            }
            let split = SplitView { chat: Some(Id(30)), shown: right_side(&s, Some(Id(11)), thread, Some(Id(30)), fits), ..Default::default() };
            for c in split.on_screen(Some(Id(11))) {
                assert!(s.mark_read(c).is_some());
            }
            [11, 30].into_iter().filter(|c| !s.is_unread(Id(*c))).collect()
        };
        assert_eq!(read(None, true), [11, 30]);
        assert_eq!(read(None, false), [11]);
        assert_eq!(read(Some(Id(14)), true), [11]);
    }

    #[test]
    fn only_chats_you_can_read_split_and_lost_ones_go() {
        let mut s = store();
        let shown = |s: &Store| right_side(s, Some(Id(30)), None, Some(Id(21)), true);
        assert!([11, 21, 14, 30].iter().all(|c| s.can_split(Id(*c))));
        // A forum, a voice channel, one that isn't there.
        assert!([12, 13, 99].iter().all(|c| !s.can_split(Id(*c))));
        assert_eq!(shown(&s), Some(Id(21)));
        // Access lost, and given back.
        let access = |deny: &str| json!({ "id": "21", "type": 0, "name": "b", "guild_id": "20", "permission_overwrites": [{ "id": "20", "type": 0, "allow": "0", "deny": deny }] });
        s.upsert_channel(&access("1024"));
        assert_eq!(shown(&s), None);
        s.upsert_channel(&access("0"));
        assert_eq!(shown(&s), Some(Id(21)));
        // One not known yet (the cached start) only waits.
        assert_eq!(right_side(&s, Some(Id(30)), None, Some(Id(99)), true), None);
        s.remove_guild(Id(20));
        assert_eq!(shown(&s), None);
    }
}
