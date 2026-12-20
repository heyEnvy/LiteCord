//! Custom HSV + hex colour picker for LiteCord.
//!
//! Replaces egui's built-in `color_edit_button_srgb` / `color_picker_color32`:
//! - Opens at `Order::Tooltip` (with sublayer pairing when hosted in a Tooltip
//!   dialog) so pointer clicks and drags never leak into controls underneath.
//! - Keeps HSV state in `ctx.data` across frames so dragging into black, white,
//!   or grey preserves hue/saturation and never snaps.
//! - Only closes on a fresh press outside the popup while not dragging, so
//!   holding and dragging past the edge of the SV square or hue bar stays smooth.

use crate::style::{icon, overlay, Theme};
use eframe::egui::{
    self, pos2, vec2, Align, Color32, CursorIcon, FontId, Frame, Key, Layout, Mesh, Order, Pos2, Rect, Response, Sense, Shadow, Shape, Stroke, TextEdit, Ui,
    UiKind,
};

const PICKER_W: f32 = 244.0;
const SV_H: f32 = 156.0;
const HUE_HIT_H: f32 = 20.0;
const HUE_BAR_H: f32 = 12.0;

#[derive(Clone, Debug)]
struct PickerState {
    h: f32,
    s: f32,
    v: f32,
    last_rgb: [u8; 3],
    hex_buf: String,
    copied_until: f64,
}

impl PickerState {
    fn from_rgb(rgb: [u8; 3]) -> Self {
        let (h, s, v) = srgb_to_hsv(rgb);
        Self { h, s, v, last_rgb: rgb, hex_buf: format_hex(rgb), copied_until: 0.0 }
    }

    fn sync_from_external(&mut self, rgb: [u8; 3], hex_focused: bool) {
        if rgb != self.last_rgb {
            let (h, s, v) = srgb_to_hsv(rgb);
            // Preserve hue/saturation when moving through black, white, or grey.
            if s > 0.0 && v > 0.0 {
                self.h = h;
            }
            if v > 0.0 {
                self.s = s;
            }
            self.v = v;
            self.last_rgb = rgb;
            if !hex_focused {
                self.hex_buf = format_hex(rgb);
            }
        }
    }
}

/// Converts sRGB `[r, g, b]` to HSV `(h, s, v)` with each component in `0.0..=1.0`.
pub fn srgb_to_hsv(rgb: [u8; 3]) -> (f32, f32, f32) {
    let r = rgb[0] as f32 / 255.0;
    let g = rgb[1] as f32 / 255.0;
    let b = rgb[2] as f32 / 255.0;
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let d = max - min;
    let h = if d <= 1e-6 {
        0.0
    } else if (max - r).abs() <= 1e-6 {
        ((g - b) / d).rem_euclid(6.0) / 6.0
    } else if (max - g).abs() <= 1e-6 {
        (((b - r) / d) + 2.0) / 6.0
    } else {
        (((r - g) / d) + 4.0) / 6.0
    };
    let s = if max <= 1e-6 { 0.0 } else { d / max };
    (h.clamp(0.0, 1.0), s.clamp(0.0, 1.0), max.clamp(0.0, 1.0))
}

/// Converts HSV `(h, s, v)` in `0.0..=1.0` to sRGB `[r, g, b]`.
pub fn hsv_to_srgb(h: f32, s: f32, v: f32) -> [u8; 3] {
    let h = h.rem_euclid(1.0) * 6.0;
    let s = s.clamp(0.0, 1.0);
    let v = v.clamp(0.0, 1.0);
    let c = v * s;
    let x = c * (1.0 - ((h % 2.0) - 1.0).abs());
    let m = v - c;
    let (r, g, b) = match h.floor() as i32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    let to_u8 = |f: f32| ((f + m).clamp(0.0, 1.0) * 255.0).round() as u8;
    [to_u8(r), to_u8(g), to_u8(b)]
}

/// Formats `[r, g, b]` as `#RRGGBB` (uppercase).
pub fn format_hex(rgb: [u8; 3]) -> String {
    format!("#{:02X}{:02X}{:02X}", rgb[0], rgb[1], rgb[2])
}

