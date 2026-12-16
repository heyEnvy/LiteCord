//! The layout editor (the title bar's layout button): drag the server list,
//! the channel list, the member list or the user panel to a side of the
//! window, click one to send it to the other side, and drag the lists'
//! edges to resize them. Each part snaps to a side: nothing floats over the
//! chat. Saved in prefs.json (`features::Layout`).

use super::button::{Button, Size};
use crate::app::LiteCord;
use crate::features::{Edge, Layout};
use crate::style::bold_font;
use eframe::egui::{self, pos2, vec2, Align2, Color32, CursorIcon, Frame, Id, Margin, Order, Pos2, Rect, Rangef, Sense, SidePanel, Stroke};

/// The member list's width range while it's dragged.
pub const MEMBERS_MIN: f32 = 240.0;
pub const MEMBERS_MAX: f32 = 420.0;

/// A side panel on the window's right, or its left.
pub fn side_panel(right: bool, id: impl Into<Id>) -> SidePanel {
    if right {
        SidePanel::right(id)
    } else {
        SidePanel::left(id)
    }
}

/// A part of the window that moves.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Part {
    Servers,
    Channels,
    /// The member list, a group's members or a DM's profile: what sits
    /// beside the chat, under its header.
    Members,
    UserPanel,
}

impl Part {
    fn name(self) -> &'static str {
        match self {
            Part::Servers => "Server List",
            Part::Channels => "Channel List",
            Part::Members => "Member List",
            Part::UserPanel => "User Panel",
        }
    }
}

/// Where the window's parts are, this frame.
#[derive(Clone, Copy, Debug)]
pub struct Places {
    pub screen: Rect,
    /// The server list, with BetterFolders' column beside it.
    pub servers: Rect,
    /// The channel list (None while it's hidden).
    pub channels: Option<Rect>,
    pub chat: Rect,
    pub user_panel: Option<Rect>,
}

/// The layout after `part` is dropped at `p`: on the side of the window (or
/// of the chat, or top or bottom) the pointer is on. A list dropped on the
/// other list's side goes on the outside of it when let go nearer the
/// window's edge than that list's middle. The server list let go in the
/// window's top or bottom fifth becomes a row across it there.
pub fn dropped(part: Part, p: Pos2, lay: &Layout, at: &Places) -> Layout {
    let mut l = lay.clone();
    match part {
        Part::Servers if (p.y - at.screen.center().y).abs() > at.screen.height() * 0.3 => {
            l.servers_across = Some(if p.y < at.screen.center().y { Edge::Top } else { Edge::Bottom });
        }
        Part::Servers | Part::Channels => {
            if part == Part::Servers {
                l.servers_across = None;
            }
            let right = p.x > at.screen.center().x;
            // (A server row across the window is beside neither side.)
            let (other, other_right) = if part == Part::Servers {
                (at.channels.map(|r| r.x_range()), lay.channels_right)
            } else {
                (Some(at.servers.x_range()).filter(|_| lay.servers_across.is_none()), lay.servers_right)
            };
            let outside = other.filter(|_| other_right == right).map(|span| if right { p.x > span.center() } else { p.x < span.center() });
            if part == Part::Servers {
                l.servers_right = right;
                if let Some(outside) = outside {
                    l.channels_outside = !outside;
                }
            } else {
                l.channels_right = right;
                if let Some(outside) = outside {
                    l.channels_outside = outside;
                }
            }
        }
        Part::Members => l.members_left = p.x < at.chat.center().x,
        Part::UserPanel => l.user_panel_top = p.y < at.screen.center().y,
    }
    l
}

/// The layout after `part` is clicked: it goes to the other side.
pub fn flipped(part: Part, lay: &Layout) -> Layout {
    let mut l = lay.clone();
    match part {
        Part::Servers => match l.servers_across {
            Some(Edge::Top) => l.servers_across = Some(Edge::Bottom),
            Some(Edge::Bottom) => l.servers_across = Some(Edge::Top),
            None => l.servers_right = !l.servers_right,
        },
        Part::Channels => l.channels_right = !l.channels_right,
        Part::Members => l.members_left = !l.members_left,
        Part::UserPanel => l.user_panel_top = !l.user_panel_top,
    }
    l
}

