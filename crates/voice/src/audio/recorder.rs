// LiteCord addition (not from Serein); MIT OR Apache-2.0 like the rest of the crate.
//! Records a voice message: the chosen microphone through the call's processing (noise
//! suppression, gain, equalizer), without the send gate and without the speakers. Each
//! 20 ms is encoded as it arrives, so even a long recording is only its compressed size.
use super::{Gate, open_input_stream};
use crate::Frame;
use crate::ogg_writer::OggWriter;
use opus2::{Application, Bitrate, Channels, Encoder};
use std::sync::{
    Arc, Mutex, MutexGuard, PoisonError,
    atomic::{AtomicBool, Ordering},
    mpsc,
};
use std::time::{Duration, Instant};

/// A recording stops here by itself (20 minutes, about 5 MB).
const MAX_FRAMES: usize = 20 * 60 * 50;
const BITRATE: i32 = 32_000;
/// The bars of the live level are this many frames (100 ms) each.
const BAR_FRAMES: usize = 5;
/// A microphone that delivers nothing for this long is gone, as in a call.
const SILENT_AFTER: Duration = Duration::from_secs(5);

const TOO_LONG: &str = "Voice messages can be 20 minutes long at most. The recording was stopped and kept.";
const LOST: &str = "The microphone stopped working. What was recorded until then is kept.";
const NOTHING: &str = "No sound arrived from the microphone.";

/// A finished recording, ready to be sent as a voice message.
#[derive(Clone, Debug)]
pub struct VoiceRecording {
    /// An Ogg Opus file (mono, 48 kHz).
    pub file: Vec<u8>,
    pub duration_secs: f64,
    /// Loudness over time, up to 256 values.
    pub waveform: Vec<u8>,
    /// Why it stopped, when it stopped by itself.
    pub ended: Option<&'static str>,
}

/// A voice message being recorded. Dropping it throws the recording away.
pub struct VoiceRecorder {
    shared: Arc<Shared>,
    result: mpsc::Receiver<Result<VoiceRecording, &'static str>>,
    thread: Option<std::thread::Thread>,
}

#[derive(Default)]
struct Shared {
    stop: AtomicBool,
    /// The mean square of every frame recorded so far.
    energy: Mutex<Vec<f32>>,
}
impl Shared {
    fn energy(&self) -> MutexGuard<'_, Vec<f32>> {
        self.energy.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl VoiceRecorder {
    /// Opens the microphone on a thread of its own. `done` is called there once
    /// [`Self::finished`] has something.
    pub fn start(done: impl FnOnce() + Send + 'static) -> Self {
        let shared = Arc::new(Shared::default());
        let (sender, result) = mpsc::sync_channel(1);
        let (worker, failed) = (shared.clone(), sender.clone());
        let thread = std::thread::Builder::new().name("litecord-voice-message".into()).spawn(move || {
            let _ = sender.send(record(&worker));
            done();
        });
        if thread.is_err() {
            let _ = failed.send(Err("Could not start the microphone"));
        }
        Self { shared, result, thread: thread.ok().map(|t| t.thread().clone()) }
    }

    /// End the recording; [`Self::finished`] has it a moment later.
    pub fn stop(&self) {
        self.shared.stop.store(true, Ordering::Release);
        if let Some(thread) = &self.thread {
            thread.unpark();
        }
    }

    /// The recording, once, when it has ended (stopped, too long, or the microphone
    /// failed). The microphone is closed by then.
    pub fn finished(&self) -> Option<Result<VoiceRecording, &'static str>> {
        match self.result.try_recv() {
            Ok(result) => Some(result),
            Err(mpsc::TryRecvError::Empty) => None,
            // The thread died without an answer.
            Err(mpsc::TryRecvError::Disconnected) => Some(Err(LOST_ALL)),
        }
    }

    pub fn elapsed(&self) -> Duration {
        Duration::from_millis(self.shared.energy().len() as u64 * 20)
    }

    /// The last `count` tenths of a second as bar heights (0 to 1), oldest first; 0 where
    /// the recording is shorter than that.
    pub fn bars(&self, count: usize) -> Vec<f32> {
        level_bars(&self.shared.energy(), count)
    }
}

const LOST_ALL: &str = "The recording was lost";

impl Drop for VoiceRecorder {
    fn drop(&mut self) {
        self.stop();
    }
}

