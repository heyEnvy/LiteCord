//! Text selection that starts beside the text, as in a browser. egui only
//! starts a selection on a press over text; here a press on the chat's empty
//! space (between messages, right of a short line, the gutter) waits, and
//! once it's dragged onto text egui gets the press there, so the selection
//! runs from where it met the text. Let go without reaching text, it's an
//! ordinary click where it was pressed.

use eframe::egui::{Context, CursorIcon, Event, Id, Modifiers, PointerButton, Pos2, RawInput, Rect};

const AREA: &str = "text_drag_area";
/// egui's own limit for a click (farther is a drag).
const CLICK_DIST: f32 = 6.0;

/// Where a chat's messages are this frame (split view shows two chats): a
/// press waits only there.
pub fn note_area(ctx: &Context, rect: Rect) {
    let pass = ctx.cumulative_pass_nr();
    ctx.data_mut(|d| {
        let areas = d.get_temp_mut_or_default::<Vec<(Rect, u64)>>(Id::new(AREA));
        areas.retain(|(_, at)| *at == pass);
        areas.push((rect, pass));
    });
}

#[derive(Default)]
pub struct TextDrag {
    /// A press held back from egui: where, and its modifiers.
    held: Option<(Pos2, Modifiers)>,
    /// The pointer where egui last saw it.
    pointer: Option<Pos2>,
    /// What the last frame had under the pointer: selectable text, or
    /// nothing that takes a press (the plain arrow).
    over_text: bool,
    over_nothing: bool,
    /// A release kept for the next frame (egui must see its press first).
    give_back: Option<Event>,
}

impl TextDrag {
    /// From `raw_input_hook`.
    pub fn filter(&mut self, ctx: &Context, raw: &mut RawInput) {
        let pass = ctx.cumulative_pass_nr();
        let areas = ctx.data(|d| d.get_temp::<Vec<(Rect, u64)>>(Id::new(AREA))).unwrap_or_default();
        let in_chat = |p: Pos2| areas.iter().any(|(r, at)| at + 1 >= pass && r.contains(p));
        let events = std::mem::take(&mut raw.events);
        raw.events.extend(self.give_back.take());
        // Held, and the pointer has reached text: the press goes there.
        if let (Some((_, modifiers)), true, Some(pos)) = (self.held, self.over_text, self.pointer) {
            self.held = None;
            raw.events.push(Event::PointerButton { pos, button: PointerButton::Primary, pressed: true, modifiers });
        }
        for e in events {
            match e {
                Event::PointerMoved(p) => {
                    self.pointer = Some(p);
                    raw.events.push(e);
                }
                Event::PointerButton { pos, button: PointerButton::Primary, pressed: true, modifiers }
                    if self.held.is_none() && self.over_nothing && modifiers.is_none() && in_chat(pos) =>
                {
                    self.held = Some((pos, modifiers));
                    self.pointer = Some(pos);
                }
                Event::PointerButton { pos, button: PointerButton::Primary, pressed: false, .. } if self.held.is_some() => {
                    let (at, modifiers) = self.held.take().unwrap_or((pos, Modifiers::NONE));
                    // Never reached text: a click, if it stayed put (else nothing).
                    if (pos - at).length() <= CLICK_DIST {
                        raw.events.push(Event::PointerButton { pos: at, button: PointerButton::Primary, pressed: true, modifiers });
                        self.give_back = Some(e);
                        ctx.request_repaint();
                    }
                }
                // Out of the window or away from it: the held press is forgotten.
                Event::PointerGone | Event::WindowFocused(false) => {
                    self.held = None;
                    raw.events.push(e);
                }
                e => raw.events.push(e),
            }
        }
    }

    /// After the frame's UI: what the pointer is over, for the next input.
    pub fn after_ui(&mut self, ctx: &Context) {
        let icon = ctx.output(|o| o.cursor_icon);
        // (A link shows the hand, but its text selects too.)
        self.over_text = icon == CursorIcon::Text || super::autoscroll::link_hovered(ctx);
        self.over_nothing = icon == CursorIcon::Default;
        // (Held over empty space, it shows it'll select.)
        if self.held.is_some() {
            ctx.set_cursor_icon(CursorIcon::Text);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::{pos2, Rect};

    fn press(pos: Pos2, pressed: bool) -> Event {
        Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE }
    }

    fn feed(s: &mut TextDrag, ctx: &Context, events: Vec<Event>) -> Vec<Event> {
        let mut raw = RawInput { events, ..Default::default() };
        s.filter(ctx, &mut raw);
        raw.events
    }

    fn setup() -> (TextDrag, Context) {
        let ctx = Context::default();
        note_area(&ctx, Rect::from_min_max(pos2(0.0, 0.0), pos2(500.0, 500.0)));
        (TextDrag { over_nothing: true, ..Default::default() }, ctx)
    }

    #[test]
    fn a_press_beside_text_starts_on_the_text_it_reaches() {
        let (mut s, ctx) = setup();
        let at = pos2(10.0, 10.0);
        assert_eq!(feed(&mut s, &ctx, vec![press(at, true)]), vec![]);
        // Dragged onto text: the next input begins with the press there.
        let text = pos2(60.0, 12.0);
        feed(&mut s, &ctx, vec![Event::PointerMoved(text)]);
        (s.over_text, s.over_nothing) = (true, false);
        let out = feed(&mut s, &ctx, vec![Event::PointerMoved(pos2(90.0, 12.0)), press(pos2(90.0, 12.0), false)]);
        assert_eq!(out, vec![press(text, true), Event::PointerMoved(pos2(90.0, 12.0)), press(pos2(90.0, 12.0), false)]);
    }

    #[test]
    fn a_press_let_go_in_place_is_a_click() {
        let (mut s, ctx) = setup();
        let at = pos2(10.0, 10.0);
        feed(&mut s, &ctx, vec![press(at, true)]);
        assert_eq!(feed(&mut s, &ctx, vec![press(at, false)]), vec![press(at, true)]);
        assert_eq!(feed(&mut s, &ctx, vec![]), vec![press(at, false)]);
    }

    #[test]
    fn presses_on_things_or_outside_the_chat_pass_at_once() {
        let (mut s, ctx) = setup();
        let outside = pos2(600.0, 10.0);
        assert_eq!(feed(&mut s, &ctx, vec![press(outside, true)]), vec![press(outside, true)]);
        feed(&mut s, &ctx, vec![press(outside, false)]);
        s.over_nothing = false;
        let on_button = pos2(10.0, 10.0);
        assert_eq!(feed(&mut s, &ctx, vec![press(on_button, true)]), vec![press(on_button, true)]);
    }
}
