//! The call view: what the main area shows for a voice channel. In the call,
//! a grid of participant tiles (avatar on the person's profile colour or
//! banner, a green ring while they talk) over a control bar; otherwise who's
//! there and a Join button. Discord's layout, with calmer colours, rounder
//! tiles and no Activities.

use super::{paint_avatar, paint_cover, paint_text_emoji, HEADER};
use crate::app::LiteCord;
use crate::golive::Full;
use crate::style::{bold_font, icon, icon_font, overlay, rgb, rgba, Theme};
use crate::voice_call::{HANG_UP, VOICE_GREEN};
use discord::model::{permissions, Id, User};
use std::rc::Rc;
use eframe::egui::{self, pos2, vec2, Align2, Color32, CursorIcon, FontId, Order, Rect, Rounding, Sense, Stroke, Ui, Vec2};

const MIC_OFF: &str = "\u{F781}";
const SPEAKER_OFF: &str = "\u{E74F}";
const ADD_PERSON: &str = "\u{E8FA}";
/// Tiles never get wider than this (one person shouldn't fill a 4K screen).
const MAX_TILE_W: f32 = 880.0;
/// Below this the grid scrolls instead of shrinking further.
const MIN_TILE_W: f32 = 200.0;
/// The same in a row lower than such a tile: still an avatar wide.
const MIN_LOW_TILE_W: f32 = 72.0;
const TILE_GAP: f32 = 12.0;
/// Tile colours for people without a profile colour: deep, calm tones that
/// keep white text readable (picked by user ID, so they stay put).
const TILE_COLORS: [u32; 8] = [0x3d4f9f, 0x2e7470, 0x6d3f86, 0x8a5130, 0x2f6497, 0x5d6e2e, 0x96405f, 0x4b5470];

/// Who a tile shows. A live person's own tile and their stream's share it.
struct Person {
    user: Option<User>,
    name: String,
    color: Color32,
    banner: Option<String>,
}

/// One person in the call (or their stream), as a tile shows them.
struct Tile {
    id: Id,
    person: Rc<Person>,
    muted: bool,
    deafened: bool,
    /// Muted / deafened by a moderator.
    server: bool,
    speaking: bool,
    /// Their stream's tile, not their own: a LIVE badge, and "Watch Stream" on others'.
    screen: bool,
    /// Discord's preview thumbnail URL for a live stream.
    stream_preview: Option<String>,
    /// The tile's live picture: a camera, or a stream.
    preview: Option<egui::TextureHandle>,
    /// This is you.
    me: bool,
    /// Being rung (DM calls): Discord's dimmed tile with a pulsing outline.
    ringing: bool,
    /// Someone's stream you don't watch, while you watch another: Discord's
    /// "Start watching multiple streams" beside Watch Stream.
    beside: bool,
    /// A stream you watch, playing in this tile: whether it's muted for you
    /// (its Options and Mute buttons).
    stream_muted: Option<bool>,
}

/// What a stream tile's own buttons asked for.
enum TileAct {
    Beside,
    Mute,
}

/// A person's tile, followed by their stream's own while they're live, as in Discord.
fn tiles_of(person: Tile, live: bool) -> impl Iterator<Item = Tile> {
    let stream = live.then(|| Tile {
        id: person.id,
        person: Rc::clone(&person.person),
        muted: false,
        deafened: false,
        server: false,
        speaking: false,
        screen: true,
        stream_preview: None,
        preview: None,
        me: person.me,
        ringing: person.ringing,
        beside: false,
        stream_muted: None,
    });
    std::iter::once(person).chain(stream)
}

/// What clicking a tile does.
#[derive(Debug, PartialEq)]
enum TileClick {
    /// A stream you watch goes onto the stage.
    Stage,
    Watch,
    Camera,
    Profile,
    Nothing,
}

fn tile_click(screen: bool, watched: bool, me: bool, picture: bool) -> TileClick {
    match screen {
        true if watched => TileClick::Stage,
        true if !me => TileClick::Watch,
        true => TileClick::Nothing,
        false if picture => TileClick::Camera,
        false => TileClick::Profile,
    }
}

/// "12:34" or "1:02:03".
fn elapsed(d: std::time::Duration) -> String {
    let s = d.as_secs();
    if s >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
    } else {
        format!("{}:{:02}", s / 60, s % 60)
    }
}

/// Columns and tile size that make `n` 16:9 tiles as big as possible in `area`.
fn tile_grid(n: usize, area: Vec2, gap: f32) -> (usize, Vec2) {
    let mut best = (1, Vec2::ZERO);
    for cols in 1..=n.max(1) {
        let rows = n.max(1).div_ceil(cols);
        let w = (area.x - gap * (cols - 1) as f32) / cols as f32;
        let h = (area.y - gap * (rows - 1) as f32) / rows as f32;
        if w <= 0.0 || h <= 0.0 {
            continue;
        }
        let size = if w / h > 16.0 / 9.0 { vec2(h * 16.0 / 9.0, h) } else { vec2(w, w * 9.0 / 16.0) };
        if size.x > best.1.x {
            best = (cols, size);
        }
    }
    let scale = (MAX_TILE_W / best.1.x.max(1.0)).min(1.0);
    (best.0, best.1 * scale)
}

/// The narrowest a tile gets before the grid scrolls: in an area lower than a
/// usual tile (the row under a stream in a small window) they shrink further,
/// so that everyone fits.
fn min_tile_w(area_h: f32) -> f32 {
    if area_h < MIN_TILE_W * 9.0 / 16.0 {
        MIN_LOW_TILE_W.min(area_h * 16.0 / 9.0)
    } else {
        MIN_TILE_W
    }
}

/// Where tile `i` of `n` starts, from the middle of the area: every row is
/// centred, also one with fewer tiles than `cols`.
fn tile_x(i: usize, n: usize, cols: usize, w: f32) -> f32 {
    let (row, col) = (i / cols, i % cols);
    let in_row = (n - row * cols).min(cols);
    let row_w = in_row as f32 * w + (in_row - 1) as f32 * TILE_GAP;
    col as f32 * (w + TILE_GAP) - row_w / 2.0
}

/// A rounded rectangle with a vertical gradient: a fan mesh over the rounded
/// outline (the tile's 1px edge stroke smooths the mesh's unfeathered rim).
fn gradient_rrect(p: &egui::Painter, rect: Rect, r: f32, top: Color32, bottom: Color32) {
    let r = r.min(rect.width() / 2.0).min(rect.height() / 2.0);
    let at = |y: f32| top.lerp_to_gamma(bottom, ((y - rect.top()) / rect.height().max(1.0)).clamp(0.0, 1.0));
    let mut mesh = egui::Mesh::default();
    mesh.colored_vertex(rect.center(), at(rect.center().y));
    // Corners clockwise from bottom-right (screen y points down).
    let corners = [
        (pos2(rect.right() - r, rect.bottom() - r), 0.0_f32),
        (pos2(rect.left() + r, rect.bottom() - r), 90.0),
        (pos2(rect.left() + r, rect.top() + r), 180.0),
        (pos2(rect.right() - r, rect.top() + r), 270.0),
    ];
    const STEPS: usize = 8;
    for (c, start) in corners {
        for i in 0..=STEPS {
            let a = (start + 90.0 * i as f32 / STEPS as f32).to_radians();
            let pt = pos2(c.x + r * a.cos(), c.y + r * a.sin());
            mesh.colored_vertex(pt, at(pt.y));
        }
    }
    let n = mesh.vertices.len() as u32;
    for i in 1..n - 1 {
        mesh.add_triangle(0, i, i + 1);
    }
    mesh.add_triangle(0, n - 1, 1);
    p.add(egui::Shape::mesh(mesh));
}