/// Where `part` (now at `rect`) lands under the layout `to`, roughly: shown
/// while it's dragged.
pub fn landing(part: Part, rect: Rect, to: &Layout, at: &Places) -> Rect {
    let s = at.screen;
    // A list against the window's edge, or against the other list there.
    let column = |right: bool, inset: f32| {
        let x = if right { s.right() - inset - rect.width() } else { s.left() + inset };
        Rect::from_x_y_ranges(Rangef::new(x, x + rect.width()), rect.y_range())
    };
    match part {
        Part::Servers => match to.servers_across {
            Some(edge) => {
                let y = if edge == Edge::Top { s.top() + super::TITLE_BAR } else { s.bottom() - super::GUILD_BAR };
                Rect::from_min_size(pos2(s.left(), y), vec2(s.width(), super::GUILD_BAR))
            }
            None => {
                let inset = at.channels.filter(|_| to.channels_first()).map_or(0.0, |c| c.width());
                // (Coming from a row: a column under the title bar.)
                let col = if rect.height() >= rect.width() { rect } else { Rect::from_min_max(pos2(rect.left(), s.top() + super::TITLE_BAR), pos2(rect.left() + super::GUILD_BAR, s.bottom())) };
                let x = if to.servers_right { s.right() - inset - col.width() } else { s.left() + inset };
                Rect::from_x_y_ranges(Rangef::new(x, x + col.width()), col.y_range())
            }
        },
        Part::Channels => {
            let inset = if to.lists_together() && !to.channels_outside { at.servers.width() } else { 0.0 };
            column(to.channels_right, inset)
        }
        Part::Members => {
            let x = if to.members_left { at.chat.left() } else { at.chat.right() - rect.width() };
            Rect::from_x_y_ranges(Rangef::new(x, x + rect.width()), rect.y_range())
        }
        Part::UserPanel => {
            let (top, bottom) = at.channels.map_or((s.top(), s.bottom()), |c| (c.top(), c.bottom()));
            let y = if to.user_panel_top { top + 8.0 } else { bottom - 8.0 - rect.height() };
            Rect::from_x_y_ranges(rect.x_range(), Rangef::new(y, y + rect.height()))
        }
    }
}

/// The floating user panel: 8 px in from the edges of the lists it floats
/// over (the channel list, and the server list when it's beside it), at
/// least 200 wide (growing toward the chat), over their top or bottom.
pub fn user_panel_rect(lay: &Layout, channels: Rect, servers: Rect, screen: Rect, height: f32) -> Rect {
    let span = if lay.lists_together() { channels.union(servers) } else { channels };
    let w = (span.width() - 16.0).max(200.0);
    let x = if lay.channels_right { span.right() - 8.0 - w } else { span.left() + 8.0 };
    // (Above a server row along the window's bottom: the list's bottom.)
    let y = if lay.user_panel_top { channels.top() + 8.0 } else { channels.bottom().min(screen.bottom()) - 8.0 - height };
    Rect::from_min_size(pos2(x, y), vec2(w, height))
}

/// A list's outline in the layout editor: it stops at the user panel over it.
/// Only a panel that overlaps it counts: a server row along the bottom has
/// the panel above it, beside it (trimmed to that, it was gone, so it
/// couldn't be dragged or clicked).
fn beside_panel(r: Rect, panel: Option<Rect>, panel_top: bool) -> Rect {
    match panel {
        Some(p) if p.intersects(r) => {
            if panel_top {
                r.with_min_y(r.top().max(p.bottom() + 4.0))
            } else {
                r.with_max_y(r.bottom().min(p.top() - 4.0))
            }
        }
        _ => r,
    }
}