/// Parses `#RRGGBB`, `RRGGBB`, `#RGB`, or `RGB` into `[r, g, b]`.
pub fn parse_hex(input: &str) -> Option<[u8; 3]> {
    let s = input.trim().strip_prefix('#').unwrap_or(input.trim());
    if !s.is_ascii() {
        return None;
    }
    match s.len() {
        6 => {
            let r = u8::from_str_radix(&s[0..2], 16).ok()?;
            let g = u8::from_str_radix(&s[2..4], 16).ok()?;
            let b = u8::from_str_radix(&s[4..6], 16).ok()?;
            Some([r, g, b])
        }
        3 => {
            let r = u8::from_str_radix(&s[0..1], 16).ok()?;
            let g = u8::from_str_radix(&s[1..2], 16).ok()?;
            let b = u8::from_str_radix(&s[2..3], 16).ok()?;
            Some([r * 17, g * 17, b * 17])
        }
        _ => None,
    }
}

fn color_of(rgb: [u8; 3]) -> Color32 {
    Color32::from_rgb(rgb[0], rgb[1], rgb[2])
}

/// Computes the popup top-left position anchored to `button`, flipping left/up
/// to stay inside `screen`.
fn popup_pos(button: Rect, screen: Rect, popup_size: egui::Vec2) -> Pos2 {
    const PAD: f32 = 8.0;
    const GAP: f32 = 6.0;
    let x = if button.left() + popup_size.x <= screen.right() - PAD {
        button.left()
    } else {
        (button.right() - popup_size.x).max(screen.left() + PAD)
    };
    let y = if button.bottom() + GAP + popup_size.y <= screen.bottom() - PAD {
        button.bottom() + GAP
    } else if button.top() - GAP - popup_size.y >= screen.top() + PAD {
        button.top() - GAP - popup_size.y
    } else {
        (screen.bottom() - PAD - popup_size.y).max(screen.top() + PAD)
    };
    pos2(x, y)
}

/// Swatch button that opens a floating HSV + hex colour picker popup.
///
/// Drop-in replacement for `egui::color_picker::color_edit_button_srgb`.
pub fn color_edit_button_srgb(ui: &mut Ui, srgb: &mut [u8; 3]) -> Response {
    let t = super::select::theme(ui.ctx());
    let size = ui.spacing().interact_size;
    let (rect, mut resp) = ui.allocate_exact_size(size, Sense::click());
    resp = resp.on_hover_cursor(CursorIcon::PointingHand);
    let popup_id = resp.id.with("color_picker_popup");
    let was_open = ui.memory(|m| m.is_popup_open(popup_id));
    if resp.clicked() {
        ui.memory_mut(|m| m.toggle_popup(popup_id));
    }
    let open = ui.memory(|m| m.is_popup_open(popup_id));

    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        let r = if super::ui_theme::current().pills() { 8.0 } else { 6.0 };
        p.rect_filled(rect, r, color_of(*srgb));
        if open {
            p.rect_stroke(rect.shrink(1.0), (r - 1.0).max(2.0), Stroke::new(2.0_f32, t.accent));
        } else if resp.hovered() {
            p.rect_stroke(rect.shrink(0.5), r, Stroke::new(1.5_f32, Color32::from_white_alpha(150)));
        } else {
            p.rect_stroke(rect.shrink(0.5), r, Stroke::new(1.0_f32, overlay(0.24)));
        }
    }

    if !open {
        return resp;
    }

    let ctx = ui.ctx().clone();
    let screen = ctx.screen_rect();
    let known_size = ctx.memory(|m| m.area_rect(popup_id)).map_or(vec2(PICKER_W + 24.0, 244.0), |r| r.size());
    let pos = popup_pos(rect, screen, known_size);
    let order = ui.layer_id().order.max(Order::Tooltip);

    let mut changed = false;
    let mut dragging = false;
    let area = egui::Area::new(popup_id)
        .kind(UiKind::Picker)
        .order(order)
        .fixed_pos(pos)
        .constrain(true)
        .interactable(true)
        .show(&ctx, |ui| {
            Frame::none()
                .fill(t.bg_floating)
                .stroke(Stroke::new(1.0_f32, t.border_subtle))
                .rounding(10.0)
                .shadow(Shadow { offset: vec2(0.0, 8.0), blur: 24.0, spread: 0.0, color: Color32::from_black_alpha(72) })
                .inner_margin(12.0)
                .show(ui, |ui| {
                    ui.set_width(PICKER_W);
                    let (c, d) = color_picker_inner(ui, &t, popup_id, srgb, PICKER_W);
                    changed = c;
                    dragging = d;
                });
        });

    if ui.layer_id().order == order {
        ctx.set_sublayer(ui.layer_id(), area.response.layer_id);
    }
    if changed {
        resp.mark_changed();
    }

    let pressed_outside = was_open
        && ctx.input(|i| {
            i.pointer.primary_pressed() && i.pointer.interact_pos().is_some_and(|p| !area.response.rect.contains(p) && !rect.contains(p))
        });
    if (!dragging && pressed_outside) || ctx.input(|i| i.key_pressed(Key::Escape)) {
        ui.memory_mut(|m| m.close_popup());
    }

    resp
}