/// A rounded button face: fill, hover state and an icon. Returns the response.
fn round_button(ui: &mut Ui, rect: Rect, id: egui::Id, fill: Color32, hover: Color32, glyph: &str, size: f32, color: Color32, tip: &str) -> egui::Response {
    let tip = crate::i18n::tr(tip);
    let resp = ui.interact(rect, id, Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
    ui.painter().rect_filled(rect, 12.0, if resp.hovered() { hover } else { fill });
    ui.painter().text(rect.center(), Align2::CENTER_CENTER, glyph, icon_font(size), color);
    resp.on_hover_text(tip)
}

impl LiteCord {
    /// A server voice channel is selected: the main area shows its call view.
    pub fn showing_call_view(&self) -> bool {
        self.current_guild.is_some() && self.current_channel.and_then(|c| self.store.channels.get(&c)).is_some_and(|c| discord::model::channel_kind::is_voice(c.kind))
    }

    /// The main area for a voice channel (see the module docs).
    pub fn call_view_ui(&mut self, ui: &mut Ui) {
        let t = self.theme.clone();
        let Some(channel) = self.current_channel else { return };
        let full = ui.max_rect();
        ui.painter().rect_filled(full, 0.0, t.bg_tertiary);
        let gid = self.store.channels.get(&channel).and_then(|c| c.guild_id);
        let name = self.store.channels.get(&channel).and_then(|c| c.name.clone()).unwrap_or_default();
        let in_call = self.voice.as_ref().is_some_and(|v| v.channel == channel);
        let can_invite = gid.is_some_and(|g| self.store.has_perm(g, permissions::CREATE_INSTANT_INVITE));
        let mut invite = false;

        // Header: channel, call timer (or the stream you watch: who, what
        // they're doing, viewers, quality), voice chat, invite.
        let header = Rect::from_min_size(full.min, vec2(full.width(), HEADER));
        let cy = header.center().y;
        let p = ui.painter_at(header);
        p.text(pos2(header.left() + 24.0, cy), Align2::CENTER_CENTER, icon::SPEAK, icon_font(18.0), t.interactive_normal);
        let title = paint_text_emoji(ui, &p, pos2(header.left() + 42.0, cy), &name, bold_font(16.0), t.header_primary);
        let watching = self.focused_watch().filter(|w| w.channel == channel).map(|w| (w.streamer, w.viewers.clone()));
        let mut right = header.right() - 12.0;
        let mut header_button = |ui: &mut Ui, id: &str, glyph: &str, on: bool, tip: &str| -> bool {
            let b = Rect::from_center_size(pos2(right - 17.0, cy), vec2(34.0, 34.0));
            right -= 40.0;
            let r = ui.interact(b, egui::Id::new(id), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
            if r.hovered() || on {
                ui.painter().rect_filled(b, 8.0, t.bg_hover);
            }
            ui.painter().text(b.center(), Align2::CENTER_CENTER, glyph, icon_font(18.0), if r.hovered() || on { t.header_primary } else { t.interactive_normal });
            r.on_hover_text(crate::i18n::tr(tip)).clicked()
        };
        if can_invite {
            invite |= header_button(ui, "call_header_invite", ADD_PERSON, false, "Invite to Voice");
        }
        let chat_on = self.golive_ui.chat_open;
        if header_button(ui, "call_header_chat", crate::style::icon::MESSAGE, chat_on, if chat_on { "Hide Chat" } else { "Show Chat" }) {
            self.golive_ui.chat_open = !chat_on;
        }
        if let Some((streamer, viewers)) = &watching {
            self.paint_watching_header(ui, &p, &t, channel, gid, *streamer, viewers, title.right(), right, cy, true);
        } else if in_call {
            let (text, color) = match self.voice.as_ref().and_then(|v| v.connected_at) {
                Some(at) => (elapsed(at.elapsed()), VOICE_GREEN),
                None => (
                    match self.voice.as_ref().map(|v| v.phase) {
                        Some("securing") => crate::i18n::tr("Securing…").to_string(),
                        Some("discovering") => crate::i18n::tr("Connecting (network)…").to_string(),
                        _ => crate::i18n::tr("Connecting…").to_string(),
                    },
                    t.text_muted,
                ),
            };
            p.circle_filled(pos2(title.right() + 12.0, cy), 2.0, t.text_muted);
            p.text(pos2(title.right() + 22.0, cy), Align2::LEFT_CENTER, text, FontId::proportional(13.0), color);
        }
        ui.painter().hline(header.x_range(), header.bottom() - 0.5, Stroke::new(1.0_f32, t.border_subtle));

        let bar_h: f32 = if in_call { 88.0 } else { 0.0 };
        // The voice channel's text chat, on the right.
        let chat_w = if self.golive_ui.chat_open { (full.width() * 0.34).clamp(300.0, 420.0) } else { 0.0 };
        let main_right = full.right() - chat_w;
        let body = Rect::from_min_max(pos2(full.left() + 16.0, header.bottom() + 16.0), pos2(main_right - 16.0, full.bottom() - bar_h.max(16.0)));
        if in_call {
            let mut tiles_area = if watching.is_some() { self.watching_stage(ui, &t, body) } else { body };
            // No stream on the stage: a focused camera can have it.
            if tiles_area == body {
                tiles_area = self.camera_stage(ui, body);
            }
            // A stream on the stage can have the whole area (no tile strip).
            let strip_hidden = watching.is_some() && self.participants_hidden();
            if !strip_hidden {
                invite |= self.call_tiles(ui, &t, tiles_area, channel, gid, can_invite && watching.is_none());
            }
            // Full screen draws these itself (one set of the same buttons at a time).
            if !self.call_covered() {
                self.call_controls(ui, &t, Rect::from_min_max(pos2(full.left(), full.bottom() - bar_h), pos2(main_right, full.bottom())), can_invite);
            }
            if chat_w == 0.0 {
                let area = Rect::from_min_max(pos2(full.left() + 16.0, body.top()), pos2(main_right - 16.0, full.bottom() - bar_h - 8.0));
                if self.message_previews_ui(ui, area, channel) {
                    self.golive_ui.chat_open = true;
                }
            }
        } else {
            self.call_lobby(ui, &t, body, channel, &name);
        }
        if chat_w > 0.0 {
            let panel = Rect::from_min_max(pos2(main_right, header.bottom()), full.max);
            ui.painter().vline(panel.left(), panel.y_range(), Stroke::new(1.0_f32, t.border_subtle));
            let mut child = ui.new_child(egui::UiBuilder::new().max_rect(panel).layout(egui::Layout::top_down(egui::Align::Min)));
            if self.voice_chat_panel(&mut child, channel) {
                self.golive_ui.chat_open = false;
            }
        }
        if invite {
            self.open_invite(channel);
        }
    }

    /// Streamer name, activity, viewer faces, quality badge and LIVE pill for a watched stream.
    #[allow(clippy::too_many_arguments)]
    fn paint_watching_header(&self, ui: &mut Ui, p: &egui::Painter, t: &Theme, channel: Id, gid: Option<Id>, streamer: Id, viewers: &[Id], left_start: f32, right_start: f32, cy: f32, show_chevron: bool) {
        let mut right = right_start;
        let stats = self.watching_stats();
        // LIVE, then the quality ("1440p 60FPS").
        let pg = p.layout_no_wrap(crate::i18n::tr("LIVE").into(), bold_font(11.0), Color32::WHITE);
        let live = Rect::from_min_max(pos2(right - pg.size().x - 12.0, cy - 10.0), pos2(right - 2.0, cy + 10.0));
        p.rect_filled(live, Rounding { nw: 0.0, sw: 0.0, ne: 6.0, se: 6.0 }, crate::golive::LIVE_RED);
        p.galley(live.center() - pg.size() / 2.0, pg, Color32::WHITE);
        right = live.left();
        if let Some(q) = crate::app::LiteCord::quality_label(&stats) {
            let qg = p.layout_no_wrap(format!("{}  {q}", crate::golive::SCREEN), icon_font(12.0), Color32::WHITE);
            let badge = Rect::from_min_max(pos2(right - qg.size().x - 14.0, cy - 10.0), pos2(right, cy + 10.0));
            p.rect_filled(badge, Rounding { nw: 6.0, sw: 6.0, ne: 0.0, se: 0.0 }, Color32::from_black_alpha(170));
            p.galley(pos2(badge.left() + 7.0, cy - qg.size().y / 2.0), qg, Color32::WHITE);
            let tip = if crate::golive::quality_tier(stats.width, stats.height) > 720 || crate::golive::quality_fps(stats.fps) > 30 { "Nitro streaming quality" } else { "Streaming quality" };
            ui.interact(badge, egui::Id::new("call_quality_badge"), Sense::hover()).on_hover_text(crate::i18n::tr(tip));
            right = badge.left();
        }
        // Viewers: up to four faces, then "+N".
        if !viewers.is_empty() {
            right -= 10.0;
            let extra = viewers.len().saturating_sub(4);
            if extra > 0 {
                let g = p.layout_no_wrap(format!("+{extra}"), bold_font(12.0), t.header_primary);
                let r = Rect::from_center_size(pos2(right - 13.0, cy), vec2(26.0, 22.0));
                p.rect_filled(r, 11.0, overlay(0.2));
                p.galley(r.center() - g.size() / 2.0, g, t.header_primary);
                right = r.left() + 6.0;
            }
            let names: Vec<String> = viewers.iter().filter_map(|v| self.store.users.get(v).map(|u| u.display_name().to_string())).collect();
            let first = right;
            for v in viewers.iter().take(4).rev() {
                let user = self.store.users.get(v);
                let av = Rect::from_center_size(pos2(right - 11.0, cy), vec2(22.0, 22.0));
                super::avatar_fill(p, av, 1.5, t.bg_tertiary);
                paint_avatar(ui, av, user.map(|u| u.avatar_or_default(48)), user.map_or("?", |u| u.display_name()));
                right -= 16.0;
            }
            let spectators = Rect::from_min_max(pos2(right, cy - 12.0), pos2(first, cy + 12.0));
            ui.interact(spectators, egui::Id::new("call_spectators"), Sense::hover()).on_hover_text(crate::i18n::trf("Watching: {names}", &[("names", &names.join(", "))]));
        }
        let mut x = left_start;
        if show_chevron {
            p.text(pos2(x + 12.0, cy), Align2::CENTER_CENTER, crate::style::icon::CHEVRON, icon_font(10.0), t.text_muted);
            x += 24.0;
        }
        let left_clip = ui.painter_at(Rect::from_min_max(pos2(x, cy - 16.0), pos2((right - 8.0).max(x), cy + 16.0)));
        let user = self.store.users.get(&streamer).cloned();
        let av = Rect::from_center_size(pos2(x + 11.0, cy), vec2(22.0, 22.0));
        paint_avatar(ui, av, user.as_ref().map(|u| u.avatar_or_default(48)), user.as_ref().map_or("?", |u| u.display_name()));
        x = av.right() + 8.0;
        let nick = self.store.nick_in(gid, Some(channel), streamer);
        let shown = nick.or_else(|| user.as_ref().map(|u| u.display_name().to_string())).unwrap_or_default();
        let handle = user.as_ref().map(|u| format!(" (@{})", u.username)).unwrap_or_default();
        let r = paint_text_emoji(ui, &left_clip, pos2(x, cy), &format!("{shown}{handle}"), bold_font(14.5), t.header_primary);
        x = r.right();
        if let Some((verb, what, _, _)) = self.stream_activity(streamer) {
            left_clip.text(pos2(x + 6.0, cy), Align2::LEFT_CENTER, format!("{verb} {what}"), FontId::proportional(14.0), t.text_muted);
        }
    }

    /// Everyone in `channel` (you first when you're in it, even before the gateway confirms).
    fn call_tile_data(&self, channel: Id, gid: Option<Id>) -> Vec<Tile> {
        let me = self.store.me_id();
        let in_call = self.voice.as_ref().is_some_and(|v| v.channel == channel);
        let mut ids = self.store.voice.get(&channel).cloned().unwrap_or_default();
        if let Some(me) = me {
            if in_call {
                ids.retain(|u| *u != me);
                ids.insert(0, me);
            }
        }
        // A DM call's people being rung have a tile too, as in Discord (and
        // people who are neither there nor rung have none).
        let ringing: Vec<Id> = match gid {
            None => self.calls.get(&channel).map(|c| c.ringing.iter().filter(|u| !ids.contains(u)).copied().collect()).unwrap_or_default(),
            Some(_) => Vec::new(),
        };
        ids.into_iter()
            .map(|id| (id, false))
            .chain(ringing.into_iter().map(|id| (id, true)))
            .flat_map(|(id, ringing)| {
                let user = if Some(id) == me { self.store.me.clone() } else { self.store.users.get(&id).cloned() };
                let nick = self.store.nick_in(gid, Some(channel), id);
                // (Empty until their name arrives: the tile shows a stand-in bar.)
                let name = nick.or_else(|| user.as_ref().map(|u| u.display_name().to_string())).unwrap_or_default();
                let profile = self.profiles.get(&(id, gid)).or_else(|| self.profiles.get(&(id, None))).and_then(|r| r.as_ref().ok());
                let color = profile
                    .and_then(|p| p.theme_colors().map(|(a, _)| a).or_else(|| p.accent_color()))
                    .or_else(|| user.as_ref().and_then(|u| u.accent_color))
                    .map(rgb)
                    .unwrap_or_else(|| rgb(TILE_COLORS[(id.0 >> 22) as usize % TILE_COLORS.len()]));
                // Animated banners stay still here: a call can run for hours.
                let banner = profile.and_then(|p| p.banner_url()).map(|u| u.replace(".gif", ".png"));
                let flags = self.store.voice_flags_in(channel, id);
                let (muted, deafened) = if Some(id) == me { (self.call_muted(), self.self_deaf) } else { (flags.muted, flags.deafened) };
                let me_tile = Some(id) == me;
                let live = !ringing && if me_tile { self.go_live.as_ref().is_some_and(|g| g.channel == channel) } else { flags.streaming || self.watching.iter().any(|w| w.channel == channel && w.streamer == id) };
                let speaking = !ringing && self.is_speaking(id);
                let person = Rc::new(Person { user, name, color, banner });
                tiles_of(Tile { id, person, muted, deafened, server: flags.server_muted, speaking, screen: false, stream_preview: None, preview: None, me: me_tile, ringing, beside: false, stream_muted: None }, live)
            })
            .collect()
    }

    /// The participant grid. Returns true if "Invite to Voice" was clicked.
    fn call_tiles(&mut self, ui: &mut Ui, t: &Theme, area: Rect, channel: Id, gid: Option<Id>, can_invite: bool) -> bool {
        // No room (the stage has the area): tiles laid out anyway would spill onto the buttons.
        if area.height() < 24.0 || area.width() < 24.0 {
            return false;
        }
        let mut tiles = self.call_tile_data(channel, gid);
        let ctx = ui.ctx().clone();
        let own_stream = self.own_stream_texture(&ctx);
        // The streams you watch play in their tiles, but for the one on the stage.
        let on_stage = (!self.golive_ui.stream_grid).then(|| self.focused_watch().map(|w| w.streamer)).flatten();
        let watched: Vec<(Id, Option<egui::TextureHandle>)> =
            self.watching.iter().filter(|w| w.channel == channel).map(|w| (w.streamer, w.frame.clone())).collect();
        let in_this_call = self.voice.as_ref().is_some_and(|v| v.channel == channel);
        for tile in tiles.iter_mut() {
            if !tile.screen {
                if tile.me || in_this_call {
                    tile.preview = self.camera_picture(&ctx, tile.id);
                }
            } else if tile.me {
                tile.preview = own_stream.clone();
            } else if let Some((_, frame)) = watched.iter().find(|(s, _)| *s == tile.id) {
                if Some(tile.id) != on_stage {
                    tile.preview = frame.clone();
                    tile.stream_muted = frame.is_some().then(|| self.watch_muted(tile.id));
                }
            } else {
                let key = crate::golive::stream_key(gid, channel, tile.id);
                tile.stream_preview = self.stream_preview(&key);
                tile.beside = !watched.is_empty();
            }
        }
        // "Show Non-Video Participants" off: only people sharing video.
        let filter_non_video = !self.voice_ui.prefs.show_non_video && (in_this_call || tiles.iter().any(|t| t.preview.is_some()));
        let hidden = if filter_non_video { tiles.len() - tiles.iter().filter(|t| t.screen || t.preview.is_some()).count() } else { 0 };
        if hidden > 0 {
            tiles.retain(|t| t.screen || t.preview.is_some());
        }
        if tiles.is_empty() {
            let c = area.center();
            ui.painter().text(c - vec2(0.0, 22.0), Align2::CENTER_CENTER, crate::i18n::tr("No one is sharing video"), bold_font(18.0), t.header_primary);
            ui.painter().text(c + vec2(0.0, 4.0), Align2::CENTER_CENTER, crate::i18n::trf(if hidden == 1 { "{n} non-video participant hidden" } else { "{n} non-video participants hidden" }, &[("n", &hidden)]), FontId::proportional(14.0), t.text_muted);
            let b = Rect::from_center_size(c + vec2(0.0, 44.0), vec2(150.0, 36.0));
            let r = ui.interact(b, egui::Id::new("call_show_all"), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
            ui.painter().rect_filled(b, 8.0, if r.hovered() { overlay(0.24) } else { overlay(0.16) });
            ui.painter().text(b.center(), Align2::CENTER_CENTER, crate::i18n::tr("Show Everyone"), bold_font(14.0), t.header_primary);
            if r.clicked() {
                self.voice_ui.prefs.show_non_video = true;
                self.voice_ui.changed();
            }
            return false;
        }
        // Small calls: fetch profiles for their colours and banners.
        if tiles.len() <= 8 {
            for t in tiles.iter().filter(|t| t.person.user.is_some()) {
                self.profiles.want(&(t.id, gid));
            }
        }
        let alone = tiles.iter().filter(|t| !t.screen).count() <= 1;
        // Room under a lone tile for "Invite to Voice".
        let below = if alone && can_invite { 64.0 } else { 0.0 };
        let grid = area.with_max_y(area.bottom() - below);
        let n = tiles.len().max(1);
        let (cols, size) = tile_grid(n, grid.size(), TILE_GAP);
        let mut clicked: Option<(usize, egui::Pos2)> = None;
        let mut menu: Option<(usize, egui::Pos2)> = None;
        let mut tile_act: Option<(Id, TileAct)> = None;
        let mut grid_bottom = area.bottom() - below;
        let min_w = min_tile_w(grid.height());
        if size.x >= min_w - 0.5 {
            let rows = n.div_ceil(cols);
            let total_h = rows as f32 * size.y + (rows - 1) as f32 * TILE_GAP;
            let top = area.center().y - (total_h + below) / 2.0;
            grid_bottom = top + total_h;
            for (i, tile) in tiles.iter().enumerate() {
                let min = pos2(grid.center().x + tile_x(i, n, cols, size.x), top + (i / cols) as f32 * (size.y + TILE_GAP));
                let rect = Rect::from_min_size(min, size);
                let resp = paint_tile(ui, t, rect, tile, tile.screen && watched.iter().any(|(s, _)| *s == tile.id));
                if let Some(act) = tile_buttons(ui, rect, tile) {
                    tile_act = Some((tile.id, act));
                }
                if resp.clicked() {
                    clicked = Some((i, resp.interact_pointer_pos().unwrap_or(min)));
                }
                if resp.secondary_clicked() {
                    menu = Some((i, resp.interact_pointer_pos().unwrap_or(min)));
                }
            }
        } else {
            // Many people: fixed-size tiles that scroll.
            let size = vec2(min_w, min_w * 9.0 / 16.0);
            let cols = (((area.width() + TILE_GAP) / (size.x + TILE_GAP)).floor() as usize).max(1);
            let mut child = ui.new_child(egui::UiBuilder::new().max_rect(area));
            egui::ScrollArea::vertical().id_salt("call_tiles").auto_shrink([false, false]).show(&mut child, |ui| {
                let rows = n.div_ceil(cols);
                let (space, _) = ui.allocate_exact_size(vec2(ui.available_width(), rows as f32 * (size.y + TILE_GAP)), Sense::hover());
                for (i, tile) in tiles.iter().enumerate() {
                    let min = pos2(space.center().x + tile_x(i, n, cols, size.x), space.top() + (i / cols) as f32 * (size.y + TILE_GAP));
                    let rect = Rect::from_min_size(min, size);
                    let resp = paint_tile(ui, t, rect, tile, tile.screen && watched.iter().any(|(s, _)| *s == tile.id));
                    if let Some(act) = tile_buttons(ui, rect, tile) {
                        tile_act = Some((tile.id, act));
                    }
                    if resp.clicked() {
                        clicked = Some((i, resp.interact_pointer_pos().unwrap_or(min)));
                    }
                    if resp.secondary_clicked() {
                        menu = Some((i, resp.interact_pointer_pos().unwrap_or(min)));
                    }
                }
            });
        }
        if let Some((i, at)) = menu {
            // A stream you watch in its tile: the stream's own menu.
            let kind = if tiles[i].stream_muted.is_some() { super::voice_menu::VoiceMenuKind::Stream(tiles[i].id) } else { super::voice_menu::VoiceMenuKind::User(tiles[i].id, channel) };
            self.toggle_voice_menu(kind, Rect::from_min_size(at, vec2(1.0, 1.0)));
        }
        match tile_act {
            Some((uid, TileAct::Beside)) => self.watch_stream_beside(uid),
            Some((uid, TileAct::Mute)) => self.toggle_watch_mute(uid),
            None => {}
        }
        if let Some((i, at)) = clicked {
            let tile = &tiles[i];
            match tile_click(tile.screen, watched.iter().any(|(s, _)| *s == tile.id), tile.me, tile.preview.is_some()) {
                // A stream opens on the stage over the participants; clicking
                // it there fills the call (see `watching_stage`).
                TileClick::Stage => self.focus_stream(Some(tile.id)),
                TileClick::Watch => {
                    self.golive_ui.hide_tiles = false;
                    self.watch_from_list(tile.id, channel);
                }
                // A camera: onto the stage, as in Discord (its menu still has Profile).
                TileClick::Camera => self.focus_camera(tile.id),
                TileClick::Profile => {
                    if let Some(user) = tile.person.user.clone() {
                        self.open_profile(user, gid, at + vec2(12.0, -60.0));
                    }
                }
                TileClick::Nothing => {}
            }
        }
        if alone && can_invite {
            // Icon and label as one group, centred in a button as wide as they need.
            let label = ui.painter().layout_no_wrap(crate::i18n::tr("Invite to Voice").to_string(), FontId::proportional(14.0), t.header_primary);
            let group_w = 16.0 + 8.0 + label.size().x;
            let b = Rect::from_center_size(pos2(area.center().x, grid_bottom + 20.0 + 16.0), vec2((group_w + 40.0).max(168.0), 40.0));
            let r = ui.interact(b, egui::Id::new("call_invite"), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
            ui.painter().rect_filled(b, 10.0, if r.hovered() { overlay(0.28) } else { overlay(0.18) });
            let left = b.center().x - group_w / 2.0;
            ui.painter().text(pos2(left + 8.0, b.center().y), Align2::CENTER_CENTER, ADD_PERSON, icon_font(16.0), t.header_primary);
            ui.painter().galley(pos2(left + 24.0, b.center().y - label.size().y / 2.0), label, t.header_primary);
            return r.clicked();
        }
        false
    }

    /// A message that just arrived: kept for "Show New Message Previews" when
    /// it's in the chat of the server voice channel you're in.
    pub(crate) fn offer_message_preview(&mut self, msg: &discord::model::Message) {
        let channel = msg.channel_id;
        if !self.voice.as_ref().is_some_and(|v| v.connected && v.channel == channel) || msg.guild_id.is_none() {
            return;
        }
        let ephemeral = msg.flags & (1 << 6) != 0;
        let blocked = self.store.relationships.get(&msg.author.id).is_some_and(|r| r.kind == 2 || r.user_ignored);
        if ephemeral || blocked || self.voice_ui.prefs.message_previews_off.contains(&channel.0) {
            return;
        }
        let text = match super::chat::reply_placeholder(msg) {
            Some(placeholder) => placeholder.to_string(),
            None => self.readable_mentions(msg.guild_id, channel, msg.content.lines().find(|l| !l.trim().is_empty()).unwrap_or_default()),
        };
        self.golive_ui.message_previews.push(msg, text);
    }

    /// The chat's new messages, bottom-left over the call while its chat is
    /// closed, newest lowest. True when one was clicked (open the chat).
    fn message_previews_ui(&mut self, ui: &mut Ui, area: Rect, channel: Id) -> bool {
        let previews = &self.golive_ui.message_previews;
        if previews.channel != Some(channel) || previews.shown.is_empty() || self.voice_ui.prefs.message_previews_off.contains(&channel.0) {
            return false;
        }
        let held = previews.drawn.is_some_and(|r| ui.rect_contains_pointer(r));
        let left = previews.until.map(|u| u.saturating_duration_since(std::time::Instant::now()));
        if left.is_none_or(|d| d.is_zero()) && !held {
            self.golive_ui.message_previews.clear();
            return false;
        }
        if let Some(d) = left.filter(|d| !d.is_zero()) {
            // Gone on time, with nothing else repainting.
            ui.ctx().request_repaint_after(d);
        }
        let (w, h) = (area.width().min(360.0), 40.0);
        let mut bottom = area.bottom();
        let mut drawn = Rect::NOTHING;
        let mut open = false;
        for (id, avatar, text) in previews.shown.iter().rev() {
            let r = Rect::from_min_size(pos2(area.left(), bottom - h), vec2(w, h));
            bottom -= h + 8.0;
            drawn = drawn.union(r);
            let resp = ui.interact(r, egui::Id::new(("call_message_preview", id.0)), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
            // (Discord draws them in its dark theme whatever yours is.)
            ui.painter().rect(r, 8.0, Color32::from_rgb(0x24, 0x24, 0x29).gamma_multiply(if resp.hovered() { 1.0 } else { 0.94 }), Stroke::new(1.0_f32, rgba(151, 151, 159, if resp.hovered() { 61 } else { 31 })));
            paint_avatar(ui, Rect::from_min_size(r.min + vec2(8.0, 8.0), vec2(24.0, 24.0)), Some(avatar.clone()), "");
            let clip = ui.painter_at(r.with_min_x(r.left() + 40.0).with_max_x(r.right() - 10.0));
            paint_text_emoji(ui, &clip, pos2(r.left() + 40.0, r.center().y), text, FontId::proportional(14.0), Color32::from_rgb(0xdb, 0xde, 0xe1));
            open |= resp.clicked();
        }
        self.golive_ui.message_previews.drawn = Some(drawn);
        if open {
            self.golive_ui.message_previews.clear();
        }
        open
    }

    /// Discord's "Are you sure?" before "Show My Own Camera" goes off: hiding
    /// your camera from yourself doesn't turn it off for the others. "Don't ask
    /// again" (kept in voice.json) skips it from then on. Okay hides it; Cancel,
    /// Esc or a click outside leaves it shown.
    pub fn hide_own_video_alert_ui(&mut self, ctx: &egui::Context) {
        let Some(mut dont_ask) = self.voice_ui.hide_own_video_alert else { return };
        let t = self.theme.clone();
        const W: f32 = 478.0;
        let mut close = ctx.input(|i| i.key_pressed(egui::Key::Escape));
        let mut okay = false;
        close |= super::guild_pages::modal_frame(ctx, &t, "hide_own_video_alert", W, |ui| {
            let mut job = egui::text::LayoutJob::single_section(
                crate::i18n::tr("Unchecking \"Show My Own Camera\" doesn’t end your video, it just hides it from your own personal view. Others in this voice channel will still see your camera. If that’s what you wanted, confirm below.").into(),
                egui::TextFormat { font_id: FontId::proportional(16.0), color: t.header_secondary, line_height: Some(20.0), ..Default::default() },
            );
            job.wrap.max_width = W - 48.0;
            let text = ui.fonts(|f| f.layout_job(job));
            let text_h = text.size().y;
            let (r, _) = ui.allocate_exact_size(vec2(W, 24.0 + 24.0 + 8.0 + text_h + 24.0 + 40.0 + 24.0), Sense::hover());
            let left = r.left() + 24.0;
            ui.painter().text(pos2(left, r.top() + 36.0), Align2::LEFT_CENTER, crate::i18n::tr("Are you sure?"), bold_font(20.0), t.header_primary);
            ui.painter().galley(pos2(left, r.top() + 56.0), text, t.header_secondary);
            let row = r.top() + 56.0 + text_h + 24.0;
            // "Don't ask again", left; Cancel and Okay, right.
            let label = ui.painter().layout_no_wrap(crate::i18n::tr("Don't ask again").into(), FontId::proportional(14.0), t.text_muted);
            let check = Rect::from_min_size(pos2(left, row + 10.0), vec2(28.0 + label.size().x, 20.0));
            let cr = ui.interact(check, egui::Id::new("hide_own_video_dont_ask"), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
            let b = Rect::from_min_size(check.min, vec2(20.0, 20.0));
            if dont_ask {
                ui.painter().rect_filled(b, 5.0, t.accent);
                ui.painter().text(b.center(), Align2::CENTER_CENTER, icon::CHECK, icon_font(11.0), Color32::WHITE);
            } else {
                ui.painter().rect_stroke(b, 5.0, Stroke::new(1.5_f32, if cr.hovered() { t.interactive_hover } else { t.interactive_normal }));
            }
            ui.painter().galley(pos2(b.right() + 8.0, b.center().y - label.size().y / 2.0), label, t.text_muted);
            dont_ask ^= cr.clicked();
            let yes = Rect::from_min_size(pos2(r.right() - 24.0 - 96.0, row), vec2(96.0, 40.0));
            let no = yes.translate(vec2(-96.0 - 8.0, 0.0));
            let nr = ui.interact(no, egui::Id::new("hide_own_video_cancel"), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
            ui.painter().rect(no, 8.0, overlay(if nr.hovered() { 0.2 } else { 0.12 }), Stroke::new(1.0_f32, rgba(151, 151, 159, 41)));
            ui.painter().text(no.center(), Align2::CENTER_CENTER, crate::i18n::tr("Cancel"), crate::style::medium(16.0), t.header_primary);
            close |= nr.clicked();
            let yr = ui.interact(yes, egui::Id::new("hide_own_video_okay"), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
            ui.painter().rect(yes, 8.0, if yr.hovered() { t.accent_hover() } else { t.accent }, Stroke::new(1.0_f32, rgba(255, 255, 255, 20)));
            ui.painter().text(yes.center(), Align2::CENTER_CENTER, crate::i18n::tr("Okay"), crate::style::medium(16.0), Color32::WHITE);
            okay = yr.clicked();
        });
        if okay {
            self.voice_ui.hide_own_video_alert = None;
            self.voice_ui.prefs.skip_hide_own_video_alert = dont_ask;
            // (Saved along with the hidden camera.)
            if let Some(me) = self.store.me_id().filter(|me| !self.voice_ui.video_disabled(*me)) {
                self.toggle_user_video(me);
            } else {
                self.voice_ui.changed();
            }
        } else if close {
            self.voice_ui.hide_own_video_alert = None;
        } else {
            self.voice_ui.hide_own_video_alert = Some(dont_ask);
        }
    }

    /// Not in this call: who's here and a Join button.
    fn call_lobby(&mut self, ui: &mut Ui, t: &Theme, area: Rect, channel: Id, name: &str) {
        let users = self.store.voice.get(&channel).cloned().unwrap_or_default();
        let c = area.center();
        let p = ui.painter_at(area);
        let ring = pos2(c.x, c.y - 96.0);
        p.circle_filled(ring, 38.0, overlay(0.14));
        p.text(ring, Align2::CENTER_CENTER, icon::SPEAK, icon_font(30.0), t.header_primary);
        let font = bold_font(24.0);
        let w = p.layout_no_wrap(name.to_string(), font.clone(), t.header_primary).size().x;
        paint_text_emoji(ui, &p, pos2(c.x - w / 2.0, c.y - 32.0), name, font, t.header_primary);
        let sub = match users.len() {
            0 => crate::i18n::tr("No one is in voice right now.").to_string(),
            1 => crate::i18n::tr("1 person is in voice").to_string(),
            n => crate::i18n::trf("{n} people are in voice", &[("n", &n)]),
        };
        p.text(pos2(c.x, c.y + 2.0), Align2::CENTER_CENTER, sub, FontId::proportional(15.0), t.text_muted);
        let mut y = c.y + 30.0;
        if !users.is_empty() {
            // Up to eight faces, then "+N".
            let shown = users.len().min(8);
            let extra = users.len() - shown;
            let step = 30.0;
            let row_w = (shown - 1) as f32 * step + 36.0 + if extra > 0 { 40.0 } else { 0.0 };
            let mut x = c.x - row_w / 2.0 + 18.0;
            for uid in users.iter().take(shown) {
                let user = self.store.users.get(uid);
                let av = Rect::from_center_size(pos2(x, y + 18.0), vec2(36.0, 36.0));
                super::avatar_fill(&p, av, 2.0, t.bg_tertiary);
                paint_avatar(ui, av, user.map(|u| u.avatar_or_default(64)), user.map_or("?", |u| u.display_name()));
                x += step;
            }
            if extra > 0 {
                p.text(pos2(x + 8.0, y + 18.0), Align2::LEFT_CENTER, format!("+{extra}"), FontId::proportional(14.0), t.text_muted);
            }
            y += 56.0;
        }
        let b = Rect::from_center_size(pos2(c.x, y + 24.0), vec2(156.0, 42.0));
        let r = ui.interact(b, egui::Id::new("call_join"), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
        let fill = if r.hovered() { VOICE_GREEN.lerp_to_gamma(Color32::WHITE, 0.1) } else { VOICE_GREEN };
        ui.painter().rect_filled(b, 10.0, fill);
        ui.painter().text(b.center(), Align2::CENTER_CENTER, crate::i18n::tr("Join Voice"), bold_font(15.0), Color32::WHITE);
        if let Some(other) = self.voice.as_ref().map(|v| v.channel).filter(|c| *c != channel) {
            let other = self.store.channels.get(&other).and_then(|c| c.name.clone()).unwrap_or_default();
            p.text(pos2(c.x, b.bottom() + 16.0), Align2::CENTER_CENTER, crate::i18n::trf("You'll leave {other}.", &[("other", &other)]), FontId::proportional(13.0), t.text_muted);
        }
        if r.clicked() {
            self.join_voice(channel);
        }
    }

    /// Discord's control bar: [mic | chevron] · [share screen, soundboard, …] ·
    /// hang up, centred; Invite on the left; stream volume and full screen on
    /// the right while you watch a stream.
    /// Full screen: the call bar along the bottom (mute, deafen, share, stop
    /// watching, and on the right Exit Full Screen and the stream's volume)
    /// while the pointer moves or one of its menus is open; it goes again
    /// after a moment of stillness.
    pub(crate) fn fullscreen_controls(&mut self, ui: &mut Ui, screen: Rect) {
        const SHOWN_FOR: f64 = 2.5;
        let ctx = ui.ctx().clone();
        // The call's own bar was drawn this frame, and these are the same buttons:
        // the click on it that led here would count again and lead straight back.
        if self.voice_ui.menu_drawn == ctx.cumulative_pass_nr() {
            return;
        }
        let now = ctx.input(|i| i.time);
        let moved_id = egui::Id::new("fullscreen_controls_moved");
        if ctx.input(|i| i.pointer.delta() != egui::Vec2::ZERO || i.pointer.any_pressed()) {
            ctx.data_mut(|d| d.insert_temp(moved_id, now));
        }
        let since = now - ctx.data(|d| d.get_temp::<f64>(moved_id)).unwrap_or(f64::NEG_INFINITY);
        let bar = Rect::from_min_max(pos2(screen.left(), screen.bottom() - 88.0), screen.max);
        let volume_open = ctx.data(|d| d.get_temp::<bool>(egui::Id::new("call_stream_volume_open")).unwrap_or(false));
        let busy = self.voice_ui.menu.is_some() || self.soundboard_open() || volume_open || ctx.memory(|m| m.any_popup_open()) || ui.rect_contains_pointer(bar);
        if !busy {
            if since > SHOWN_FOR {
                return;
            }
            ctx.request_repaint_after(std::time::Duration::from_secs_f64(SHOWN_FOR - since + 0.05));
        }
        ui.painter().rect_filled(bar, 0.0, Color32::from_black_alpha(150));
        let t = self.theme.clone();
        let can_invite = self.voice.as_ref().and_then(|v| v.guild).is_some_and(|g| self.store.has_perm(g, permissions::CREATE_INSTANT_INVITE));
        self.call_controls(ui, &t, bar, can_invite);
    }

    fn call_controls(&mut self, ui: &mut Ui, t: &Theme, bar: Rect, can_invite: bool) {
        use super::voice_menu::{chevron, left_half, right_half, VoiceMenuKind, MUTED_RED};
        self.voice_ui.menu_drawn = ui.ctx().cumulative_pass_nr();
        let server_mute = self.server_muted_me().0;
        let muted = self.call_muted() || server_mute;
        let cy = bar.center().y;
        let (btn, gap, pad) = (40.0, 8.0, 4.0);
        let group1_w = btn + 1.0 + 20.0 + gap + btn + pad * 2.0;
        let hang_w = 66.0;
        // The focused stream gets the bar's volume and full screen.
        let focused = self.focused_watch().map(|w| (w.streamer, w.volume, w.full, w.muted));
        let on_stage = self.camera.focused.is_some();
        let tray = match focused {
            _ if on_stage => tray_tools(self.camera.full, None, true, false),
            Some((_, volume, full, muted)) => tray_tools(full, Some(muted || volume <= 0.001), !self.golive_ui.stream_grid && full == Full::Off, self.golive_ui.hide_tiles),
            None => Vec::new(),
        };
        let group2 = |n: f32| btn * n + gap * (n - 1.0) + pad * 2.0;
        let width = |lean: bool| group1_w + 12.0 + group2(if lean { 1.0 } else { 4.0 }) + 12.0 + hang_w;
        let fit = bar_fit(bar.width(), width(false), tray.len(), can_invite);
        let lean = fit == BarFit::Lean;
        let group2_w = group2(if lean { 1.0 } else { 4.0 });
        let total = width(lean);
        // (In the middle, unless the hamburger needs the room.)
        let mut x = (bar.center().x - total / 2.0).min(bar.right() - if fit == BarFit::All { 8.0 } else { MENU_ROOM } - total).max(bar.left() + 4.0);
        let burger = Rect::from_center_size(pos2(bar.right() - 30.0, cy), vec2(40.0, 40.0));
        let group_bg = Color32::from_black_alpha(150);
        let group = |ui: &mut Ui, r: Rect| {
            ui.painter().rect_filled(r, 12.0, group_bg);
            ui.painter().rect_stroke(r, 12.0, Stroke::new(1.0_f32, overlay(0.16)));
        };
        // Mic and its options chevron.
        let g1 = Rect::from_min_size(pos2(x, cy - 25.0), vec2(group1_w, 50.0));
        group(ui, g1);
        let mic = Rect::from_min_size(pos2(g1.left() + pad, cy - 20.0), vec2(btn, btn));
        let nub = Rect::from_min_size(pos2(mic.right() + 1.0, cy - 20.0), vec2(20.0, btn));
        let mr = ui.interact(mic, egui::Id::new("call_mic"), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
        let nr = ui.interact(nub, egui::Id::new("call_mic_more"), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
        let open = self.voice_menu_open(VoiceMenuKind::CallMic);
        let fill = |hovered: bool| match (muted, hovered) {
            (true, false) => rgba(210, 45, 57, 31),
            (true, true) => rgba(210, 45, 57, 56),
            (false, true) => overlay(0.16),
            (false, false) => Color32::TRANSPARENT,
        };
        ui.painter().rect_filled(mic, left_half(8.0), fill(mr.hovered()));
        ui.painter().rect_filled(nub, right_half(8.0), fill(nr.hovered() || open));
        let color = if muted { MUTED_RED } else { Color32::WHITE };
        ui.painter().text(mic.center(), Align2::CENTER_CENTER, if muted { MIC_OFF } else { icon::MIC }, icon_font(20.0), color);
        ui.painter().text(nub.center(), Align2::CENTER_CENTER, chevron(open), icon_font(10.0), color);
        if mr.on_hover_text(crate::i18n::tr(if server_mute { "Server Muted" } else if muted { "Unmute" } else { "Mute" })).clicked() {
            self.toggle_self_mute();
        }
        let group_rect = mic.union(nub);
        self.voice_menu_anchor(VoiceMenuKind::CallMic, group_rect);
        let nr = if open { nr } else { nr.on_hover_text(crate::i18n::tr("More Microphone Options")) };
        if nr.clicked() {
            self.toggle_voice_menu(VoiceMenuKind::CallMic, group_rect);
        }
        // Deafen, beside the microphone.
        let deaf = Rect::from_min_size(pos2(nub.right() + gap, cy - 20.0), vec2(btn, btn));
        let deafened = self.self_deaf;
        let (fill, hover) = if deafened { (rgba(210, 45, 57, 31), rgba(210, 45, 57, 56)) } else { (Color32::TRANSPARENT, overlay(0.16)) };
        let glyph = if deafened { icon::DEAFENED } else { icon::HEADPHONES };
        if square_button(ui, deaf, egui::Id::new("call_deafen"), fill, hover, glyph, if deafened { MUTED_RED } else { Color32::WHITE }, if deafened { "Undeafen" } else { "Deafen" }).clicked() {
            self.toggle_self_deaf();
        }
        x = g1.right() + 12.0;

        // Share screen, soundboard, more.
        let g2 = Rect::from_min_size(pos2(x, cy - 25.0), vec2(group2_w, 50.0));
        group(ui, g2);
        let slot = |i: usize| Rect::from_min_size(pos2(g2.left() + pad + i as f32 * (btn + gap), cy - 20.0), vec2(btn, btn));
        let (mut toggle_camera, mut toggle_share, mut toggle_board) = (false, false, false);
        // Camera.
        let cam_on = self.camera.on.is_some();
        let connected = self.voice.as_ref().is_some_and(|v| v.connected);
        let (fill, hover, tip) = if cam_on {
            (VOICE_GREEN, VOICE_GREEN.lerp_to_gamma(Color32::BLACK, 0.15), "Turn Off Camera")
        } else if self.camera.pending {
            (overlay(0.2), overlay(0.2), "Starting your camera…")
        } else {
            (Color32::TRANSPARENT, overlay(0.16), if connected { "Turn On Camera" } else { "Turn On Camera (once you're connected)" })
        };
        let cam_tip = tip;
        if !lean {
            toggle_camera = square_button(ui, slot(0), egui::Id::new("call_camera"), fill, hover, crate::camera::CAMERA, if connected { Color32::WHITE } else { t.text_muted }, tip).clicked() && connected;
        }
        let live = self.go_live.is_some();
        let can_share = live || self.can_go_live();
        let (fill, hover, tip) = if live {
            (crate::golive::LIVE_RED, crate::golive::LIVE_RED.lerp_to_gamma(Color32::BLACK, 0.15), "Stop Streaming")
        } else {
            let tip = if can_share {
                "Share Your Screen"
            } else if self.golive_ui.picking.is_some() {
                "Waiting for your desktop's screen picker…"
            } else {
                "Share Your Screen (once you're connected)"
            };
            (Color32::TRANSPARENT, overlay(0.16), tip)
        };
        let share_tip = tip;
        if !lean {
            toggle_share = square_button(ui, slot(1), egui::Id::new("call_share"), fill, hover, crate::golive::SCREEN, if can_share { Color32::WHITE } else { t.text_muted }, tip).clicked();
        }
        let sb_open = self.soundboard_open();
        let sb = if lean { burger } else { slot(2) };
        if !lean {
            toggle_board = square_button(ui, sb, egui::Id::new("call_soundboard"), if sb_open { overlay(0.2) } else { Color32::TRANSPARENT }, overlay(0.16), crate::ui::soundboard::SOUNDBOARD, Color32::WHITE, "Open Soundboard").clicked();
        }
        self.soundboard_anchor(sb);
        let more = slot(if lean { 0 } else { 3 });
        let more_open = self.voice_menu_open(VoiceMenuKind::CallMore);
        let mo = square_button(ui, more, egui::Id::new("call_more"), if more_open { overlay(0.2) } else { Color32::TRANSPARENT }, overlay(0.16), icon::MORE, Color32::WHITE, "More Options");
        self.voice_menu_anchor(VoiceMenuKind::CallMore, more);
        if mo.clicked() {
            self.toggle_voice_menu(VoiceMenuKind::CallMore, more);
        }
        x = g2.right() + 12.0;

        // Hang up (or, while watching a stream, stop watching).
        let end = Rect::from_min_size(pos2(x, cy - 25.0), vec2(hang_w, 50.0));
        let red = Color32::from_rgb(210, 45, 57);
        if focused.is_some() {
            if round_button(ui, end, egui::Id::new("call_stop_watching"), red, red.lerp_to_gamma(Color32::BLACK, 0.15), crate::style::icon::CLOSE, 18.0, Color32::WHITE, "Stop Watching").clicked() {
                self.stop_watching();
            }
        } else if round_button(ui, end, egui::Id::new("call_hang_up"), red, red.lerp_to_gamma(Color32::BLACK, 0.15), HANG_UP, 22.0, Color32::WHITE, "Disconnect").clicked() {
            self.leave_voice();
        }

        // Left tray: Invite.
        let mut invite = false;
        if can_invite && !lean {
            let inv = Rect::from_center_size(pos2(bar.left() + 28.0, cy), vec2(32.0, 32.0));
            let r = ui.interact(inv, egui::Id::new("call_tray_invite"), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
            if r.hovered() {
                ui.painter().rect_filled(inv, 8.0, overlay(0.16));
            }
            ui.painter().text(inv.center(), Align2::CENTER_CENTER, ADD_PERSON, icon_font(19.0), if r.hovered() { Color32::WHITE } else { t.interactive_normal });
            invite = r.on_hover_text(crate::i18n::tr("Invite")).clicked();
        }
        // The right end's buttons, from the edge inwards; those that don't fit go
        // into a hamburger menu there.
        let mut act = None;
        let mut volume_at = None;
        let menu = egui::Id::new("call_bar_menu");
        if fit == BarFit::All {
            for (i, tool) in tray.iter().enumerate() {
                let r = Rect::from_center_size(pos2(bar.right() - 34.0 - 46.0 * i as f32, cy), vec2(40.0, 40.0));
                if tool.act == TrayAct::Volume {
                    volume_at = Some((r, tool.glyph));
                    continue;
                }
                let fill = if tool.on { overlay(0.16) } else { Color32::TRANSPARENT };
                if round_button(ui, r, egui::Id::new(("call_tray", tool.id)), fill, overlay(0.16), tool.glyph, 17.0, t.header_primary, tool.tip).clicked() {
                    act = Some(tool.act);
                }
                tool.paint_svg(ui, r.center(), t.header_primary);
            }
        } else {
            let mut slid = None;
            super::overflow_menu(ui, t, burger, menu, true, |ui| {
                if lean {
                    toggle_camera = super::ctx_row(ui, t, Some(crate::camera::CAMERA), cam_tip, None, false, connected).clicked();
                    toggle_share = super::ctx_row(ui, t, Some(crate::golive::SCREEN), share_tip, None, false, can_share).clicked();
                    toggle_board = super::ctx_row(ui, t, Some(crate::ui::soundboard::SOUNDBOARD), "Open Soundboard", None, false, true).clicked();
                    if can_invite {
                        invite = super::ctx_row(ui, t, Some(ADD_PERSON), "Invite", None, false, true).clicked();
                    }
                }
                for tool in tray.iter().rev() {
                    let r = super::ctx_row(ui, t, Some(tool.glyph), tool.tip, None, false, true);
                    tool.paint_svg(ui, pos2(r.rect.left() + 18.0, r.rect.center().y), t.interactive_normal);
                    if r.clicked() {
                        act = Some(tool.act);
                    }
                    if let (TrayAct::Volume, Some((streamer, volume, ..))) = (tool.act, focused) {
                        let mut v = volume * 100.0;
                        let (changed, done) = super::voice_menu::slider_row(ui, t, egui::Id::new("call_menu_volume"), "Stream Volume", &mut v, 200.0);
                        if changed || done {
                            slid = Some((streamer, v / 100.0, done));
                        }
                    }
                }
                toggle_camera || toggle_share || toggle_board || invite || act.is_some()
            });
            if let Some((streamer, v, done)) = slid {
                self.set_watch_volume(streamer, v, done);
            }
        }
        if toggle_camera {
            self.toggle_camera();
        }
        if toggle_share {
            if live {
                self.stop_go_live();
            } else {
                self.open_share_picker();
            }
        }
        if toggle_board {
            self.toggle_soundboard(sb);
        }
        if invite {
            if let Some(c) = self.voice.as_ref().map(|v| v.channel) {
                self.open_invite(c);
            }
        }
        match (act, focused) {
            (Some(TrayAct::Full(mode)), _) if on_stage => self.toggle_camera_full(mode),
            (Some(TrayAct::Full(mode)), Some((streamer, ..))) => self.toggle_watch_full(streamer, mode),
            (Some(TrayAct::Grid), _) if on_stage => self.camera.focused = None,
            (Some(TrayAct::Grid), _) => self.focus_stream(None),
            (Some(TrayAct::People), _) => self.golive_ui.hide_tiles = !self.golive_ui.hide_tiles,
            (Some(TrayAct::Volume), Some((streamer, ..))) => self.toggle_watch_mute(streamer),
            _ => {}
        }
        // The stream's volume: click to mute, hover for the slider.
        if let (Some((vol, glyph)), Some((streamer, volume, _, muted))) = (volume_at, focused) {
            let open_id = egui::Id::new("call_stream_volume_open");
            let mut open = ui.data(|d| d.get_temp::<bool>(open_id).unwrap_or(false));
            let vr = ui.interact(vol, egui::Id::new("call_stream_volume"), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
            super::a11y(&vr, egui::WidgetType::Button, crate::i18n::tr("Stream Volume"));
            ui.painter().circle_filled(vol.center(), vol.width() / 2.0, if vr.hovered() || open { overlay(0.16) } else { Color32::TRANSPARENT });
            ui.painter().text(vol.center(), Align2::CENTER_CENTER, glyph, icon_font(17.0), t.header_primary);
            if vr.clicked() {
                self.toggle_watch_mute(streamer);
            }
            let pop_pos = pos2(vol.center().x - 30.0, vol.top() - 168.0);
            let pop_size = vec2(60.0, 156.0);
            if vr.hovered() {
                open = true;
            }
            let mut dragging = false;
            let mut in_zone = false;
            if open {
                let resp = egui::Area::new(egui::Id::new("call_stream_volume_pop")).order(Order::Foreground).fixed_pos(pop_pos).constrain(true).show(ui.ctx(), |ui| {
                    ui.ctx().move_to_top(ui.layer_id());
                    let (r, _) = ui.allocate_exact_size(pop_size, Sense::hover());
                    ui.painter().rect_filled(r, 10.0, t.bg_floating);
                    ui.painter().rect_stroke(r, 10.0, Stroke::new(1.0_f32, t.border_subtle));
                    let track = Rect::from_center_size(pos2(r.center().x, r.top() + 72.0), vec2(6.0, 110.0));
                    let tr = ui.interact(track.expand2(vec2(18.0, 8.0)), egui::Id::new("call_stream_volume_track"), Sense::click_and_drag());
                    let mut v = volume;
                    if let Some(pos) = tr.interact_pointer_pos().filter(|_| tr.dragged() || tr.clicked()) {
                        v = ((track.bottom() - pos.y) / track.height()).clamp(0.0, 1.0) * 2.0;
                    }
                    ui.painter().rect_filled(track, 3.0, overlay(0.2));
                    let fill_h = track.height() * v / 2.0;
                    ui.painter().rect_filled(Rect::from_min_max(pos2(track.left(), track.bottom() - fill_h), track.max), 3.0, t.accent);
                    ui.painter().circle_filled(pos2(track.center().x, track.bottom() - fill_h), 8.0, Color32::WHITE);
                    ui.painter().text(pos2(r.center().x, r.bottom() - 16.0), Align2::CENTER_CENTER, format!("{:.0}%", v * 100.0), FontId::proportional(12.0), t.text_normal);
                    (v, tr.drag_stopped() || tr.clicked(), tr.dragged())
                });
                // Bridge the 12 px gap between the speaker button and the slider popup so
                // moving the pointer up onto the slider doesn't close it.
                let pop_rect = resp.response.rect;
                let hover_zone = Rect::from_min_max(pos2(pop_rect.left().min(vol.left()), pop_rect.top().min(vol.top())), pos2(pop_rect.right().max(vol.right()), pop_rect.bottom().max(vol.bottom()))).expand(4.0);
                in_zone = ui.input(|i| i.pointer.hover_pos().is_some_and(|p| hover_zone.contains(p)));
                let (v, done, is_drag) = resp.inner;
                dragging = is_drag;
                if (v - volume).abs() > f32::EPSILON || done {
                    // Like Discord's: turning a muted stream up unmutes it.
                    if muted && v > 0.0 {
                        self.toggle_watch_mute(streamer);
                    }
                    self.set_watch_volume(streamer, v, done);
                }
            }
            if !in_zone && !dragging {
                open = false;
            }
            ui.data_mut(|d| d.insert_temp(open_id, open));
        }
    }
}

/// What a button at the call bar's right end does.
#[derive(Clone, Copy, PartialEq)]
enum TrayAct {
    Full(Full),
    Volume,
    Grid,
    People,
}

struct TrayTool {
    act: TrayAct,
    id: &'static str,
    /// Empty: `svg` is its picture.
    glyph: &'static str,
    svg: &'static [u8],
    tip: &'static str,
    on: bool,
}

impl TrayTool {
    fn paint_svg(&self, ui: &Ui, at: egui::Pos2, color: Color32) {
        if self.glyph.is_empty() {
            egui::Image::new(super::add_server::tinted_svg(self.id, self.svg, color)).fit_to_exact_size(vec2(20.0, 20.0)).paint_at(ui, Rect::from_center_size(at, vec2(20.0, 20.0)));
        }
    }
}

/// The buttons for what is on the stage, from the bar's right end inwards. `stream`: it's a
/// stream (true: with no sound); `grid`: it can go back to the grid; `hidden`: the
/// participants under it are.
fn tray_tools(full: Full, stream: Option<bool>, grid: bool, hidden: bool) -> Vec<TrayTool> {
    let mut out = Vec::with_capacity(5);
    let on = full == Full::Screen;
    let (glyph, tip) = if on { (crate::golive::EXIT_FULLSCREEN, "Exit Full Screen") } else { (crate::golive::FULLSCREEN, "Full Screen") };
    out.push(TrayTool { act: TrayAct::Full(Full::Screen), id: "fullscreen", glyph, svg: &[], tip, on: false });
    let on = full == Full::Semi;
    let tip = if on { "Exit Semi Fullscreen" } else { "Semi Fullscreen" };
    out.push(TrayTool { act: TrayAct::Full(Full::Semi), id: "semi-fullscreen", glyph: "", svg: include_bytes!("../../assets/call/semi-fullscreen.svg"), tip, on });
    if let Some(silent) = stream {
        let (glyph, tip) = if silent { (SPEAKER_OFF, "Unmute") } else { (crate::style::icon::SPEAK, "Mute") };
        out.push(TrayTool { act: TrayAct::Volume, id: "volume", glyph, svg: &[], tip, on: false });
    }
    if grid {
        out.push(TrayTool { act: TrayAct::Grid, id: "grid-square", glyph: "", svg: include_bytes!("../../assets/call/grid-square.svg"), tip: "Grid View", on: false });
        if stream.is_some() {
            // Hide the participants' strip so the stream fills the call.
            let (glyph, tip) = if hidden { (crate::style::icon::EYE_SLASH, "Show Participants") } else { (crate::style::icon::PEOPLE, "Hide Participants") };
            out.push(TrayTool { act: TrayAct::People, id: "people", glyph, svg: &[], tip, on: hidden });
        }
    }
    out
}

/// The call bar's hamburger with its margins.
const MENU_ROOM: f32 = 58.0;

/// How much of the call bar fits side by side.
#[derive(Clone, Copy, Debug, PartialEq)]
enum BarFit {
    All,
    /// The right end's buttons are in the hamburger menu.
    Tray,
    /// So are camera, screen share, soundboard and Invite.
    Lean,
}

/// For a bar `bar` wide with `middle` in its centre and `tray` buttons at its right end.
fn bar_fit(bar: f32, middle: f32, tray: usize, invite: bool) -> BarFit {
    let side = (bar - middle) / 2.0;
    let left: f32 = if invite { 52.0 } else { 8.0 };
    if side >= left.max(8.0 + 46.0 * tray as f32) {
        BarFit::All
    } else if tray > 0 && side >= left.max(MENU_ROOM) {
        BarFit::Tray
    } else {
        BarFit::Lean
    }
}

/// A 40 px call-bar button (Discord's rounded square). Returns the response.
#[allow(clippy::too_many_arguments)]
fn square_button(ui: &mut Ui, rect: Rect, id: egui::Id, fill: Color32, hover: Color32, glyph: &str, color: Color32, tip: &str) -> egui::Response {
    let tip = crate::i18n::tr(tip);
    let resp = ui.interact(rect, id, Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
    super::a11y(&resp, egui::WidgetType::Button, tip);
    ui.painter().rect_filled(rect, 8.0, if resp.hovered() { hover } else { fill });
    ui.painter().text(rect.center(), Align2::CENTER_CENTER, glyph, icon_font(20.0), color);
    resp.on_hover_text(tip)
}

/// Where a stream tile's "Watch Stream" goes (and whether it's the compact
/// one), with Discord's "Start watching multiple streams" beside it when
/// `beside`: the two centred together.
fn watch_button_rects(rect: Rect, beside: bool) -> (Rect, Option<Rect>, bool) {
    let compact = rect.height() < 130.0;
    let b = Rect::from_center_size(
        if compact { rect.center() } else { rect.center() + vec2(0.0, rect.height() * 0.24) },
        vec2(if compact { 84.0 } else { 142.0 }, if compact { 26.0 } else { 34.0 }),
    );
    if !beside {
        return (b, None, compact);
    }
    let b = b.translate(vec2(-(b.height() + 8.0) / 2.0, 0.0));
    let eye = Rect::from_min_size(pos2(b.right() + 8.0, b.top()), vec2(b.height(), b.height()));
    (b, Some(eye), compact)
}

/// A stream tile's own buttons, drawn over it: Mute on a stream
/// you watch playing there, or "Start watching multiple streams" beside
/// Watch Stream.
fn tile_buttons(ui: &mut Ui, rect: Rect, tile: &Tile) -> Option<TileAct> {
    let hovered = ui.rect_contains_pointer(rect);
    if let Some(muted) = tile.stream_muted {
        return crate::golive::stream_mute_button(ui, rect, tile.id, muted, hovered).then_some(TileAct::Mute);
    }
    if !tile.beside || (rect.height() < 130.0 && !hovered) {
        return None;
    }
    let (_, Some(eye), _) = watch_button_rects(rect, true) else { return None };
    let tip = crate::i18n::tr("Start watching multiple streams");
    let r = ui.interact(eye, egui::Id::new(("call_tile_beside", tile.id.0)), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
    super::a11y(&r, egui::WidgetType::Button, tip);
    let p = ui.painter();
    p.rect_filled(eye, 10.0, Color32::from_black_alpha(if r.hovered() { 225 } else { 175 }));
    p.rect_stroke(eye, 10.0, Stroke::new(1.0_f32, rgba(255, 255, 255, if r.hovered() { 70 } else { 28 })));
    crate::golive::paint_eye_plus(p, eye.center(), eye.height() * 0.55, Color32::WHITE);
    r.on_hover_text(tip).clicked().then_some(TileAct::Beside)
}

/// One participant: colour or banner, avatar (green ring while talking),
/// name pill with mute / deafen marks.
fn paint_tile(ui: &mut Ui, t: &Theme, rect: Rect, tile: &Tile, watched: bool) -> egui::Response {
    if !tile.ringing {
        return paint_tile_body(ui, t, rect, tile, watched);
    }
    // Discord's ringing tile: the whole tile at 30 %, and around it a 3 px
    // outline that pulses twice every 2.5 s, growing 2.5 % as it fades.
    let mut dim = ui.new_child(egui::UiBuilder::new().max_rect(rect.expand(rect.width().max(rect.height()) * 0.0125 + 4.0)));
    dim.multiply_opacity(0.3);
    let resp = paint_tile_body(&mut dim, t, rect, tile, watched);
    let outline = |grow: f32, alpha: f32| {
        let r = Rect::from_center_size(rect.center(), rect.size() * grow).expand(1.5);
        dim.painter().rect_stroke(r, 15.5, Stroke::new(3.0_f32, Color32::WHITE.gamma_multiply(alpha)));
    };
    if super::REDUCED_MOTION.load(std::sync::atomic::Ordering::Relaxed) {
        outline(1.0, 1.0);
    } else {
        let phase = (ui.input(|i| i.time) / 2.5).fract() as f32;
        // Two pulses: at 0 (fading in over the first 11.56 %) and at 39.04 %,
        // each gone by 39.02 % / 66.48 %.
        let pulse = |start: f32, end: f32, fade_in: f32| {
            let k = (phase - start) / (end - start);
            (0.0..=1.0).contains(&k).then(|| {
                let alpha = if phase < fade_in { (phase - start) / (fade_in - start) } else { 1.0 - (phase - fade_in) / (end - fade_in) };
                (1.0 + 0.025 * k, alpha.clamp(0.0, 1.0))
            })
        };
        if let Some((grow, alpha)) = pulse(0.0, 0.3902, 0.1156).or_else(|| pulse(0.3904, 0.6648, 0.3904)) {
            outline(grow, alpha);
        }
        ui.ctx().request_repaint_after(std::time::Duration::from_millis(33));
    }
    resp
}

fn paint_tile_body(ui: &mut Ui, t: &Theme, rect: Rect, tile: &Tile, watched: bool) -> egui::Response {
    let resp = ui.interact(rect, egui::Id::new(("call_tile", tile.id.0, tile.screen)), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
    let r = 14.0;
    let p = ui.painter_at(rect.expand(2.0));
    let person = &tile.person;
    // A stream with no picture yet: plain gray, not the streamer's avatar.
    let placeholder = tile.screen && tile.preview.is_none() && tile.stream_preview.is_none();
    if placeholder {
        p.rect_filled(rect, r, Color32::from_gray(58));
    } else {
        gradient_rrect(&p, rect, r, person.color.lerp_to_gamma(Color32::BLACK, 0.32), person.color.lerp_to_gamma(Color32::BLACK, 0.62));
    }
    if placeholder {
    } else if let Some(url) = &tile.stream_preview {
        paint_cover(ui, rect, url, Rounding::same(r));
        p.rect_filled(rect, r, Color32::from_black_alpha(95));
    } else if let Some(url) = &person.banner {
        paint_cover(ui, rect, url, Rounding::same(r));
        p.rect_filled(rect, r, Color32::from_black_alpha(120));
    }
    if resp.hovered() {
        p.rect_filled(rect, r, rgba(255, 255, 255, 10));
    }
    // Speaking fades in and out; nothing animates while nobody talks.
    let s = if super::REDUCED_MOTION.load(std::sync::atomic::Ordering::Relaxed) {
        f32::from(u8::from(tile.speaking))
    } else {
        ui.ctx().animate_bool_with_time(egui::Id::new(("call_speaking", tile.id.0, tile.screen)), tile.speaking, 0.16)
    };
    // Too low for a name under the avatar (it's in the tooltip).
    let low = rect.height() < 88.0;
    let show_avatar = !placeholder && (tile.preview.is_some() || tile.stream_preview.is_none() || rect.height() < 130.0);
    if show_avatar {
        let size = (rect.width().min(rect.height() * 1.6) * 0.22).clamp(40.0, 112.0).min(rect.height() * 0.5);
        let mut mid = rect.center() - vec2(0.0, rect.height() * 0.03);
        if !low {
            // Clear of the name.
            mid.y = mid.y.min(rect.bottom() - 36.0 - size / 2.0);
        }
        let av = Rect::from_center_size(mid, vec2(size, size));
        if s > 0.0 {
            super::avatar_fill(&p, av, 4.0 + 6.0 * s, VOICE_GREEN.gamma_multiply(0.16 * s));
        }
        // A thin dark ring keeps light avatars off light tiles.
        super::avatar_fill(&p, av, 3.0, Color32::from_black_alpha(70));
        paint_avatar(ui, av, person.user.as_ref().map(|u| u.avatar_or_default(if size > 64.0 { 256 } else { 128 })), &person.name);
        if s > 0.0 {
            super::avatar_stroke(&p, av, 3.0, Stroke::new(3.0_f32, VOICE_GREEN.gamma_multiply(s)));
        }
    }
    // The camera or stream, over the avatar.
    if let Some(tex) = &tile.preview {
        let sz = tex.size_vec2();
        let scale = (rect.width() / sz.x.max(1.0)).min(rect.height() / sz.y.max(1.0));
        let pic = Rect::from_center_size(rect.center(), sz * scale);
        p.rect_filled(rect, r, Color32::BLACK);
        crate::camera::image(tex, pic.size(), tile.me && !tile.screen).rounding(Rounding::same(r)).paint_at(ui, pic);
    }
    p.rect_stroke(rect, r, Stroke::new(1.0_f32, rgba(255, 255, 255, 16)));
    if s > 0.0 {
        p.rect_stroke(rect.shrink(1.0), r - 1.0, Stroke::new(2.0_f32, VOICE_GREEN.gamma_multiply(s)));
    }
    if tile.screen {
        crate::golive::paint_live(&p, pos2(rect.left() + 12.0, rect.top() + 20.0), 11.0);
        // Someone else's stream: always show "Watch Stream" on full tiles, and on hover in compact strips
        // (the pointer may be on the button beside it).
        if !tile.me && !watched && (rect.height() >= 130.0 || ui.rect_contains_pointer(rect)) {
            let (b, _, compact) = watch_button_rects(rect, tile.beside);
            p.rect_filled(b, 10.0, Color32::from_black_alpha(if resp.hovered() { 225 } else { 175 }));
            p.rect_stroke(b, 10.0, Stroke::new(1.0_f32, rgba(255, 255, 255, if resp.hovered() { 70 } else { 28 })));
            p.text(
                b.center(),
                Align2::CENTER_CENTER,
                crate::i18n::tr(if compact { "Watch" } else { "Watch Stream" }),
                bold_font(if compact { 12.0 } else { 13.0 }),
                Color32::WHITE,
            );
        }
    }
    // Name pill, bottom-left.
    let font = FontId::proportional(13.0);
    let mark = if tile.deafened { Some(crate::style::icon::DEAFENED) } else if tile.muted { Some(MIC_OFF) } else { None };
    if low && mark.is_none() {
        return resp.on_hover_text(&person.name);
    }
    let name = super::elide_text_emoji(ui, &person.name, &font, rect.width() - if mark.is_some() { 60.0 } else { 40.0 });
    let name_w = if low { 0.0 } else if name.is_empty() { 64.0 } else { super::text_emoji_width(ui, &name, &font) };
    let pill_w = (name_w + if low { 14.0 } else { 20.0 } + if mark.is_some() { 20.0 } else { 0.0 }).min(rect.width() - 20.0);
    let inset = if low { 4.0 } else { 10.0 };
    let pill = Rect::from_min_size(pos2(rect.left() + inset, rect.bottom() - 24.0 - inset), vec2(pill_w, 24.0));
    p.rect_filled(pill, 8.0, Color32::from_black_alpha(150));
    let mut x = pill.left() + 10.0;
    if let Some(glyph) = mark {
        let c = if tile.server { t.danger } else { Color32::from_rgb(0xff, 0x6b, 0x6e) };
        p.text(pos2(x + 7.0, pill.center().y), Align2::CENTER_CENTER, glyph, icon_font(13.0), c);
        x += 20.0;
    }
    if low {
        return resp.on_hover_text(&person.name);
    }
    if person.name.is_empty() {
        super::chat_placeholder::name_bar(ui, pos2(x, pill.center().y), name_w, Color32::WHITE);
        return resp;
    }
    let clip = ui.painter_at(pill.shrink2(vec2(6.0, 0.0)));
    paint_text_emoji(ui, &clip, pos2(x, pill.center().y), &name, font, Color32::WHITE);
    resp.on_hover_text(&person.name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grid_fills_the_area_with_16_9_tiles() {
        let (cols, size) = tile_grid(1, vec2(1600.0, 900.0), TILE_GAP);
        assert_eq!(cols, 1);
        assert!((size.x - MAX_TILE_W).abs() < 0.1, "a lone tile is capped");
        let (cols, size) = tile_grid(4, vec2(1000.0, 600.0), TILE_GAP);
        assert_eq!(cols, 2);
        assert!((size.x / size.y - 16.0 / 9.0).abs() < 0.01);
        let (cols, _) = tile_grid(3, vec2(1600.0, 300.0), TILE_GAP);
        assert_eq!(cols, 3, "wide areas put people side by side");
        assert_eq!(elapsed(std::time::Duration::from_secs(75)), "1:15");
        assert_eq!(elapsed(std::time::Duration::from_secs(3723)), "1:02:03");
    }

    #[test]
    fn semi_fullscreen_leaves_the_title_bar_and_either_mode_leads_to_the_other() {
        let window = Rect::from_min_size(pos2(0.0, 0.0), vec2(1600.0, 900.0));
        assert_eq!(Full::Semi.area(window), window.with_min_y(crate::ui::TITLE_BAR));
        assert_eq!(Full::Screen.area(window), window);
        assert_eq!(Full::Off.toggled(Full::Semi), Full::Semi);
        assert_eq!(Full::Semi.toggled(Full::Semi), Full::Off, "the same button again leaves");
        assert_eq!(Full::Semi.toggled(Full::Screen), Full::Screen);
        assert_eq!(Full::Screen.toggled(Full::Semi), Full::Semi);
    }

    #[test]
    fn tiles_shrink_to_a_low_row_instead_of_being_cut_off() {
        // Three tiles in the row under a stream in a small window: whole, in one row.
        let area = vec2(1410.0, 70.0);
        let (cols, size) = tile_grid(3, area, TILE_GAP);
        assert_eq!(cols, 3);
        assert!(size.y <= area.y + 0.1 && size.x >= min_tile_w(area.y) - 0.5, "drawn whole, not scrolled");
        // In a narrow window too: four people side by side, however small.
        let area = vec2(400.0, 74.0);
        let (cols, size) = tile_grid(4, area, TILE_GAP);
        assert_eq!(cols, 4);
        assert!(size.x >= min_tile_w(area.y) - 0.5, "drawn whole, not scrolled");
        // More than fit even so scroll.
        let (_, size) = tile_grid(30, area, TILE_GAP);
        assert!(size.x < min_tile_w(area.y) - 0.5);
        assert!(min_tile_w(20.0) * 9.0 / 16.0 <= 20.1, "never higher than the area");
        assert_eq!(min_tile_w(600.0), MIN_TILE_W, "a high area keeps the usual least size");
    }

    #[test]
    fn a_narrow_call_bar_moves_its_buttons_into_the_menu() {
        // The middle group is 387 px wide, a stream on the stage has five buttons.
        assert_eq!(bar_fit(1400.0, 387.0, 5, true), BarFit::All);
        assert_eq!(bar_fit(700.0, 387.0, 5, false), BarFit::Tray);
        assert_eq!(bar_fit(425.0, 387.0, 5, false), BarFit::Lean);
        assert_eq!(bar_fit(425.0, 387.0, 0, false), BarFit::All, "nothing at the right end to make room for");
        assert_eq!(bar_fit(425.0, 387.0, 0, true), BarFit::Lean, "Invite would be under the microphone");
    }

    #[test]
    fn every_row_of_tiles_is_centred() {
        // Three tiles where six would fit: as far from the left as from the right.
        assert_eq!(tile_x(0, 3, 6, 200.0), -312.0);
        assert_eq!(tile_x(2, 3, 6, 200.0) + 200.0, 312.0);
        // A full row, and the one tile left over on the next.
        assert_eq!(tile_x(0, 3, 2, 200.0), -206.0);
        assert_eq!(tile_x(2, 3, 2, 200.0), -100.0);
    }

    #[test]
    fn a_live_person_has_a_camera_tile_and_a_stream_tile() {
        let person = Rc::new(Person { user: None, name: "a".into(), color: Color32::BLACK, banner: None });
        let tile = || Tile { id: Id(5), person: person.clone(), muted: true, deafened: false, server: true, speaking: true, screen: false, stream_preview: None, preview: None, me: false, ringing: false, beside: false, stream_muted: None };
        assert_eq!(tiles_of(tile(), false).count(), 1);
        let tiles: Vec<Tile> = tiles_of(tile(), true).collect();
        assert_eq!(tiles.iter().map(|t| t.screen).collect::<Vec<_>>(), [false, true]);
        assert!(tiles[0].muted && tiles[0].speaking);
        assert!(!tiles[1].muted && !tiles[1].server && !tiles[1].speaking, "the stream's tile has no voice marks");
        assert!(Rc::ptr_eq(&tiles[0].person, &tiles[1].person), "one copy of who they are");
    }

    #[test]
    fn camera_and_stream_tiles_click_apart() {
        use TileClick::{Camera, Nothing, Profile, Stage, Watch};
        // (stream tile, watched, yours, has a picture)
        assert_eq!(tile_click(false, true, false, true), Camera, "their camera, while you watch their stream");
        assert_eq!(tile_click(false, false, false, true), Camera, "their camera, while they're live");
        assert_eq!(tile_click(false, false, true, true), Camera);
        assert_eq!(tile_click(false, false, false, false), Profile);
        assert_eq!(tile_click(true, true, false, true), Stage);
        assert_eq!(tile_click(true, false, false, false), Watch);
        assert_eq!(tile_click(true, false, true, true), Nothing);
    }

    #[test]
    fn dm_avatars_fit_narrow_calls() {
        let (size, gap) = dm_avatar_layout(500.0, 200.0, 4);
        assert_eq!(size, 80.0);
        assert_eq!(gap, 32.0);
        let (size_tight, gap_tight) = dm_avatar_layout(300.0, 200.0, 8);
        assert!(8.0 * size_tight + 7.0 * gap_tight <= 276.0 + 0.01);
    }
}

// ---- DM calls ------------------------------------------------------------------------

/// Avatar size and spacing that keep `count` participants centred inside `avail_w`.
fn dm_avatar_layout(avail_w: f32, height: f32, count: usize) -> (f32, f32) {
    let count = count.max(1);
    let usable = (avail_w - 24.0).max(32.0);
    let min_gap = 8.0_f32;
    let (base_size, max_gap) = ((height * 0.5).clamp(48.0, 80.0), 32.0);
    let max_size = ((usable - (count - 1) as f32 * min_gap) / count as f32).max(24.0);
    let size = base_size.min(max_size);
    let gap = if count > 1 { ((usable - count as f32 * size) / (count - 1) as f32).clamp(min_gap, max_gap) } else { max_gap };
    (size, gap)
}

/// How a DM participant shows in the call area.
#[derive(Clone, Copy, PartialEq)]
enum Presence {
    InCall,
    Ringing,
    Absent,
}

/// Discord's ringing animation: two rings growing out of the avatar and fading.
fn paint_ringing(ui: &Ui, p: &egui::Painter, center: egui::Pos2, radius: f32) {
    if super::REDUCED_MOTION.load(std::sync::atomic::Ordering::Relaxed) {
        p.circle_stroke(center, radius + 6.0, Stroke::new(2.0_f32, rgba(255, 255, 255, 60)));
        return;
    }
    let time = ui.input(|i| i.time);
    for k in 0..2 {
        let phase = ((time / 1.6 + f64::from(k) * 0.5) % 1.0) as f32;
        p.circle_stroke(center, radius + 2.0 + 22.0 * phase, Stroke::new(2.0_f32, Color32::WHITE.gamma_multiply(0.45 * (1.0 - phase))));
    }
    ui.ctx().request_repaint_after(std::time::Duration::from_millis(33));
}

impl LiteCord {
    /// Whether this DM / group DM call currently has any video, Go Live stream,
    /// or watched stream (used to switch the DM call panel into grid / stage mode).
    pub fn dm_call_has_video(&self, channel: Id) -> bool {
        let in_call = self.voice.as_ref().is_some_and(|v| v.channel == channel);
        if in_call && (self.watching.iter().any(|w| w.channel == channel) || self.go_live.as_ref().is_some_and(|g| g.channel == channel) || self.camera.on.is_some()) {
            return true;
        }
        self.store.voice.get(&channel).is_some_and(|users| {
            users.iter().any(|id| {
                let f = self.store.voice_flags_in(channel, *id);
                f.streaming || f.video
            })
        })
    }

    /// Discord's call area above a DM's messages: everyone in the DM (in the call, being
    /// rung, or not there), switching to video tiles / stage when someone streams or uses
    /// camera, then the call controls, or "Join Call" while you're not in it.
    pub fn dm_call_panel(&mut self, ui: &mut Ui, channel: Id) {
        let t = self.theme.clone();
        let area = ui.max_rect();
        let me = self.store.me_id();
        let in_call = self.voice.as_ref().is_some_and(|v| v.channel == channel);
        let connected = self.voice.as_ref().is_some_and(|v| v.channel == channel && v.connected);
        let there = self.store.voice.get(&channel).cloned().unwrap_or_default();
        let ringing = self.calls.get(&channel).map(|c| c.ringing.clone()).unwrap_or_default();
        let bar_h = 76.0;
        let stage = Rect::from_min_max(area.min, pos2(area.right(), area.bottom() - bar_h));
        let watched = in_call.then(|| self.focused_watch().filter(|w| w.channel == channel).map(|w| (w.streamer, w.viewers.clone()))).flatten();
        if self.dm_call_has_video(channel) {
            if let Some((streamer, viewers)) = watched {
                let hdr = Rect::from_min_size(stage.min, vec2(stage.width(), 32.0));
                let hp = ui.painter_at(hdr);
                self.paint_watching_header(ui, &hp, &t, channel, None, streamer, &viewers, hdr.left() + 12.0, hdr.right() - 12.0, hdr.center().y, false);
                hp.hline(hdr.x_range(), hdr.bottom() - 0.5, Stroke::new(1.0_f32, t.border_subtle));
                let stage_body = stage.with_min_y(hdr.bottom()).shrink2(vec2(12.0, 4.0));
                let mut tiles_area = self.watching_stage(ui, &t, stage_body);
                if tiles_area == stage_body {
                    tiles_area = self.camera_stage(ui, stage_body);
                }
                // Hidden participants leave the stream the whole stage (no strip to draw in).
                if !self.participants_hidden() {
                    self.call_tiles(ui, &t, tiles_area, channel, None, false);
                }
            } else {
                let tiles_area = self.camera_stage(ui, stage.shrink2(vec2(12.0, 8.0)));
                self.call_tiles(ui, &t, tiles_area, channel, None, false);
            }
        } else {
            // Voice-only call: centred circular avatars, speaking rings and status text.
            let mut people: Vec<(Id, Option<User>)> = Vec::new();
            if let Some(me) = me {
                people.push((me, self.store.me.clone()));
            }
            for user in self.store.channels.get(&channel).map(|c| c.recipients.clone()).unwrap_or_default() {
                if Some(user.id) != me {
                    people.push((user.id, Some(user)));
                }
            }
            for uid in &there {
                if !people.iter().any(|(id, _)| id == uid) {
                    people.push((*uid, self.store.users.get(uid).cloned()));
                }
            }
            let (size, gap) = dm_avatar_layout(stage.width(), stage.height(), people.len());
            let row_w = people.len() as f32 * size + people.len().saturating_sub(1) as f32 * gap;
            let mut x = stage.center().x - row_w / 2.0;
            let p = ui.painter_at(area);
            let mut open: Option<(User, egui::Pos2)> = None;
            let mut menu: Option<(Id, egui::Pos2)> = None;
            for (id, user) in &people {
                let is_me = Some(*id) == me;
                let presence = if (is_me && in_call) || there.contains(id) {
                    Presence::InCall
                } else if ringing.contains(id) {
                    Presence::Ringing
                } else {
                    Presence::Absent
                };
                let av = Rect::from_min_size(pos2(x, stage.center().y - size / 2.0), vec2(size, size));
                x += size + gap;
                let name = user.as_ref().map_or("?", |u| u.display_name()).to_string();
                if presence == Presence::Ringing {
                    paint_ringing(ui, &p, av.center(), size / 2.0);
                }
                paint_avatar(ui, av, user.as_ref().map(|u| u.avatar_or_default(256)), &name);
                if presence != Presence::InCall {
                    // Not in the call (yet): dimmed, as in Discord.
                    super::avatar_fill(&p, av, 0.5, Color32::from_black_alpha(if presence == Presence::Ringing { 110 } else { 170 }));
                }
                let speaking = presence == Presence::InCall && self.is_speaking(*id);
                let s = if super::REDUCED_MOTION.load(std::sync::atomic::Ordering::Relaxed) {
                    f32::from(u8::from(speaking))
                } else {
                    ui.ctx().animate_bool_with_time(egui::Id::new(("dm_call_speaking", id.0)), speaking, 0.12)
                };
                if s > 0.0 {
                    // Discord's speaking ring: 2 px of green, 2 px out from the avatar.
                    super::avatar_stroke(&p, av, 3.0, Stroke::new(2.0_f32, VOICE_GREEN.gamma_multiply(s)));
                }
                if presence == Presence::InCall {
                    let flags = self.store.voice_flags_in(channel, *id);
                    let (muted, deafened) = if is_me { (self.call_muted(), self.self_deaf) } else { (flags.muted, flags.deafened) };
                    if muted || deafened {
                        let badge = pos2(av.right() - 8.0, av.bottom() - 8.0);
                        p.circle_filled(badge, 12.0, Color32::BLACK);
                        p.circle_filled(badge, 10.0, Color32::from_rgb(0x2b, 0x2d, 0x31));
                        p.text(badge, Align2::CENTER_CENTER, if deafened { crate::style::icon::DEAFENED } else { MIC_OFF }, icon_font(11.0), Color32::from_rgb(0xf2, 0x3f, 0x43));
                    }
                }
                let resp = ui.interact(av, egui::Id::new(("dm_call_person", id.0)), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
                if let (true, Some(user)) = (resp.clicked(), user) {
                    open = Some((user.clone(), av.right_top()));
                }
                if resp.secondary_clicked() && presence == Presence::InCall {
                    menu = Some((*id, resp.interact_pointer_pos().unwrap_or(av.center())));
                }
                resp.on_hover_text(match presence {
                    Presence::InCall => name,
                    Presence::Ringing => crate::i18n::trf("{name} (ringing…)", &[("name", &name)]),
                    Presence::Absent => crate::i18n::trf("{name} (not in the call)", &[("name", &name)]),
                });
            }
            // What the call is doing, under the faces.
            let status = if in_call && !connected {
                Some(crate::i18n::tr("Connecting…").to_string())
            } else if in_call && ringing.iter().any(|r| Some(*r) != me) && there.iter().filter(|u| Some(**u) != me).count() == 0 {
                Some(crate::i18n::tr("Calling…").to_string())
            } else if in_call {
                self.voice.as_ref().and_then(|v| v.connected_at).map(|at| elapsed(at.elapsed()))
            } else if me.is_some_and(|m| ringing.contains(&m)) {
                Some(crate::i18n::tr("Incoming Call…").to_string())
            } else {
                None
            };
            if let Some(status) = status {
                p.text(pos2(stage.center().x, stage.center().y + size / 2.0 + 22.0), Align2::CENTER_CENTER, status, FontId::proportional(13.0), rgba(255, 255, 255, 170));
            }
            if let Some((uid, at)) = menu {
                self.toggle_voice_menu(super::voice_menu::VoiceMenuKind::User(uid, channel), Rect::from_min_size(at, vec2(1.0, 1.0)));
            } else if let Some((user, at)) = open {
                self.open_profile(user, None, at + vec2(12.0, 0.0));
            }
        }
        let bar = Rect::from_min_max(pos2(area.left(), area.bottom() - bar_h), area.max);
        if in_call {
            if !self.call_covered() {
                self.call_controls(ui, &t, bar, false);
            }
        } else {
            // Join Call (and Decline while it rings you).
            let rings_me = me.is_some_and(|m| ringing.contains(&m)) && !self.dismissed_calls.contains(&channel);
            let bold = bold_font(14.0);
            let (w, h, gap) = (112.0, 38.0, 12.0);
            let total = if rings_me { w * 2.0 + gap } else { w };
            let join = Rect::from_min_size(pos2(bar.center().x - total / 2.0, bar.center().y - h / 2.0), vec2(w, h));
            let jr = ui.interact(join, egui::Id::new("dm_call_join"), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
            ui.painter().rect_filled(join, 8.0, if jr.hovered() { VOICE_GREEN.lerp_to_gamma(Color32::BLACK, 0.12) } else { VOICE_GREEN });
            ui.painter().text(join.center(), Align2::CENTER_CENTER, crate::i18n::tr("Join Call"), bold.clone(), Color32::WHITE);
            if jr.clicked() {
                self.accept_call(channel);
            }
            if rings_me {
                let red = Color32::from_rgb(210, 45, 57);
                let dec = Rect::from_min_size(pos2(join.right() + gap, join.top()), vec2(w, h));
                let dr = ui.interact(dec, egui::Id::new("dm_call_decline"), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
                ui.painter().rect_filled(dec, 8.0, if dr.hovered() { red.lerp_to_gamma(Color32::BLACK, 0.15) } else { red });
                ui.painter().text(dec.center(), Align2::CENTER_CENTER, crate::i18n::tr("Decline"), bold, Color32::WHITE);
                if dr.clicked() {
                    self.decline_call(channel);
                }
            }
        }
        ui.painter().hline(area.x_range(), area.bottom() - 0.5, Stroke::new(1.0_f32, t.border_subtle));
    }

    /// Discord's incoming call box: who is calling, "Incoming Call…", decline and accept.
    /// Shown over everything unless that DM (with its own call area) is what's open.
    pub fn incoming_call_ui(&mut self, ctx: &egui::Context) {
        let Some(channel) = self.incoming_call() else { return };
        if self.current_guild.is_none() && self.current_channel == Some(channel) && !self.friends_open {
            return;
        }
        let t = self.theme.clone();
        let chan = self.store.channels.get(&channel).cloned();
        let caller = chan.as_ref().and_then(|c| {
            // Whoever is in the call already; in a 1:1 DM, the other person.
            let there = self.store.voice.get(&channel).cloned().unwrap_or_default();
            c.recipients.iter().find(|u| there.contains(&u.id)).or(c.recipients.first()).cloned()
        });
        let name = chan.as_ref().map(|c| self.store.label(c)).unwrap_or_else(|| crate::i18n::tr("Unknown").into());
        let (mut accept, mut decline) = (false, false);
        egui::Area::new(egui::Id::new("incoming_call")).order(Order::Foreground).anchor(Align2::CENTER_CENTER, vec2(0.0, 0.0)).show(ctx, |ui| {
            egui::Frame::none()
                .fill(t.bg_floating)
                .rounding(12.0)
                .stroke(Stroke::new(1.0_f32, t.border_subtle))
                .shadow(egui::epaint::Shadow { offset: vec2(0.0, 8.0), blur: 28.0, spread: 0.0, color: Color32::from_black_alpha(140) })
                .show(ui, |ui| {
                    let (rect, _) = ui.allocate_exact_size(vec2(232.0, 286.0), Sense::hover());
                    let p = ui.painter_at(rect);
                    let av = Rect::from_center_size(pos2(rect.center().x, rect.top() + 80.0), vec2(80.0, 80.0));
                    paint_ringing(ui, &p, av.center(), 40.0);
                    paint_avatar(ui, av, caller.as_ref().map(|u| u.avatar_or_default(256)), &name);
                    let clip = ui.painter_at(rect.shrink2(vec2(12.0, 0.0)));
                    let w = clip.layout_no_wrap(name.clone(), bold_font(20.0), t.header_primary).size().x.min(rect.width() - 24.0);
                    paint_text_emoji(ui, &clip, pos2(rect.center().x - w / 2.0, av.bottom() + 34.0), &name, bold_font(20.0), t.header_primary);
                    p.text(pos2(rect.center().x, av.bottom() + 60.0), Align2::CENTER_CENTER, crate::i18n::tr("Incoming Call…"), FontId::proportional(14.0), t.text_muted);
                    let y = rect.bottom() - 48.0;
                    let red = Color32::from_rgb(210, 45, 57);
                    let no = Rect::from_center_size(pos2(rect.center().x - 40.0, y), vec2(56.0, 56.0));
                    let yes = Rect::from_center_size(pos2(rect.center().x + 40.0, y), vec2(56.0, 56.0));
                    let nr = ui.interact(no, egui::Id::new("incoming_call_decline"), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
                    let yr = ui.interact(yes, egui::Id::new("incoming_call_accept"), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
                    p.circle_filled(no.center(), 28.0, if nr.hovered() { red.lerp_to_gamma(Color32::BLACK, 0.15) } else { red });
                    p.text(no.center(), Align2::CENTER_CENTER, crate::style::icon::CLOSE, icon_font(20.0), Color32::WHITE);
                    p.circle_filled(yes.center(), 28.0, if yr.hovered() { VOICE_GREEN.lerp_to_gamma(Color32::BLACK, 0.12) } else { VOICE_GREEN });
                    p.text(yes.center(), Align2::CENTER_CENTER, crate::style::icon::PHONE_CALL, icon_font(24.0), Color32::WHITE);
                    decline = nr.on_hover_text(crate::i18n::tr("Decline")).clicked();
                    accept = yr.on_hover_text(crate::i18n::tr("Join Call")).clicked();
                });
        });
        if accept {
            self.accept_call(channel);
        } else if decline {
            self.decline_call(channel);
        }
    }
}