fn record(shared: &Shared) -> Result<VoiceRecording, &'static str> {
    const REVISION: u64 = 1;
    let _realtime = crate::timer::Realtime::acquire("voice message");
    let gate = Arc::new(Gate::default());
    gate.ready.store(true, Ordering::Release);
    gate.acknowledge(REVISION);
    let host = cpal::default_host();
    let mut wanted = crate::settings::wanted_devices().0;
    let mut encoding = Encoding::new()?;
    let (stream, mut input, _) = open_input_stream(&host, &mut wanted, &gate, REVISION)?;
    let mut processing = crate::settings::Processing::default();
    let mut heard = Instant::now();
    let ended = 'recording: loop {
        while let Ok(mut frame) = input.pop() {
            heard = Instant::now();
            processing.apply(&mut frame);
            encoding.push(&frame)?;
            let mut energy = shared.energy();
            energy.push(frame.iter().map(|s| s * s).sum::<f32>() / frame.len() as f32);
            if energy.len() >= MAX_FRAMES {
                break 'recording Some(TOO_LONG);
            }
        }
        if shared.stop.load(Ordering::Acquire) {
            break None;
        }
        if gate.input_failed_revision.load(Ordering::Acquire) == REVISION || heard.elapsed() >= SILENT_AFTER {
            log::warn!("voice message: the microphone was lost while recording");
            break Some(LOST);
        }
        std::thread::park_timeout(Duration::from_millis(5));
    };
    drop(stream);
    encoding.finish(&shared.energy(), ended)
}

/// The recording's file, written as it goes.
struct Encoding {
    encoder: Encoder,
    writer: OggWriter,
    pre_skip: u64,
    packets: u64,
}
impl Encoding {
    fn new() -> Result<Self, &'static str> {
        const FAILED: &str = "Could not start the Opus encoder";
        let mut encoder = Encoder::new(48_000, Channels::Mono, Application::Voip).map_err(|_| FAILED)?;
        encoder.set_bitrate(Bitrate::Bits(BITRATE)).map_err(|_| FAILED)?;
        let pre_skip = encoder.get_lookahead().map_err(|_| FAILED)? as u16;
        let mut serial = [0; 4];
        getrandom::fill(&mut serial).map_err(|_| FAILED)?;
        let writer = OggWriter::new(u32::from_le_bytes(serial), pre_skip);
        Ok(Self { encoder, writer, pre_skip: pre_skip.into(), packets: 0 })
    }

    fn push(&mut self, frame: &Frame) -> Result<(), &'static str> {
        // (The largest packet 20 ms can take.)
        let mut packet = [0; 1_275];
        let len = self.encoder.encode_float(frame, &mut packet).map_err(|_| "Could not encode the recording")?;
        self.packets += 1;
        self.writer.packet(&packet[..len], self.packets * 960);
        Ok(())
    }

    /// `energy`: the mean square of every frame pushed.
    fn finish(mut self, energy: &[f32], ended: Option<&'static str>) -> Result<VoiceRecording, &'static str> {
        if energy.is_empty() {
            return Err(NOTHING);
        }
        let samples = self.packets * 960;
        // The encoder runs `pre_skip` samples behind: one more packet brings out the end.
        self.push(&[0.0; 960])?;
        Ok(VoiceRecording {
            file: self.writer.finish(self.pre_skip + samples),
            duration_secs: energy.len() as f64 / 50.0,
            waveform: waveform(energy),
            ended,
        })
    }
}

/// A voice message's waveform as Discord has it: ten values a second, 32 to 256 in all,
/// each its stretch's RMS level, raised together so the loudest is near full height (but
/// a recording of near silence stays low).
fn waveform(energy: &[f32]) -> Vec<u8> {
    let values = (energy.len() / BAR_FRAMES).clamp(energy.len().min(32), 256);
    let levels: Vec<f32> = (0..values)
        .map(|i| {
            let stretch = &energy[i * energy.len() / values..(i + 1) * energy.len() / values];
            (stretch.iter().sum::<f32>() / stretch.len() as f32).sqrt().min(1.0)
        })
        .collect();
    let loudest = levels.iter().copied().fold(0.0, f32::max).max(1.0 / 255.0);
    let raise = 1.0 + (1.0 / loudest - 1.0) * (100.0 * loudest.powi(3)).min(1.0);
    levels.iter().map(|level| (level * raise * 255.0) as u8).collect()
}