/// Inline HSV + hex colour picker (returns `true` when `srgb` changed).
pub fn color_picker_srgb(ui: &mut Ui, id_salt: impl std::hash::Hash, srgb: &mut [u8; 3]) -> bool {
    let t = super::select::theme(ui.ctx());
    let id = ui.make_persistent_id(id_salt);
    let w = ui.available_width().clamp(180.0, PICKER_W);
    let (changed, _) = color_picker_inner(ui, &t, id, srgb, w);
    changed
}

fn color_picker_inner(ui: &mut Ui, t: &Theme, state_id: egui::Id, srgb: &mut [u8; 3], width: f32) -> (bool, bool) {
    let hex_id = state_id.with("hex_input");
    let hex_focused = ui.memory(|m| m.has_focus(hex_id));
    let mut state = ui.ctx().data(|d| d.get_temp::<PickerState>(state_id)).unwrap_or_else(|| PickerState::from_rgb(*srgb));
    state.sync_from_external(*srgb, hex_focused);

    let mut changed = false;
    let mut dragging = false;

    // 1. 2D Saturation / Value square
    let (sq, sq_resp) = ui.allocate_exact_size(vec2(width, SV_H), Sense::click_and_drag());
    let sq_active = sq_resp.dragged() || sq_resp.is_pointer_button_down_on() || sq_resp.clicked();
    if sq_active {
        dragging |= sq_resp.dragged() || sq_resp.is_pointer_button_down_on();
        ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
        if let Some(p) = sq_resp.interact_pointer_pos().or_else(|| ui.ctx().pointer_interact_pos()) {
            let new_s = ((p.x - sq.left()) / sq.width()).clamp(0.0, 1.0);
            let new_v = (1.0 - (p.y - sq.top()) / sq.height()).clamp(0.0, 1.0);
            if (new_s - state.s).abs() > 1e-4 || (new_v - state.v).abs() > 1e-4 {
                state.s = new_s;
                state.v = new_v;
                *srgb = hsv_to_srgb(state.h, state.s, state.v);
                state.last_rgb = *srgb;
                state.hex_buf = format_hex(*srgb);
                changed = true;
            }
        }
    } else if sq_resp.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::Crosshair);
    }

    if ui.is_rect_visible(sq) {
        paint_sv_square(ui.painter(), sq, state.h, state.s, state.v, color_of(*srgb));
    }

    ui.add_space(8.0);

    // 2. Hue slider bar (generous 20 px hit area for easy grabbing)
    let (hue_hit, hue_resp) = ui.allocate_exact_size(vec2(width, HUE_HIT_H), Sense::click_and_drag());
    let hue_active = hue_resp.dragged() || hue_resp.is_pointer_button_down_on() || hue_resp.clicked();
    if hue_active {
        dragging |= hue_resp.dragged() || hue_resp.is_pointer_button_down_on();
        ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
        if let Some(p) = hue_resp.interact_pointer_pos().or_else(|| ui.ctx().pointer_interact_pos()) {
            let new_h = ((p.x - hue_hit.left()) / hue_hit.width()).clamp(0.0, 0.9999);
            if (new_h - state.h).abs() > 1e-4 {
                state.h = new_h;
                *srgb = hsv_to_srgb(state.h, state.s, state.v);
                state.last_rgb = *srgb;
                state.hex_buf = format_hex(*srgb);
                changed = true;
            }
        }
    } else if hue_resp.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }

    if ui.is_rect_visible(hue_hit) {
        let bar = Rect::from_center_size(hue_hit.center(), vec2(hue_hit.width(), HUE_BAR_H));
        paint_hue_bar(ui.painter(), bar, state.h);
    }

    ui.add_space(10.0);

    // 3. Preview swatch + #HEX input + Copy button
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        let (preview, _) = ui.allocate_exact_size(vec2(32.0, 32.0), Sense::hover());
        ui.painter().rect_filled(preview, 6.0, color_of(*srgb));
        ui.painter().rect_stroke(preview.shrink(0.5), 6.0, Stroke::new(1.0_f32, overlay(0.22)));

        let input_w = (width - 32.0 - 32.0 - 16.0).max(80.0);
        let edit_frame = Frame::none()
            .fill(super::select::field_fill(t))
            .stroke(Stroke::new(if hex_focused { 2.0_f32 } else { 1.0_f32 }, if hex_focused { t.accent } else { overlay(0.20) }))
            .rounding(6.0)
            .inner_margin(egui::Margin::symmetric(8.0, 6.0));
        let edit_resp = edit_frame
            .show(ui, |ui| {
                ui.set_width((input_w - 16.0).max(40.0));
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    ui.add(
                        TextEdit::singleline(&mut state.hex_buf)
                            .id(hex_id)
                            .frame(false)
                            .font(FontId::monospace(13.0))
                            .text_color(t.header_primary)
                            .char_limit(7)
                            .desired_width((input_w - 16.0).max(40.0)),
                    )
                })
                .inner
            })
            .inner;

        if edit_resp.changed() {
            if let Some(parsed) = parse_hex(&state.hex_buf) {
                if parsed != *srgb {
                    *srgb = parsed;
                    let (h, s, v) = srgb_to_hsv(parsed);
                    if s > 0.0 && v > 0.0 {
                        state.h = h;
                    }
                    if v > 0.0 {
                        state.s = s;
                    }
                    state.v = v;
                    state.last_rgb = parsed;
                    changed = true;
                }
            }
        }
        if edit_resp.lost_focus() {
            state.hex_buf = format_hex(*srgb);
        }

        let now = ui.ctx().input(|i| i.time);
        let copied = now < state.copied_until;
        if copied {
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(120));
        }
        let (copy_rect, copy_resp) = ui.allocate_exact_size(vec2(32.0, 32.0), Sense::click());
        let copy_resp = copy_resp.on_hover_cursor(CursorIcon::PointingHand).on_hover_text(crate::i18n::tr("Copy hex"));
        let copy_bg = if copy_resp.hovered() { t.bg_selected } else { super::select::field_fill(t) };
        ui.painter().rect_filled(copy_rect, 6.0, copy_bg);
        ui.painter().rect_stroke(copy_rect.shrink(0.5), 6.0, Stroke::new(1.0_f32, overlay(0.18)));
        let glyph = if copied { icon::CHECK } else { icon::COPY };
        let glyph_col = if copied { Color32::from_rgb(0x23, 0xa5, 0x5a) } else { t.interactive_normal };
        super::paint_icon(ui.painter(), Rect::from_center_size(copy_rect.center(), vec2(16.0, 16.0)), glyph, glyph_col);
        if copy_resp.clicked() {
            ui.ctx().copy_text(format_hex(*srgb));
            state.copied_until = now + 1.2;
        }
    });

    ui.ctx().data_mut(|d| d.insert_temp(state_id, state));
    (changed, dragging)
}

