//! Recording and sending voice messages: the message box's microphone button and the bar
//! over the box, with the recording's level while it runs and then the recording to listen
//! to, send or delete. The sound itself is `voice::VoiceRecorder`'s.
//!
//! One recording runs at a time. It belongs to the channel it was started in: once that
//! channel's message box is off the screen it stops, and waits there. While it runs you are
//! muted in the call you're in (`LiteCord::call_muted`). Your own mute isn't touched, so
//! there is nothing to put back afterwards.

use super::button::{icon_button, Button, Size};
use crate::app::LiteCord;
use crate::style::{icon, icon_font};
use discord::model::{Attachment, Channel, Id, OutgoingMessage, Upload, UploadData, VoiceClip};
use eframe::egui::{self, pos2, vec2, Align, Align2, Color32, FontId, Frame, Layout, Margin, Rect, Response, Rounding, Sense, Ui};
use std::sync::Arc;

/// The name Discord's own clients give the file.
const FILE_NAME: &str = "voice-message.ogg";
/// The bar's height: its rows, and 8 px above and below them.
pub const BAR_HEIGHT: f32 = ROW_HEIGHT + 16.0;
const ROW_HEIGHT: f32 = 48.0;
const RECORDING: Color32 = super::voice_menu::MUTED_RED;

#[derive(Default)]
pub struct VoiceMessages {
    running: Option<Running>,
    /// Finished recordings waiting to be sent or deleted (one that couldn't be sent waits
    /// here again).
    waiting: Vec<Waiting>,
    /// What the call was last told: muted for a recording.
    mutes_call: bool,
}

struct Running {
    channel: Id,
    recorder: voice::VoiceRecorder,
    /// The frame its message box was last drawn in.
    drawn: u64,
}

struct Waiting {
    channel: Id,
    clip: VoiceClip,
    file: Arc<[u8]>,
    /// The recording as the player and the voice message card take it, under a made-up URL.
    preview: Attachment,
}

impl Waiting {
    fn new(channel: Id, clip: VoiceClip, file: Arc<[u8]>) -> Self {
        static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let n = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let preview = Attachment { url: format!("voice-message:{n}"), ..Default::default() };
        Self { channel, clip, file, preview }
    }

    /// The recording of a voice message that wasn't sent.
    fn from_unsent(msg: OutgoingMessage) -> Option<Self> {
        match msg.uploads.into_iter().next()?.data {
            UploadData::Memory(file) => Some(Self::new(msg.channel_id, msg.voice?, file)),
            UploadData::Disk(_) => None,
        }
    }

    fn upload(&self) -> Upload {
        Upload { filename: FILE_NAME.into(), data: UploadData::Memory(self.file.clone()) }
    }
}

impl VoiceMessages {
    pub fn mutes_call(&self) -> bool {
        self.mutes_call
    }

    fn recording_in(&self, ch: Id) -> bool {
        self.running.as_ref().is_some_and(|r| r.channel == ch)
    }

    fn waiting_in(&self, ch: Id) -> Option<usize> {
        self.waiting.iter().position(|w| w.channel == ch)
    }

    /// Whether `ch`'s message box has the bar over it.
    pub fn bar_in(&self, ch: Id) -> bool {
        self.recording_in(ch) || self.waiting_in(ch).is_some()
    }
}

/// Whether the call has you muted: `own` is your own mute (or deafen), which a recording
/// adds to and never changes.
pub fn muted_in_call(own: bool, in_call: bool, recording: bool) -> bool {
    own || (in_call && recording)
}

impl LiteCord {
    /// The message box's microphone (`r`, `b`: its place and response). True when clicked.
    pub(super) fn voice_message_button(&self, ui: &Ui, r: Rect, b: Response, ch: Id) -> bool {
        let t = &self.theme;
        let recording = self.voice_messages.recording_in(ch);
        let waiting = self.voice_messages.waiting_in(ch).is_some();
        let (color, tip) = if recording {
            (RECORDING, "Stop recording")
        } else if waiting {
            (t.interactive_muted, "Send or delete your voice message first")
        } else {
            (if b.hovered() { t.interactive_hover } else { t.interactive_normal }, "Record a voice message")
        };
        ui.painter().text(r.center(), Align2::CENTER_CENTER, icon::MIC, icon_font(20.0), color);
        super::a11y(&b, egui::WidgetType::Button, crate::i18n::tr(tip));
        b.on_hover_text(crate::i18n::tr(tip)).clicked() && (recording || !waiting)
    }