/// `outer` without `hole`: the rects (up to four) around it.
pub fn around(outer: Rect, hole: Option<Rect>) -> Vec<Rect> {
    let Some(h) = hole.map(|h| h.intersect(outer)).filter(|h| h.is_positive()) else { return vec![outer] };
    [
        Rect::from_min_max(outer.min, pos2(outer.right(), h.top())),
        Rect::from_min_max(pos2(outer.left(), h.bottom()), outer.max),
        Rect::from_min_max(pos2(outer.left(), h.top()), pos2(h.left(), h.bottom())),
        Rect::from_min_max(pos2(h.right(), h.top()), pos2(outer.right(), h.bottom())),
    ]
    .into_iter()
    .filter(|r| r.is_positive())
    .collect()
}

impl LiteCord {
    /// The layout editor over the window: each part outlined with its name,
    /// dragged to a side or clicked to send it to the other; a bar with
    /// Reset and Done. Esc is Done too.
    pub(crate) fn layout_editor_ui(&mut self, ctx: &egui::Context, at: Places) {
        let t = self.theme.clone();
        let lay = self.prefs.window.layout.clone();
        let width = lay.members_width.clamp(MEMBERS_MIN, MEMBERS_MAX);
        // Not open here (no server channel shown): where it would be.
        let members = self.aside_rect.unwrap_or_else(|| {
            let x = if lay.members_left { at.chat.left() } else { at.chat.right() - width };
            Rect::from_min_size(pos2(x, at.chat.top() + super::HEADER), vec2(width, (at.chat.height() - super::HEADER).max(0.0)))
        });
        let mut parts = vec![(Part::Servers, beside_panel(at.servers, at.user_panel, lay.user_panel_top))];
        parts.extend(at.channels.map(|r| (Part::Channels, beside_panel(r, at.user_panel, lay.user_panel_top))));
        parts.push((Part::Members, members));
        parts.extend(at.user_panel.map(|r| (Part::UserPanel, r)));

        let mut changed = None;
        for (part, rect) in parts {
            let shown = rect.shrink(4.0);
            if shown.width() < 16.0 || shown.height() < 16.0 {
                continue;
            }
            let resp = egui::Area::new(Id::new(("layout_part", part)))
                .order(Order::Foreground)
                .fixed_pos(shown.min)
                .constrain(false)
                .show(ctx, |ui| {
                    let resp = ui.allocate_rect(shown, Sense::click_and_drag());
                    let hot = resp.hovered() || resp.dragged() || resp.has_focus();
                    let p = ui.painter();
                    p.rect(shown, 8.0, t.accent.gamma_multiply(if hot { 0.30 } else { 0.16 }), Stroke::new(2.0_f32, t.accent));
                    name_tag(p, &t, shown.center(), part, shown.width() - 8.0);
                    resp
                })
                .inner;
            let side = match (part, &lay) {
                (Part::Servers, l) if l.servers_across == Some(Edge::Top) => "top",
                (Part::Servers, l) if l.servers_across == Some(Edge::Bottom) => "bottom",
                (Part::Servers, l) if l.servers_right => "right",
                (Part::Channels, l) if l.channels_right => "right",
                (Part::Members, l) if l.members_left => "left",
                (Part::UserPanel, l) if l.user_panel_top => "top",
                (Part::UserPanel, _) => "bottom",
                (Part::Members, _) => "right",
                _ => "left",
            };
            super::a11y(&resp, egui::WidgetType::Button, crate::i18n::trf("{part}, on the {side}: drag it to a side, or press to move it across", &[("part", &crate::i18n::tr(part.name())), ("side", &crate::i18n::tr(side))]));
            let resp = resp.on_hover_cursor(CursorIcon::Grab);
            if resp.dragged() || resp.drag_stopped() {
                ctx.set_cursor_icon(CursorIcon::Grabbing);
                let Some(p) = ctx.pointer_interact_pos() else { continue };
                let to = dropped(part, p, &lay, &at);
                if resp.drag_stopped() {
                    changed = Some(to);
                } else {
                    let painter = ctx.layer_painter(egui::LayerId::new(Order::Tooltip, Id::new("layout_landing")));
                    let land = landing(part, rect, &to, &at).shrink(4.0);
                    painter.rect(land, 8.0, t.accent.gamma_multiply(0.35), Stroke::new(2.0_f32, t.accent));
                    name_tag(&painter, &t, p, part, 200.0);
                }
            } else if resp.clicked() {
                changed = Some(flipped(part, &lay));
            }
        }

        let mut done = ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
        let mut reset = false;
        // Over the chat beside the member list, so it covers no part, and
        // wrapped to fit there.
        let free = if lay.members_left { at.chat.with_min_x(members.right()) } else { at.chat.with_max_x(members.left()) };
        egui::Area::new(Id::new("layout_bar"))
            .order(Order::Foreground)
            .pivot(Align2::CENTER_TOP)
            .fixed_pos(pos2(free.center().x, free.top() + super::HEADER + 12.0))
            .show(ctx, |ui| {
                Frame::none()
                    .fill(t.bg_floating)
                    .rounding(8.0)
                    .stroke(Stroke::new(1.0_f32, t.border_subtle))
                    .shadow(egui::epaint::Shadow { offset: vec2(0.0, 4.0), blur: 12.0, spread: 0.0, color: Color32::from_black_alpha(90) })
                    .inner_margin(Margin::symmetric(14.0, 10.0))
                    .show(ui, |ui| {
                        ui.set_max_width((free.width() - 52.0).clamp(220.0, 440.0));
                        ui.add(egui::Label::new(egui::RichText::new(crate::i18n::tr("Drag a part to a side of the window, or click it to move it across. Drag a list's edge to resize it.")).size(14.0).color(t.text_normal)).wrap());
                        ui.add_space(8.0);
                        ui.horizontal(|ui| {
                            reset = Button::secondary("Reset").size(Size::Sm).show(ui, &t).clicked();
                            done |= Button::primary("Done").size(Size::Sm).show(ui, &t).clicked();
                        });
                    });
            });

        if reset {
            self.prefs.window.sidebar_width = super::SIDEBAR_DEFAULT;
            changed = Some(Layout::default());
        }
        if let Some(l) = changed {
            self.prefs.window.layout = l;
            crate::features::save_prefs(self.config_dir.as_deref(), &self.prefs);
        }
        if done {
            self.layout_editing = false;
        }
    }
}