fn paint_sv_square(painter: &egui::Painter, rect: Rect, h: f32, s: f32, v: f32, picked: Color32) {
    const N: u32 = 20;
    let mut mesh = Mesh::default();
    for yi in 0..=N {
        let vy = yi as f32 / N as f32;
        let y = rect.top() + vy * rect.height();
        for xi in 0..=N {
            let sx = xi as f32 / N as f32;
            let x = rect.left() + sx * rect.width();
            mesh.colored_vertex(pos2(x, y), color_of(hsv_to_srgb(h, sx, 1.0 - vy)));
        }
    }
    for yi in 0..N {
        for xi in 0..N {
            let i = yi * (N + 1) + xi;
            mesh.add_triangle(i, i + 1, i + N + 1);
            mesh.add_triangle(i + 1, i + N + 1, i + N + 2);
        }
    }
    painter.add(Shape::mesh(mesh));
    painter.rect_stroke(rect, 2.0, Stroke::new(1.0_f32, overlay(0.22)));

    let knob = pos2(rect.left() + s * rect.width(), rect.top() + (1.0 - v) * rect.height());
    painter.circle_stroke(knob, 8.0, Stroke::new(1.5_f32, Color32::from_black_alpha(120)));
    painter.circle(knob, 6.5, picked, Stroke::new(2.0_f32, Color32::WHITE));
}