    /// The microphone was clicked: start recording in `ch`, or stop. A recording running in
    /// another channel's message box stops, and waits there.
    pub(super) fn toggle_voice_message(&mut self, ch: Id) {
        if let Some(r) = &self.voice_messages.running {
            r.recorder.stop();
            return;
        }
        let ctx = self.ctx.clone();
        // Muted in the call before the microphone opens for the recording.
        self.mute_call_for_recording(true);
        let recorder = voice::VoiceRecorder::start(move || ctx.request_repaint());
        self.voice_messages.running = Some(Running { channel: ch, recorder, drawn: self.ctx.cumulative_pass_nr() });
    }

    fn mute_call_for_recording(&mut self, on: bool) {
        if std::mem::replace(&mut self.voice_messages.mutes_call, on) != on {
            self.voice_mute_changed();
        }
    }

    /// Every frame, after the message boxes: takes a recording that has ended and stops one
    /// whose message box is gone.
    pub fn voice_messages_tick(&mut self) {
        if let Some(r) = &self.voice_messages.running {
            if r.drawn != self.ctx.cumulative_pass_nr() {
                r.recorder.stop();
            }
            if let Some(result) = r.recorder.finished() {
                let channel = r.channel;
                self.voice_messages.running = None;
                match result {
                    Ok(done) => {
                        use base64::Engine;
                        let waveform = base64::engine::general_purpose::STANDARD.encode(done.waveform);
                        let clip = VoiceClip { duration_secs: done.duration_secs, waveform };
                        self.voice_messages.waiting.push(Waiting::new(channel, clip, done.file.into()));
                        if let Some(why) = done.ended {
                            self.toast(crate::i18n::tr(why), true);
                        }
                    }
                    Err(e) => self.toast(crate::i18n::tr(e), true),
                }
            }
        }
        self.mute_call_for_recording(self.voice_messages.running.is_some());
    }

    /// A voice message Discord didn't take: it waits in its channel again.
    pub(crate) fn voice_message_back(&mut self, msg: OutgoingMessage) {
        let channel = msg.channel_id;
        let unsent = self.store.messages.get(&channel).and_then(|cm| cm.list.iter().find(|m| m.meta.pending && m.nonce_string().as_deref() == Some(&msg.nonce))).map(|m| m.id);
        if let Some(id) = unsent {
            self.store.remove_message(channel, id);
        }
        self.voice_messages.waiting.extend(Waiting::from_unsent(msg));
    }