/// A part's name on a dark tag, centred on `at`.
fn name_tag(p: &egui::Painter, t: &crate::style::Theme, at: Pos2, part: Part, max_w: f32) {
    let galley = p.layout(crate::i18n::tr(part.name()).to_string(), bold_font(13.0), t.header_primary, max_w.max(40.0) - 12.0);
    let tag = Rect::from_center_size(at, galley.size() + vec2(12.0, 8.0));
    p.rect_filled(tag, 6.0, t.bg_floating);
    p.galley(tag.center() - galley.size() / 2.0, galley, t.header_primary);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn places() -> Places {
        // Discord's layout in a 1280 x 800 window: servers 0–72, channels
        // 72–375, chat 375–1280.
        Places {
            screen: Rect::from_min_max(pos2(0.0, 0.0), pos2(1280.0, 800.0)),
            servers: Rect::from_min_max(pos2(0.0, 32.0), pos2(72.0, 800.0)),
            channels: Some(Rect::from_min_max(pos2(72.0, 32.0), pos2(375.0, 800.0))),
            chat: Rect::from_min_max(pos2(375.0, 32.0), pos2(1280.0, 800.0)),
            user_panel: None,
        }
    }

    #[test]
    fn the_default_is_discords_layout() {
        let l = Layout::default();
        assert!(!l.servers_right && !l.channels_right && !l.channels_outside && !l.members_left && !l.user_panel_top);
        assert_eq!(l.members_width, super::super::MEMBERS);
        assert!(l.lists_together() && !l.channels_first());
        // An older prefs.json (no layout keys) reads as the default.
        let old: crate::features::LocalPrefs = serde_json::from_value(serde_json::json!({ "zoom": 1.2, "sidebar_width": 340.0 })).unwrap();
        assert_eq!(old.window.layout, l);
    }

    #[test]
    fn a_list_snaps_to_the_side_it_is_dropped_on() {
        let (l, at) = (Layout::default(), places());
        // The server list to the right: the lists are apart.
        let to = dropped(Part::Servers, pos2(1100.0, 400.0), &l, &at);
        assert!(to.servers_right && !to.channels_right && !to.lists_together());
        // The channel list to the right.
        let to = dropped(Part::Channels, pos2(1200.0, 400.0), &l, &at);
        assert!(to.channels_right && !to.servers_right);
        // Dropped on the server list's side, nearer the edge than its middle: outside it.
        let to = dropped(Part::Channels, pos2(20.0, 400.0), &l, &at);
        assert!(!to.channels_right && to.channels_outside && to.channels_first());
        // ...and past its middle: inside it, as before.
        let to = dropped(Part::Channels, pos2(60.0, 400.0), &to, &at);
        assert!(!to.channels_outside);
        // The server list dropped past the channel list's middle: inside it.
        let to = dropped(Part::Servers, pos2(300.0, 400.0), &l, &at);
        assert!(!to.servers_right && to.channels_outside);
        // With the channel list hidden, only the side changes.
        let hidden = Places { channels: None, ..at };
        let to = dropped(Part::Servers, pos2(1100.0, 400.0), &l, &hidden);
        assert!(to.servers_right && !to.channels_outside);
    }

    #[test]
    fn the_member_list_and_user_panel_snap_too() {
        let (l, at) = (Layout::default(), places());
        assert!(dropped(Part::Members, pos2(500.0, 400.0), &l, &at).members_left);
        assert!(!dropped(Part::Members, pos2(1000.0, 400.0), &l, &at).members_left);
        assert!(dropped(Part::UserPanel, pos2(100.0, 100.0), &l, &at).user_panel_top);
        assert!(!dropped(Part::UserPanel, pos2(100.0, 700.0), &l, &at).user_panel_top);
        // A click sends a part across, and back.
        for part in [Part::Servers, Part::Channels, Part::Members, Part::UserPanel] {
            assert_ne!(flipped(part, &l), l);
            assert_eq!(flipped(part, &flipped(part, &l)), l);
        }
    }

    #[test]
    fn a_dragged_list_shows_where_it_lands() {
        let (l, at) = (Layout::default(), places());
        let servers = at.servers;
        let to = dropped(Part::Servers, pos2(1100.0, 400.0), &l, &at);
        assert_eq!(landing(Part::Servers, servers, &to, &at).x_range(), Rangef::new(1208.0, 1280.0));
        // Inside the channel list: past its width from the edge.
        let to = dropped(Part::Servers, pos2(300.0, 400.0), &l, &at);
        assert_eq!(landing(Part::Servers, servers, &to, &at).x_range(), Rangef::new(303.0, 375.0));
    }

    #[test]
    fn the_user_panel_floats_over_the_lists_it_is_with() {
        let at = places();
        let (channels, screen) = (at.channels.unwrap(), at.screen);
        // Discord's: 8 px in from the window's left and the channel list's right.
        let r = user_panel_rect(&Layout::default(), channels, at.servers, screen, 58.0);
        assert_eq!(r, Rect::from_min_size(pos2(8.0, 800.0 - 8.0 - 58.0), vec2(375.0 - 16.0, 58.0)));
        // Lists apart: over the channel list alone, at least 200 wide.
        let apart = Layout { servers_right: true, ..Default::default() };
        let narrow = Rect::from_min_max(pos2(0.0, 32.0), pos2(192.0, 800.0));
        assert_eq!(user_panel_rect(&apart, narrow, at.servers, screen, 58.0).x_range(), Rangef::new(8.0, 208.0));
        // On the right, it grows to the left; at the top, under the list's top.
        let right = Layout { channels_right: true, servers_right: true, user_panel_top: true, ..Default::default() };
        let c = Rect::from_min_max(pos2(905.0, 32.0), pos2(1208.0, 800.0));
        let s = Rect::from_min_max(pos2(1208.0, 32.0), pos2(1280.0, 800.0));
        assert_eq!(user_panel_rect(&right, c, s, screen, 58.0), Rect::from_min_size(pos2(913.0, 40.0), vec2(1280.0 - 905.0 - 16.0, 58.0)));
    }

    #[test]
    fn the_server_list_becomes_a_row_at_the_top_or_bottom() {
        let (l, at) = (Layout::default(), places());
        // Let go in the window's top fifth: a row under the title bar.
        let top = dropped(Part::Servers, pos2(600.0, 100.0), &l, &at);
        assert_eq!(top.servers_across, Some(Edge::Top));
        assert!(!top.lists_together() && !top.channels_first());
        assert_eq!(landing(Part::Servers, at.servers, &top, &at), Rect::from_min_size(pos2(0.0, 32.0), vec2(1280.0, 72.0)));
        // ...or its bottom fifth: along the bottom.
        let bottom = dropped(Part::Servers, pos2(600.0, 700.0), &l, &at);
        assert_eq!(bottom.servers_across, Some(Edge::Bottom));
        // A click swaps top and bottom; a drop to a side makes it a column again.
        assert_eq!(flipped(Part::Servers, &top), bottom);
        assert_eq!(flipped(Part::Servers, &bottom), top);
        let row = Rect::from_min_size(pos2(0.0, 32.0), vec2(1280.0, 72.0));
        let side = dropped(Part::Servers, pos2(1100.0, 400.0), &top, &at);
        assert!(side.servers_across.is_none() && side.servers_right);
        assert_eq!(landing(Part::Servers, row, &side, &at), Rect::from_min_max(pos2(1208.0, 32.0), pos2(1280.0, 800.0)));
        // The channel list moves alone: the row is beside neither side.
        let c = dropped(Part::Channels, pos2(20.0, 400.0), &top, &at);
        assert!(!c.channels_right && !c.channels_outside);
        // Over a row along the bottom, the user panel sits on the list's bottom.
        let channels = Rect::from_min_max(pos2(0.0, 32.0), pos2(303.0, 728.0));
        assert_eq!(user_panel_rect(&bottom, channels, at.servers, at.screen, 58.0).bottom(), 720.0);
        // In the editor that row keeps its whole outline (the user panel is
        // above it, not over it), so it can still be dragged and clicked; a
        // list the panel floats over stops at the panel.
        let panel = user_panel_rect(&bottom, channels, at.servers, at.screen, 58.0);
        let along_bottom = Rect::from_min_max(pos2(0.0, 728.0), pos2(1280.0, 800.0));
        assert_eq!(beside_panel(along_bottom, Some(panel), false), along_bottom);
        assert_eq!(beside_panel(channels, Some(panel), false), channels.with_max_y(panel.top() - 4.0));
        let below_row = Rect::from_min_max(pos2(0.0, 104.0), pos2(303.0, 800.0));
        let panel_top = user_panel_rect(&Layout { user_panel_top: true, ..top.clone() }, below_row, at.servers, at.screen, 58.0);
        assert_eq!(beside_panel(row, Some(panel_top), true), row);
        // Saved as "top" / "bottom" in prefs.json, read back the same.
        let saved = serde_json::to_value(&top).unwrap();
        assert_eq!(saved["layout_servers_across"], "top");
        assert_eq!(serde_json::from_value::<Layout>(saved).unwrap(), top);
    }

    #[test]
    fn around_a_hole_covers_the_rest() {
        let outer = Rect::from_min_max(pos2(0.0, 0.0), pos2(100.0, 100.0));
        assert_eq!(around(outer, None), vec![outer]);
        let hole = Rect::from_min_max(pos2(10.0, 80.0), pos2(50.0, 120.0));
        let parts = around(outer, Some(hole));
        let area: f32 = parts.iter().map(|r| r.area()).sum();
        assert_eq!(area, 100.0 * 100.0 - 40.0 * 20.0);
        assert!(parts.iter().all(|r| !r.intersects(hole.shrink(0.1))));
    }
}