fn paint_hue_bar(painter: &egui::Painter, bar: Rect, h: f32) {
    const H: u32 = 36;
    let mut mesh = Mesh::default();
    for i in 0..=H {
        let f = i as f32 / H as f32;
        let x = bar.left() + f * bar.width();
        let c = color_of(hsv_to_srgb(f.min(0.9999), 1.0, 1.0));
        mesh.colored_vertex(pos2(x, bar.top()), c);
        mesh.colored_vertex(pos2(x, bar.bottom()), c);
    }
    for i in 0..H {
        mesh.add_triangle(2 * i, 2 * i + 1, 2 * i + 2);
        mesh.add_triangle(2 * i + 1, 2 * i + 2, 2 * i + 3);
    }
    painter.add(Shape::mesh(mesh));
    painter.rect_stroke(bar, 2.0, Stroke::new(1.0_f32, overlay(0.22)));

    let knob = pos2(bar.left() + h.clamp(0.0, 1.0) * bar.width(), bar.center().y);
    let hue_col = color_of(hsv_to_srgb(h, 1.0, 1.0));
    painter.circle_stroke(knob, 8.5, Stroke::new(1.5_f32, Color32::from_black_alpha(120)));
    painter.circle(knob, 7.0, hue_col, Stroke::new(2.0_f32, Color32::WHITE));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hsv_srgb_round_trip() {
        let samples = [
            [0, 0, 0],
            [255, 255, 255],
            [255, 0, 0],
            [0, 255, 0],
            [0, 0, 255],
            [88, 101, 242],
            [240, 178, 50],
            [35, 165, 90],
            [128, 128, 128],
        ];
        for rgb in samples {
            let (h, s, v) = srgb_to_hsv(rgb);
            assert_eq!(hsv_to_srgb(h, s, v), rgb, "round-trip failed for {rgb:?}");
        }
    }

    #[test]
    fn parse_hex_variants() {
        assert_eq!(parse_hex("#5865F2"), Some([0x58, 0x65, 0xF2]));
        assert_eq!(parse_hex("5865f2"), Some([0x58, 0x65, 0xF2]));
        assert_eq!(parse_hex("#f0a"), Some([0xFF, 0x00, 0xAA]));
        assert_eq!(parse_hex("  #000  "), Some([0, 0, 0]));
        assert_eq!(parse_hex("#12345"), None);
        assert_eq!(parse_hex("#GGGGGG"), None);
        assert_eq!(parse_hex("€€"), None);
        assert_eq!(parse_hex(""), None);
    }

    #[test]
    fn sync_preserves_hue_in_black_and_white() {
        let mut st = PickerState::from_rgb([88, 101, 242]);
        let blue_h = st.h;
        st.sync_from_external([0, 0, 0], false);
        assert!((st.h - blue_h).abs() < 1e-5);
        st.sync_from_external([255, 255, 255], false);
        assert!((st.h - blue_h).abs() < 1e-5);
    }

    #[test]
    fn popup_pos_flips_inside_screen() {
        let screen = Rect::from_min_max(pos2(0.0, 0.0), pos2(1000.0, 700.0));
        let size = vec2(268.0, 244.0);
        // Button near bottom-right should flip left and up.
        let btn = Rect::from_min_size(pos2(920.0, 620.0), vec2(56.0, 32.0));
        let p = popup_pos(btn, screen, size);
        assert!(p.x + size.x <= screen.right());
        assert!(p.y + size.y <= btn.top());
    }
}