    /// The bar over `ch`'s message box, while a voice message is recorded or waits there.
    pub(super) fn voice_message_bar(&mut self, ui: &mut Ui, ch: Id, channel: &Channel) {
        if !self.voice_messages.bar_in(ch) {
            return;
        }
        let t = self.theme.clone();
        Frame::none().fill(t.bg_secondary).rounding(Rounding { nw: 8.0, ne: 8.0, sw: 0.0, se: 0.0 }).inner_margin(Margin::symmetric(8.0, 8.0)).show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.set_height(ROW_HEIGHT);
                match self.voice_messages.waiting_in(ch) {
                    Some(i) if !self.voice_messages.recording_in(ch) => self.waiting_row(ui, i, channel),
                    _ => self.recording_row(ui),
                }
            });
        });
    }

    fn recording_row(&mut self, ui: &mut Ui) {
        let t = self.theme.clone();
        let Some(r) = self.voice_messages.running.as_mut() else { return };
        r.drawn = ui.ctx().cumulative_pass_nr();
        let mut cancel = false;
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if Button::primary("Stop").size(Size::Sm).show(ui, &t).clicked() {
                r.recorder.stop();
            }
            cancel = icon_button(ui, &t, icon::DELETE, Size::Sm, "Cancel").on_hover_text(crate::i18n::tr("Cancel")).clicked();
            let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), ROW_HEIGHT), Sense::hover());
            let p = ui.painter();
            let mid = rect.center().y;
            p.circle_filled(pos2(rect.left() + 12.0, mid), 5.0, RECORDING);
            let time = p.text(pos2(rect.left() + 26.0, mid), Align2::LEFT_CENTER, crate::audio::fmt_time(r.recorder.elapsed()), FontId::proportional(14.0), t.text_normal);
            // The level so far, newest on the right: bars like the voice message card's.
            // (Room for "00:00", so they don't move when the time gets longer.)
            let left = time.left() + 48.0;
            let count = ((rect.right() - 8.0 - left) / 6.0).max(0.0) as usize;
            for (i, level) in r.recorder.bars(count).into_iter().enumerate() {
                let bar = Rect::from_center_size(pos2(left + i as f32 * 6.0 + 1.0, mid), vec2(2.0, 22.0 * level + 2.0));
                p.rect_filled(bar, 1.0, if level > 0.0 { t.interactive_active } else { t.interactive_muted });
            }
        });
        if cancel {
            self.voice_messages.running = None;
        }
        ui.ctx().request_repaint_after(std::time::Duration::from_millis(50));
    }

    fn waiting_row(&mut self, ui: &mut Ui, i: usize, channel: &Channel) {
        let t = self.theme.clone();
        let w = &self.voice_messages.waiting[i];
        let send = Button::primary("Send").size(Size::Sm).enabled(self.store.can_send_voice_messages(channel));
        let mut actions = Vec::new();
        let buttons = send.measure(ui) + Size::Sm.height() + 3.0 * ui.spacing().item_spacing.x;
        ui.scope(|ui| {
            ui.set_max_width(ui.available_width() - buttons);
            self.voice_message_card(ui, &w.preview, &w.clip.waveform, w.clip.duration_secs as f32, &mut actions);
        });
        let (mut sent, mut delete) = (false, false);
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            sent = send.show(ui, &t).clicked();
            delete = icon_button(ui, &t, icon::DELETE, Size::Sm, "Delete").on_hover_text(crate::i18n::tr("Delete")).clicked();
        });
        if !actions.is_empty() && !self.audio.cache.contains_key(&w.preview.url) {
            // (The player keeps only the last few files.)
            self.audio.remember(w.preview.url.clone(), w.file.clone());
        }
        for action in actions {
            self.apply_action(action);
        }
        if sent {
            let (ch, clip, file) = (channel.id, self.voice_messages.waiting[i].clip.clone(), self.voice_messages.waiting[i].upload());
            sent = self.send_out(ch, String::new(), Some(vec![file]), None, Some(clip));
        }
        if sent || delete {
            let gone = self.voice_messages.waiting.remove(i);
            self.audio.forget(&gone.preview.url);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_recording_mutes_the_call_and_leaves_your_own_mute_alone() {
        for own in [false, true] {
            assert_eq!(muted_in_call(own, true, false), own, "before");
            assert!(muted_in_call(own, true, true), "while recording");
            assert_eq!(muted_in_call(own, true, false), own, "after, however it ended");
            assert_eq!(muted_in_call(own, false, true), own, "not in a call");
        }
    }

    #[test]
    fn an_unsent_voice_message_waits_in_its_channel_again() {
        let clip = VoiceClip { duration_secs: 1.5, waveform: "AP8=".into() };
        let first = Waiting::new(Id(7), clip.clone(), Arc::from(&b"OggS"[..]));
        let msg = OutgoingMessage { channel_id: Id(7), uploads: vec![first.upload()], voice: Some(clip.clone()), ..Default::default() };
        assert_eq!(msg.uploads[0].filename, "voice-message.ogg");
        let back = Waiting::from_unsent(msg).unwrap();
        assert_eq!((back.channel, &back.clip, &back.file[..]), (Id(7), &clip, &b"OggS"[..]));
        assert_ne!(back.preview.url, first.preview.url);
    }
}