/// The live level: from -60 dBFS (0) to 0 dBFS (1).
fn level_bars(energy: &[f32], count: usize) -> Vec<f32> {
    // (Whole tenths from the start, so a bar never changes once it is there.)
    let tenths = energy.chunks_exact(BAR_FRAMES);
    let heights: Vec<f32> = tenths
        .skip((energy.len() / BAR_FRAMES).saturating_sub(count))
        .map(|tenth| {
            let mean = tenth.iter().sum::<f32>() / BAR_FRAMES as f32;
            (10.0 * mean.max(1e-10).log10() / 60.0 + 1.0).clamp(0.0, 1.0)
        })
        .collect();
    let mut bars = vec![0.0; count - heights.len()];
    bars.extend(heights);
    bars
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::OggOpus;

    /// `frames` of a 440 Hz tone at `amplitude`, with their energy.
    fn tone(frames: usize, amplitude: f32) -> (Vec<Frame>, Vec<f32>) {
        let pcm: Vec<Frame> = (0..frames)
            .map(|f| std::array::from_fn(|i| ((f * 960 + i) as f32 * 440.0 * std::f32::consts::TAU / 48_000.0).sin() * amplitude))
            .collect();
        let energy = pcm.iter().map(|f| f.iter().map(|s| s * s).sum::<f32>() / 960.0).collect();
        (pcm, energy)
    }

    #[test]
    fn a_recording_plays_back_whole_and_in_time() {
        let (pcm, energy) = tone(125, 0.5);
        let mut encoding = Encoding::new().unwrap();
        for frame in &pcm {
            encoding.push(frame).unwrap();
        }
        let recording = encoding.finish(&energy, None).unwrap();
        assert_eq!(recording.duration_secs, 2.5);
        // (An aid for checking the file with other programs.)
        if let Some(path) = std::env::var_os("LITECORD_TEST_OGG") {
            std::fs::write(path, &recording.file).unwrap();
        }

        let mut played = OggOpus::new(&recording.file).expect("LiteCord's own reader takes it");
        assert_eq!((played.channels(), played.duration()), (1, Duration::from_millis(2_500)));
        let (mut heard, mut part) = (Vec::new(), Vec::new());
        while played.decode_next(&mut part) {
            heard.extend_from_slice(&part);
        }
        assert_eq!(heard.len(), 125 * 960, "nothing missing, nothing added");
        // In step with what went in: pre-skip and end are right.
        let sent: Vec<f32> = pcm.concat();
        let (from, to) = (48_000, 115_000);
        let error: f32 = sent[from..to].iter().zip(&heard[from..to]).map(|(a, b)| (a - b).powi(2)).sum::<f32>() / (to - from) as f32;
        assert!(error.sqrt() < 0.1, "RMS error {}", error.sqrt());
    }

    #[test]
    fn nothing_recorded_is_no_recording() {
        assert_eq!(Encoding::new().unwrap().finish(&[], Some(LOST)).unwrap_err(), NOTHING);
    }

    #[test]
    fn a_lost_microphone_keeps_what_was_recorded() {
        let (pcm, energy) = tone(3, 0.5);
        let mut encoding = Encoding::new().unwrap();
        for frame in &pcm {
            encoding.push(frame).unwrap();
        }
        let recording = encoding.finish(&energy, Some(LOST)).unwrap();
        assert_eq!((recording.ended, recording.waveform.len()), (Some(LOST), 3));
        assert_eq!(OggOpus::new(&recording.file).unwrap().duration(), Duration::from_millis(60));
    }

    #[test]
    fn waveforms_have_ten_values_a_second_up_to_256() {
        let len = |frames: usize| waveform(&vec![0.01; frames]).len();
        assert_eq!([len(1), len(20), len(100), len(500), len(MAX_FRAMES)], [1, 20, 32, 100, 256]);
        // Loud then half as loud: the loudest reaches the top, the rest keeps its proportion.
        let mut energy = vec![0.09; 250];
        energy.extend([0.0225; 250]);
        let wave = waveform(&energy);
        assert!(wave[0] >= 254 && (126..=128).contains(&wave[99]), "{wave:?}");
        // Near silence isn't blown up to look like speech.
        assert!(waveform(&[1e-8; 500]).iter().all(|v| *v < 5));
    }

    #[test]
    fn live_bars_are_the_latest_tenths() {
        // 10 dB below full, then full scale; the unfinished tenth waits.
        let mut energy = vec![0.1; 5];
        energy.extend([1.0; 5]);
        energy.extend([1.0; 3]);
        let bars = level_bars(&energy, 3);
        assert_eq!((bars[0], bars[2]), (0.0, 1.0));
        assert!((bars[1] - 50.0 / 60.0).abs() < 1e-3);
        assert_eq!(level_bars(&energy, 1), [1.0]);
    }
}
