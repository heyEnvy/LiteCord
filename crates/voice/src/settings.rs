// LiteCord addition (not from Serein); MIT OR Apache-2.0 like the rest of the crate.
//! Audio preferences shared by every call (Settings â†’ Voice & Video): which microphone and
//! speakers, their volumes, echo cancellation and "Voice Isolation" noise suppression, plus
//! the device list and the settings page's mic test.
//!
//! The preferences are process-wide: a running call picks a change up within one audio
//! worker turn (5 ms). Volumes and processing apply to the next 20 ms frame; a new
//! microphone reopens only the microphone, a new speaker reopens both directions.
use crate::Frame;
use cpal::traits::{DeviceTrait, HostTrait};
use std::sync::{
    Mutex,
    atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering},
};

/// The microphone, speaker, volume and processing choices of Voice & Video.
#[derive(Clone, Debug, PartialEq)]
pub struct AudioSettings {
    /// Microphone ([`AudioDevice::id`]); `None` follows the system default. A chosen device
    /// that is unplugged falls back to the default until it returns.
    pub input_device: Option<String>,
    /// Speakers ([`AudioDevice::id`]); `None` follows the system default.
    pub output_device: Option<String>,
    /// Microphone gain, `0.0..=1.0` (Discord's Microphone Volume).
    pub input_volume: f32,
    /// Playback gain, `0.0..=2.0` (Discord's Speaker Volume).
    pub output_volume: f32,
    /// RNNoise noise suppression on the microphone ("Voice Isolation"); off is "Studio":
    /// the microphone as it is.
    pub voice_isolation: bool,
    /// Echo cancellation (WebRTC's AEC3): what the speakers play is taken back out of the
    /// microphone, so the others don't hear themselves.
    pub echo_cancellation: bool,
    /// Automatic gain control: a quiet microphone raised toward a steady speech level.
    pub automatic_gain_control: bool,
    /// Play your own microphone (after processing, before the send gate) on the speakers
    /// while a call captures it: off while muted or deafened.
    pub listen_to_mic: bool,
    /// Input sensitivity: the microphone level (dBFS, `-80.0..=0.0`) above which you are sent
    /// and shown as speaking. Quieter sound, such as headphone bleed, is dropped.
    pub input_sensitivity_db: f32,
    /// Discord's "Automatically determine input sensitivity": while Voice Isolation runs,
    /// RNNoise's own speech detection decides when you are sent, not
    /// `input_sensitivity_db`. Without Voice Isolation it does nothing (so it never runs
    /// RNNoise by itself).
    pub automatic_sensitivity: bool,
    /// Discord's "Stream Attenuation": how much (`0.0..=1.0`) watched Go Live audio is
    /// lowered while someone else in the call talks; `0.0` leaves it alone.
    pub stream_attenuation: f32,
    /// The microphone's equalizer: bass, mid and treble in dB (`-12.0..=12.0`, 0 leaves a
    /// band alone). Applied to the voice after noise suppression.
    pub equalizer_db: [f32; 3],
}
impl Default for AudioSettings {
    fn default() -> Self {
        Self {
            input_device: None,
            output_device: None,
            input_volume: 1.0,
            output_volume: 1.0,
            voice_isolation: false,
            echo_cancellation: false,
            automatic_gain_control: false,
            listen_to_mic: false,
            input_sensitivity_db: f32::from(crate::audio::SEND_THRESHOLD_DB),
            automatic_sensitivity: false,
            stream_attenuation: 0.0,
            equalizer_db: [0.0; 3],
        }
    }
}

static SENSITIVITY: std::sync::atomic::AtomicI16 =
    std::sync::atomic::AtomicI16::new(crate::audio::SEND_THRESHOLD_DB);
static AUTO_SENSITIVITY: AtomicBool = AtomicBool::new(false);
static LISTEN: AtomicBool = AtomicBool::new(false);
static DEVICES: Mutex<(Option<String>, Option<String>)> = Mutex::new((None, None));
/// Bumped when a chosen device changes, so the worker only reopens on real changes.
static DEVICE_REVISION: AtomicU64 = AtomicU64::new(0);
static INPUT_GAIN: AtomicU32 = AtomicU32::new(1.0f32.to_bits());
static OUTPUT_GAIN: AtomicU32 = AtomicU32::new(1.0f32.to_bits());
static ISOLATION: AtomicBool = AtomicBool::new(false);
static ECHO_CANCELLATION: AtomicBool = AtomicBool::new(false);
static GAIN_CONTROL: AtomicBool = AtomicBool::new(false);
static STREAM_ATTENUATION: AtomicU32 = AtomicU32::new(0);
/// The equalizer's bass, mid and treble (dB, as `f32` bits).
static EQUALIZER: [AtomicU32; 3] = [AtomicU32::new(0), AtomicU32::new(0), AtomicU32::new(0)];

fn devices() -> std::sync::MutexGuard<'static, (Option<String>, Option<String>)> {
    DEVICES
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Apply audio preferences to running and future calls (and a running mic test).
/// Out-of-range or non-finite volumes are clamped (non-finite ones become 100%).
pub fn set_audio_settings(settings: &AudioSettings) {
    let gain = |value: f32, max: f32| {
        if value.is_finite() {
            value.clamp(0.0, max)
        } else {
            1.0
        }
    };
    INPUT_GAIN.store(gain(settings.input_volume, 1.0).to_bits(), Ordering::Release);
    OUTPUT_GAIN.store(gain(settings.output_volume, 2.0).to_bits(), Ordering::Release);
    ISOLATION.store(settings.voice_isolation, Ordering::Release);
    ECHO_CANCELLATION.store(settings.echo_cancellation, Ordering::Release);
    GAIN_CONTROL.store(settings.automatic_gain_control, Ordering::Release);
    LISTEN.store(settings.listen_to_mic, Ordering::Release);
    let sensitivity = if settings.input_sensitivity_db.is_finite() {
        settings.input_sensitivity_db.clamp(-80.0, 0.0).round() as i16
    } else {
        crate::audio::SEND_THRESHOLD_DB
    };
    SENSITIVITY.store(sensitivity, Ordering::Release);
    AUTO_SENSITIVITY.store(settings.automatic_sensitivity, Ordering::Release);
    let attenuation = if settings.stream_attenuation.is_finite() {
        settings.stream_attenuation.clamp(0.0, 1.0)
    } else {
        0.0
    };
    STREAM_ATTENUATION.store(attenuation.to_bits(), Ordering::Release);
    for (band, db) in EQUALIZER.iter().zip(settings.equalizer_db) {
        let db = if db.is_finite() { db.clamp(-crate::eq::MAX_DB, crate::eq::MAX_DB) } else { 0.0 };
        band.store(db.to_bits(), Ordering::Release);
    }
    let mut chosen = devices();
    let wanted = (settings.input_device.clone(), settings.output_device.clone());
    if *chosen != wanted {
        *chosen = wanted;
        DEVICE_REVISION.fetch_add(1, Ordering::AcqRel);
    }
}

/// The preferences currently in effect.
pub fn audio_settings() -> AudioSettings {
    let (input_device, output_device) = devices().clone();
    AudioSettings {
        input_device,
        output_device,
        input_volume: input_gain(),
        output_volume: output_gain(),
        voice_isolation: ISOLATION.load(Ordering::Acquire),
        echo_cancellation: ECHO_CANCELLATION.load(Ordering::Acquire),
        automatic_gain_control: GAIN_CONTROL.load(Ordering::Acquire),
        listen_to_mic: listen_to_mic(),
        input_sensitivity_db: f32::from(send_threshold_db()),
        automatic_sensitivity: AUTO_SENSITIVITY.load(Ordering::Acquire),
        stream_attenuation: stream_attenuation(),
        equalizer_db: equalizer(),
    }
}

/// The equalizer's bass, mid and treble in dB.
pub(crate) fn equalizer() -> [f32; 3] {
    std::array::from_fn(|i| f32::from_bits(EQUALIZER[i].load(Ordering::Acquire)))
}

/// How much watched streams are lowered while others talk (`0.0..=1.0`).
pub(crate) fn stream_attenuation() -> f32 {
    f32::from_bits(STREAM_ATTENUATION.load(Ordering::Acquire))
}

/// Automatic input sensitivity in effect: chosen, and Voice Isolation's RNNoise running
/// to detect speech.
pub(crate) fn automatic_sensitivity() -> bool {
    AUTO_SENSITIVITY.load(Ordering::Acquire) && ISOLATION.load(Ordering::Acquire)
}

/// "Video Hardware Acceleration" (on unless turned off).
static VIDEO_HARDWARE: AtomicBool = AtomicBool::new(true);

/// "Video Hardware Acceleration": H.264 encoded and decoded on the GPU. Off, video runs on
/// the CPU instead: a watched 1080p stream then takes about 80 MB less memory (the GPU
/// driver's video device) and about three times the decoding time. Applies to the next
/// stream or camera started or watched.
pub fn set_video_hardware_acceleration(on: bool) {
    VIDEO_HARDWARE.store(on, Ordering::Release);
}

pub(crate) fn video_hardware_acceleration() -> bool {
    VIDEO_HARDWARE.load(Ordering::Acquire)
}

/// Live camera image adjustments applied to camera BGRA frames before preview
/// and encoding. Every value defaults to 0.0 / false (zero CPU cost).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct CameraAdjustments {
    pub flip_horizontal: bool,
    /// -1.0 ..= 1.0 (0.0 = unchanged)
    pub brightness: f32,
    /// -1.0 ..= 1.0 (0.0 = unchanged; multiplier 2^exposure)
    pub exposure: f32,
    /// -1.0 ..= 1.0 (0.0 = unchanged)
    pub contrast: f32,
    /// -1.0 ..= 1.0 (0.0 = unchanged; -1.0 = grayscale, 1.0 = 2x)
    pub saturation: f32,
}

impl CameraAdjustments {
    pub fn is_identity(&self) -> bool {
        !self.flip_horizontal
            && self.brightness.abs() < 1e-4
            && self.exposure.abs() < 1e-4
            && self.contrast.abs() < 1e-4
            && self.saturation.abs() < 1e-4
    }
}

static CAMERA_ADJUSTMENTS: Mutex<CameraAdjustments> = Mutex::new(CameraAdjustments {
    flip_horizontal: false,
    brightness: 0.0,
    exposure: 0.0,
    contrast: 0.0,
    saturation: 0.0,
});

/// Update live camera adjustments (flip, brightness, exposure, contrast, saturation).
pub fn set_camera_adjustments(adj: CameraAdjustments) {
    let clamp = |v: f32| if v.is_finite() { v.clamp(-1.0, 1.0) } else { 0.0 };
    let mut g = CAMERA_ADJUSTMENTS.lock().unwrap_or_else(|e| e.into_inner());
    *g = CameraAdjustments {
        flip_horizontal: adj.flip_horizontal,
        brightness: clamp(adj.brightness),
        exposure: clamp(adj.exposure),
        contrast: clamp(adj.contrast),
        saturation: clamp(adj.saturation),
    };
}

pub(crate) fn camera_adjustments() -> CameraAdjustments {
    *CAMERA_ADJUSTMENTS.lock().unwrap_or_else(|e| e.into_inner())
}

/// Cameras on macOS, which are experimental (off unless turned on).
static MACOS_CAMERAS: AtomicBool = AtomicBool::new(false);

/// macOS: cameras are experimental there and stay hidden (no list, nothing opens) until
/// this turns them on. No effect on other systems, where cameras are always available.
pub fn set_macos_cameras(on: bool) {
    MACOS_CAMERAS.store(on, Ordering::Release);
}

/// Whether cameras may be listed and opened on this system.
#[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
pub(crate) fn cameras_enabled() -> bool {
    !cfg!(target_os = "macos") || MACOS_CAMERAS.load(Ordering::Acquire)
}

/// Push to Talk: 0 = off (voice activity), 1 = on and the key is up, 2 = held.
static PUSH_TO_TALK: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);

/// Input mode: `None` sends while you speak (voice activity); `Some(held)` is Push to
/// Talk, sending everything while the key is held and nothing otherwise. The mic test
/// keeps using the input sensitivity.
pub fn set_push_to_talk(mode: Option<bool>) {
    let value = match mode {
        None => 0,
        Some(false) => 1,
        Some(true) => 2,
    };
    PUSH_TO_TALK.store(value, Ordering::Release);
}

/// The call's send threshold: the input sensitivity, or with Push to Talk a level
/// nothing reaches (key up) or everything does (key held).
pub(crate) fn call_threshold_db() -> i16 {
    match PUSH_TO_TALK.load(Ordering::Acquire) {
        1 => i16::MAX,
        2 => i16::MIN,
        _ => send_threshold_db(),
    }
}

/// Push to Talk is the input mode (key held or not).
pub(crate) fn push_to_talk_on() -> bool {
    PUSH_TO_TALK.load(Ordering::Acquire) != 0
}

/// The send gate's and the speaking indicator's threshold, in dBFS.
pub(crate) fn send_threshold_db() -> i16 {
    SENSITIVITY.load(Ordering::Acquire)
}

pub(crate) fn listen_to_mic() -> bool {
    LISTEN.load(Ordering::Acquire)
}

pub(crate) fn input_gain() -> f32 {
    f32::from_bits(INPUT_GAIN.load(Ordering::Acquire))
}
pub(crate) fn output_gain() -> f32 {
    f32::from_bits(OUTPUT_GAIN.load(Ordering::Acquire))
}
pub(crate) fn device_revision() -> u64 {
    DEVICE_REVISION.load(Ordering::Acquire)
}
/// (microphone, speakers) chosen; `None` is the system default.
pub(crate) fn wanted_devices() -> (Option<String>, Option<String>) {
    devices().clone()
}

/// Scale a frame in place (skipped at unity gain).
pub(crate) fn scale(frame: &mut Frame, gain: f32) {
    if gain != 1.0 {
        for sample in frame.iter_mut() {
            *sample *= gain;
        }
    }
}

/// Microphone processing before the send gate: echo cancellation (`echo.rs`, about 9 ms of
/// added latency), automatic gain control, "Voice Isolation" (RNNoise at 48 kHz, two 10 ms
/// hops per 20 ms frame, about 10 ms of added latency) and the microphone volume. Each stage
/// only exists while it is on.
#[derive(Default)]
pub(crate) struct Processing {
    echo: Option<Box<crate::echo::Canceller>>,
    agc: Option<crate::agc::Agc>,
    denoiser: Option<Box<nnnoiseless::DenoiseState<'static>>>,
    /// DeepFilterNet3 on its own thread: once loaded it denoises in RNNoise's place
    /// (RNNoise still detects speech, and covers the few hundred ms it takes to load).
    deep: Option<DeepFilter>,
    /// The equalizer, while a band is moved (see `eq.rs`).
    eq: Option<crate::eq::Equalizer>,
    /// RNNoise's speech probability for the last frame (the larger of its two hops); 0
    /// while Voice Isolation is off.
    speech: f32,
}
impl Processing {
    /// 20 ms the speakers played: the echo canceller's reference (ignored while it is off).
    pub fn played(&mut self, frame: &Frame) {
        if ECHO_CANCELLATION.load(Ordering::Acquire) {
            self.echo.get_or_insert_default().played(frame);
        }
    }
    /// New devices: a new echo path and delay for the canceller to learn from scratch.
    pub fn reset_echo(&mut self) {
        self.echo = None;
    }
    /// Processes `frame` in place; returns the automatic gain it was raised by (dB), which
    /// the send gate discounts so the input sensitivity keeps meaning the microphone's level.
    pub fn apply(&mut self, frame: &mut Frame) -> f32 {
        // First, as in WebRTC: the gain control and denoiser would change the echo path the
        // canceller learns.
        if ECHO_CANCELLATION.load(Ordering::Acquire) {
            self.echo.get_or_insert_default().capture(frame);
        } else {
            self.echo = None;
        }
        // Before noise suppression, which handles soft speech badly.
        let raised = if GAIN_CONTROL.load(Ordering::Acquire) {
            self.agc.get_or_insert_default().apply(frame)
        } else {
            self.agc = None;
            0.0
        };
        if ISOLATION.load(Ordering::Acquire) {
            const HOP: usize = nnnoiseless::DenoiseState::FRAME_SIZE;
            // DeepFilterNet denoises the frame as it came in, not RNNoise's result.
            let input_frame = *frame;
            let denoiser = self
                .denoiser
                .get_or_insert_with(nnnoiseless::DenoiseState::new);
            // RNNoise works on 16-bit-scaled samples.
            let mut input = [0.0f32; HOP];
            let mut output = [0.0f32; HOP];
            let mut speech = 0.0f32;
            for hop in frame.chunks_exact_mut(HOP) {
                for (scaled, sample) in input.iter_mut().zip(hop.iter()) {
                    *scaled = sample * 32_768.0;
                }
                // (Its voice activity estimate comes with the denoising, at no extra cost.)
                speech = speech.max(denoiser.process_frame(&mut output, &input));
                for (sample, denoised) in hop.iter_mut().zip(output.iter()) {
                    *sample = if denoised.is_finite() {
                        (denoised / 32_768.0).clamp(-1.0, 1.0)
                    } else {
                        0.0
                    };
                }
            }
            self.speech = if speech.is_finite() { speech } else { 0.0 };
            self.deep_filter(frame, &input_frame);
        } else {
            self.denoiser = None;
            // (DeepFilterNet3 stays loaded until the call ends, so toggling doesn't reload it.)
            if let Some(deep) = &mut self.deep {
                deep.pause();
            }
            self.speech = 0.0;
        }
        let bands = equalizer();
        if crate::eq::needed(bands) {
            self.eq.get_or_insert_default().apply(frame, bands);
        } else {
            self.eq = None;
        }
        scale(frame, input_gain());
        raised
    }

    /// Replace `frame` (RNNoise's result) with DeepFilterNet3's denoising of `noisy`, once
    /// it is loaded; starts it on first use. When it's late or failed, RNNoise's result stays.
    fn deep_filter(&mut self, frame: &mut Frame, noisy: &Frame) {
        if let Some(out) = self.deep.get_or_insert_with(DeepFilter::start).denoise(noisy) {
            for (sample, denoised) in frame.iter_mut().zip(out) {
                *sample = if denoised.is_finite() { denoised.clamp(-1.0, 1.0) } else { 0.0 };
            }
        }
    }

    /// Whether the last frame sounded like speech to RNNoise (always false while Voice
    /// Isolation is off).
    pub fn speech(&self) -> bool {
        self.speech >= SPEECH_PROBABILITY
    }
}

/// DeepFilterNet3 running on its own thread (its model isn't `Send`), fed whole 20 ms
/// frames through lock-free rings, one frame behind so the audio thread never waits. Stops
/// when dropped (the rings are abandoned).
struct DeepFilter {
    input: rtrb::Producer<f32>,
    output: rtrb::Consumer<f32>,
    worker: std::thread::Thread,
    /// 0 loading, 1 ready, 2 failed.
    state: std::sync::Arc<std::sync::atomic::AtomicU8>,
    /// The previous frame went to it (false at first and after a pause).
    fed: bool,
    /// Frames it was too late with (silence instead).
    late: u32,
}

/// DeepFilterNet3's settings. Its own defaults put out pure silence wherever it judges the
/// sound noise only (a "zero mask" below -10 dB local SNR), which in a noisy room, with the
/// gain control before it, lands inside words: speech cut to bits. Without that stage the
/// noise is still turned down, smoothly; the stage thresholds are its command-line tool's.
fn deep_params() -> df::tract::RuntimeParams {
    // (Measured with speech, room noise and the gain control: 23 of 1142 speech hops came
    // out as silence with the default -10 dB, 10 at -15 dB, none without the stage.)
    df::tract::RuntimeParams::new(1, 0.0, 100.0, -100.0, 35.0, 35.0, df::tract::ReduceMask::MEAN)
}

const FRAME: usize = 960;
/// The longest the audio thread waits for a frame in a burst; past it the frame is silence.
const DEEP_WAIT: std::time::Duration = std::time::Duration::from_millis(5);

impl DeepFilter {
    fn start() -> Self {
        use std::sync::atomic::AtomicU8;
        let (input, mut from_audio) = rtrb::RingBuffer::<f32>::new(FRAME * 4);
        let (mut to_audio, output) = rtrb::RingBuffer::<f32>::new(FRAME * 4);
        let state = std::sync::Arc::new(AtomicU8::new(0));
        let shared = state.clone();
        let spawned = std::thread::Builder::new().name("deepfilter".into()).spawn(move || {
            let started = std::time::Instant::now();
            let mut model = match df::tract::DfTract::new(df::tract::DfParams::default(), &deep_params()) {
                Ok(m) if m.hop_size > 0 && FRAME % m.hop_size == 0 => m,
                Ok(_) => {
                    log::warn!("voice isolation: DeepFilterNet3 has an unexpected hop size; RNNoise stays");
                    return shared.store(2, Ordering::Release);
                }
                Err(e) => {
                    log::warn!("voice isolation: DeepFilterNet3 didn't load ({e:#}); RNNoise stays");
                    return shared.store(2, Ordering::Release);
                }
            };
            log::info!("voice isolation: DeepFilterNet3 ready after {} ms", started.elapsed().as_millis());
            // Late here is a gap in your voice, like the other audio threads.
            let _realtime = crate::timer::Realtime::acquire("noise suppression");
            shared.store(1, Ordering::Release);
            let hop = model.hop_size;
            let (mut noisy, mut clean) = ([0.0f32; FRAME], [0.0f32; FRAME]);
            while !from_audio.is_abandoned() {
                std::thread::park_timeout(std::time::Duration::from_millis(100));
                while from_audio.slots() >= FRAME {
                    let Ok(chunk) = from_audio.read_chunk(FRAME) else { break };
                    let (a, b) = chunk.as_slices();
                    noisy[..a.len()].copy_from_slice(a);
                    noisy[a.len()..].copy_from_slice(b);
                    chunk.commit_all();
                    for (n, c) in noisy.chunks_exact(hop).zip(clean.chunks_exact_mut(hop)) {
                        let (Ok(n), Ok(c)) = (ndarray::ArrayView2::from_shape((1, hop), n), ndarray::ArrayViewMut2::from_shape((1, hop), c)) else {
                            return shared.store(2, Ordering::Release);
                        };
                        if let Err(e) = model.process(n, c) {
                            log::warn!("voice isolation: DeepFilterNet3 failed ({e:#}); RNNoise takes over");
                            return shared.store(2, Ordering::Release);
                        }
                    }
                    // Whole frames only, so the audio side never reads half of one.
                    if let Ok(slot) = to_audio.write_chunk_uninit(FRAME) {
                        let _ = slot.fill_from_iter(clean.iter().copied());
                    }
                }
            }
        });
        let worker = match spawned {
            Ok(handle) => handle.thread().clone(),
            Err(_) => {
                log::warn!("voice isolation: couldn't start DeepFilterNet3; RNNoise stays");
                state.store(2, Ordering::Release);
                std::thread::current()
            }
        };
        Self { input, output, worker, state, fed: false, late: 0 }
    }

    fn ready(&self) -> bool {
        self.state.load(Ordering::Acquire) == 1
    }

    /// Isolation went off: what it still holds is from before.
    fn pause(&mut self) {
        self.fed = false;
    }

    fn drop_frames(&mut self, keep: usize) {
        let extra = self.output.slots().saturating_sub(keep * FRAME) / FRAME * FRAME;
        if extra > 0 {
            if let Ok(c) = self.output.read_chunk(extra) {
                c.commit_all();
            }
        }
    }

    /// The previous frame denoised (one frame of delay), after taking `noisy` for the next.
    /// `None` while it isn't running yet (or failed) and on the first frame after a pause:
    /// RNNoise's result is used then. A frame it's late with is silence rather than
    /// RNNoise's, which isn't in step with it.
    fn denoise(&mut self, noisy: &Frame) -> Option<Frame> {
        if !self.ready() {
            return None;
        }
        // At most one frame waiting: more would put your voice behind.
        self.drop_frames(if self.fed { 1 } else { 0 });
        let was_fed = std::mem::replace(&mut self.fed, false);
        if let Ok(slot) = self.input.write_chunk_uninit(FRAME) {
            let _ = slot.fill_from_iter(noisy.iter().copied());
            self.fed = true;
            self.worker.unpark();
        }
        // The microphone hands over frames in bursts: then the previous one may still be in
        // the works (about 0.6 ms each), as long as it would take on this thread.
        let asked = std::time::Instant::now();
        while was_fed && self.output.slots() < FRAME && asked.elapsed() < DEEP_WAIT && self.ready() {
            std::thread::yield_now();
        }
        let Ok(chunk) = self.output.read_chunk(FRAME) else {
            if was_fed {
                self.late += 1;
                if self.late.is_power_of_two() {
                    log::warn!("voice isolation: DeepFilterNet3 was late with {} frames", self.late);
                }
            }
            return was_fed.then_some([0.0; FRAME]);
        };
        let (a, b) = chunk.as_slices();
        let mut out: Frame = [0.0; FRAME];
        out[..a.len()].copy_from_slice(a);
        out[a.len()..].copy_from_slice(b);
        chunk.commit_all();
        Some(out)
    }
}

/// RNNoise's speech probability from which a frame counts as speech for automatic
/// sensitivity: the activation threshold Discord's own (Krisp) voice detection uses.
const SPEECH_PROBABILITY: f32 = 0.5;

/// One microphone or speaker device.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AudioDevice {
    /// Stable identifier to store in [`AudioSettings`] (survives restarts and replugging).
    pub id: String,
    /// The name Windows shows, e.g. "Microphone (fifine Microphone)".
    pub name: String,
}

/// The system's audio devices.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AudioDevices {
    pub inputs: Vec<AudioDevice>,
    pub outputs: Vec<AudioDevice>,
    /// Names of the current system default microphone and speakers.
    pub default_input: Option<String>,
    pub default_output: Option<String>,
}

/// List the active microphones and speakers. Blocking (a few to tens of milliseconds of
/// system calls): call it off the UI thread.
pub fn audio_devices() -> AudioDevices {
    let host = cpal::default_host();
    let name = |device: &cpal::Device| device.description().ok().map(|d| d.name().to_string());
    let mut out = AudioDevices {
        default_input: host.default_input_device().as_ref().and_then(name),
        default_output: host.default_output_device().as_ref().and_then(name),
        ..AudioDevices::default()
    };
    let Ok(all) = host.devices() else {
        return out;
    };
    for device in all.take(128) {
        let (Ok(id), Some(name)) = (device.id(), name(&device)) else {
            continue;
        };
        let entry = AudioDevice {
            id: id.to_string(),
            name,
        };
        if device.supports_input() {
            out.inputs.push(entry.clone());
        }
        if device.supports_output() {
            out.outputs.push(entry);
        }
    }
    out
}

/// Voice & Video's "Mic Test": the chosen microphone with the call's processing and send
/// gate, played back on the chosen speakers so you hear what others would. Runs until
/// dropped, or stops by itself once [`MicTest::level_db`] has not been read for two seconds
/// (the settings page closed).
pub struct MicTest {
    audio: crate::audio::Audio,
    failure: std::sync::Arc<std::sync::OnceLock<&'static str>>,
}
impl MicTest {
    pub fn start() -> MicTest {
        let failure: std::sync::Arc<std::sync::OnceLock<&'static str>> = Default::default();
        let failed = failure.clone();
        let audio = crate::audio::Audio::start_test(move |error| {
            let _ = failed.set(error);
        });
        MicTest { audio, failure }
    }
    /// Microphone level after processing, in dBFS (-100 when silent or not open yet).
    pub fn level_db(&self) -> f32 {
        self.audio.test_level()
    }
    /// Still capturing (false after a failure or the idle stop).
    pub fn is_running(&self) -> bool {
        self.failure.get().is_none() && self.audio.running()
    }
    /// Why the test cannot hear anything, if it cannot.
    pub fn error(&self) -> Option<&'static str> {
        self.failure.get().copied().or_else(|| {
            self.audio
                .microphone_missing()
                .then_some("No microphone is available")
        })
    }
}

/// The preferences are process-wide: tests that change them take turns.
#[cfg(test)]
pub(crate) fn test_serial() -> std::sync::MutexGuard<'static, ()> {
    static SERIAL: Mutex<()> = Mutex::new(());
    SERIAL.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preferences_round_trip_and_clamp() {
        let _serial = test_serial();
        let before = device_revision();
        set_audio_settings(&AudioSettings {
            input_device: Some("wasapi:mic".into()),
            output_device: None,
            input_volume: 3.0,
            output_volume: f32::NAN,
            voice_isolation: true,
            echo_cancellation: true,
            automatic_gain_control: true,
            listen_to_mic: true,
            input_sensitivity_db: -200.0,
            automatic_sensitivity: true,
            stream_attenuation: 7.0,
            equalizer_db: [30.0, f32::NAN, -30.0],
        });
        let now = audio_settings();
        assert_eq!(now.equalizer_db, [12.0, 0.0, -12.0], "bands stay within 12 dB, and a bad value is flat");
        assert!(now.listen_to_mic && now.echo_cancellation);
        assert_eq!(now.input_sensitivity_db, -80.0);
        assert_eq!(now.input_device.as_deref(), Some("wasapi:mic"));
        assert_eq!((now.input_volume, now.output_volume), (1.0, 1.0));
        assert!(now.voice_isolation && now.automatic_gain_control && now.automatic_sensitivity);
        assert!(automatic_sensitivity(), "with Voice Isolation on");
        assert_eq!(now.stream_attenuation, 1.0);
        assert!(device_revision() > before);
        // Changing only volumes keeps the device revision (no device reopen).
        let revision = device_revision();
        set_audio_settings(&AudioSettings {
            output_volume: 1.5,
            ..now.clone()
        });
        assert_eq!(device_revision(), revision);
        assert_eq!(output_gain(), 1.5);
        set_audio_settings(&AudioSettings::default());
    }

    #[test]
    fn camera_adjustments_sanitize_non_finite_values() {
        let _serial = test_serial();
        set_camera_adjustments(CameraAdjustments {
            flip_horizontal: true,
            brightness: f32::NAN,
            exposure: f32::INFINITY,
            contrast: f32::NEG_INFINITY,
            saturation: 2.5,
        });
        let now = camera_adjustments();
        set_camera_adjustments(CameraAdjustments::default());
        assert!(now.flip_horizontal);
        assert_eq!(now.brightness, 0.0);
        assert_eq!(now.exposure, 0.0);
        assert_eq!(now.contrast, 0.0);
        assert_eq!(now.saturation, 1.0);
    }

    #[test]
    fn the_equalizer_runs_only_while_a_band_is_moved() {
        let _serial = test_serial();
        let mut processing = Processing::default();
        let mut frame = [0.1f32; 960];
        processing.apply(&mut frame);
        assert!(processing.eq.is_none() && frame == [0.1; 960], "flat: no stage, the microphone as it is");
        // A steady level is all bass: the low shelf's +9 dB takes 0.1 to about 0.28.
        set_audio_settings(&AudioSettings { equalizer_db: [9.0, 0.0, 0.0], ..Default::default() });
        for _ in 0..5 {
            frame = [0.1; 960];
            processing.apply(&mut frame);
        }
        assert!(processing.eq.is_some() && (frame[959] - 0.28).abs() < 0.02, "got {}", frame[959]);
        set_audio_settings(&AudioSettings::default());
        frame = [0.1; 960];
        processing.apply(&mut frame);
        assert!(processing.eq.is_none() && frame == [0.1; 960], "back to flat, the stage is freed");
    }

    #[test]
    fn white_noise_is_not_speech() {
        let _serial = test_serial();
        let mut processing = Processing::default();
        ISOLATION.store(true, Ordering::Release);
        // Fresh white noise each frame: RNNoise denoises it and doesn't call it speech.
        let mut seed = 1u32;
        for _ in 0..50 {
            let mut frame: Frame = std::array::from_fn(|_| {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                (seed >> 8) as f32 / 16_777_216.0 * 0.1 - 0.05
            });
            processing.apply(&mut frame);
        }
        assert!(!processing.speech(), "steady noise isn't speech");
        ISOLATION.store(false, Ordering::Release);
    }

    #[test]
    fn deep_filter_takes_over_once_loaded_and_quietens_noise() {
        let _serial = test_serial();
        // A failure here must not leave isolation on for the tests after it.
        struct IsolationOff;
        impl Drop for IsolationOff {
            fn drop(&mut self) {
                ISOLATION.store(false, Ordering::Release);
            }
        }
        let _off = IsolationOff;
        let mut processing = Processing::default();
        ISOLATION.store(true, Ordering::Release);
        let mut seed = 1u32;
        let mut noise = || -> Frame {
            std::array::from_fn(|_| {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                ((seed >> 8) as f32 / (1u32 << 24) as f32 - 0.5) * 0.2
            })
        };
        // RNNoise covers the frames until the model is ready.
        let started = std::time::Instant::now();
        while !processing.deep.as_ref().is_some_and(DeepFilter::ready) {
            // (A busy CI runner shares its cores with the other tests: loading can take a while.)
            let state = processing.deep.as_ref().map(|d| d.state.load(Ordering::Acquire));
            assert_ne!(state, Some(2), "DeepFilterNet3 failed to load or run");
            assert!(started.elapsed().as_secs() < 120, "DeepFilterNet3 still loading after 120 s");
            let mut f = noise();
            processing.apply(&mut f);
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        let (mut before, mut after) = (0.0f32, 0.0f32);
        for i in 0..100 {
            // (Real frames come 20 ms apart; the worker answers in well under that.)
            std::thread::sleep(std::time::Duration::from_millis(5));
            let mut f = noise();
            let energy = f.iter().map(|s| s * s).sum::<f32>();
            processing.apply(&mut f);
            assert!(f.iter().all(|s| s.is_finite() && s.abs() <= 1.0));
            if i >= 50 {
                before += energy;
                after += f.iter().map(|s| s * s).sum::<f32>();
            }
        }
        assert!(after < before / 4.0, "noise {before} became {after}");
        // A burst (frames back to back, as the microphone hands them over) stays sound.
        for _ in 0..5 {
            let mut f: Frame = noise();
            for (i, s) in f.iter_mut().enumerate() {
                *s += 0.3 * (i as f32 * 220.0 * std::f32::consts::TAU / 48_000.0).sin();
            }
            processing.apply(&mut f);
        }
        assert_eq!(processing.deep.as_ref().map(|d| d.late), Some(0), "a frame of a burst came out silent");
        ISOLATION.store(false, Ordering::Release);
        processing.apply(&mut noise());
        assert!(processing.deep.is_some(), "turning it off keeps the model until the call ends");
    }

    #[test]
    fn processing_scales_and_denoises_finitely() {
        let _serial = test_serial();
        let mut processing = Processing::default();
        INPUT_GAIN.store(0.5f32.to_bits(), Ordering::Release);
        let mut frame = [0.4f32; 960];
        processing.apply(&mut frame);
        assert!(frame.iter().all(|s| (*s - 0.2).abs() < 1e-6));
        ISOLATION.store(true, Ordering::Release);
        let mut noisy: Frame = std::array::from_fn(|i| ((i * 7919) % 200) as f32 / 1000.0 - 0.1);
        for _ in 0..10 {
            processing.apply(&mut noisy);
        }
        assert!(noisy.iter().all(|s| s.is_finite() && s.abs() <= 1.0));
        assert!(processing.denoiser.is_some());
        ISOLATION.store(false, Ordering::Release);
        processing.apply(&mut noisy);
        assert!(processing.denoiser.is_none(), "Studio frees the denoiser");
        assert!(!processing.speech() && !automatic_sensitivity(), "nothing detects speech without it");
        INPUT_GAIN.store(1.0f32.to_bits(), Ordering::Release);
    }

    #[test]
    fn echo_is_cancelled_first_and_freed_when_off() {
        let _serial = test_serial();
        let (far, echo) = crate::echo::test_call(3, 60);
        let frame = |samples: &[f32], k: usize| -> Frame { samples[k * 960..(k + 1) * 960].try_into().unwrap() };
        let mut processing = Processing::default();
        // Off: nothing is kept for the speakers' audio, and the echo goes through.
        processing.played(&frame(&far, 0));
        assert!(processing.echo.is_none());
        ECHO_CANCELLATION.store(true, Ordering::Release);
        let (mut heard, mut cleaned) = (0.0f64, 0.0f64);
        for k in 0..far.len() / 960 {
            processing.played(&frame(&far, k));
            let mut mic = frame(&echo, k);
            processing.apply(&mut mic);
            if k >= 100 {
                heard += frame(&echo, k).iter().map(|s| f64::from(*s).powi(2)).sum::<f64>();
                cleaned += mic.iter().map(|s| f64::from(*s).powi(2)).sum::<f64>();
            }
        }
        assert!(10.0 * (heard / cleaned).log10() > 25.0, "the echo should be gone after two seconds");
        // A new device starts the canceller over; turning it off frees it.
        processing.reset_echo();
        assert!(processing.echo.is_none());
        processing.played(&frame(&far, 0));
        assert!(processing.echo.is_some());
        ECHO_CANCELLATION.store(false, Ordering::Release);
        let mut mic = frame(&echo, 0);
        processing.apply(&mut mic);
        assert!(processing.echo.is_none());
        assert_eq!(mic, frame(&echo, 0), "off leaves the microphone as it is");
    }

    /// This machine's device list as LiteCord sees it:
    /// `cargo test -p voice --lib -- --ignored --nocapture list_devices`.
    #[test]
    #[ignore]
    fn list_devices() {
        let start = std::time::Instant::now();
        let devices = audio_devices();
        println!("listed in {:?}", start.elapsed());
        println!("default input: {:?}", devices.default_input);
        println!("default output: {:?}", devices.default_output);
        for (kind, list) in [("input", &devices.inputs), ("output", &devices.outputs)] {
            for device in list {
                println!("{kind}: {} [{}]", device.name, device.id);
            }
        }
    }

    /// CPU cost of Voice Isolation: `cargo test -p voice --release -- --ignored --nocapture rnnoise_cost`.
    #[test]
    #[ignore]
    fn rnnoise_cost() {
        let _serial = test_serial();
        ISOLATION.store(true, Ordering::Release);
        let mut processing = Processing::default();
        // A tone over noise, fresh each frame (silence would take RNNoise's shortcut).
        let input: Frame = std::array::from_fn(|i| (i as f32 * 0.05).sin() * 0.2 + ((i * 7919) % 200) as f32 / 4000.0);
        let frames = 500; // 10 s of audio
        let start = std::time::Instant::now();
        for _ in 0..frames {
            let mut frame = input;
            processing.apply(&mut frame);
        }
        let per_frame = start.elapsed() / frames;
        ISOLATION.store(false, Ordering::Release);
        println!("RNNoise: {per_frame:?} per 20 ms frame = {:.2}% of one core", per_frame.as_secs_f64() / 0.02 * 100.0);
    }

    /// CPU cost of Echo Cancellation (the played audio and the microphone, while the far end
    /// talks): `cargo test -p voice --release -- --ignored --nocapture echo_cancellation_cost`.
    #[test]
    #[ignore]
    fn echo_cancellation_cost() {
        let _serial = test_serial();
        ECHO_CANCELLATION.store(true, Ordering::Release);
        let mut processing = Processing::default();
        let (far, echo) = crate::echo::test_call(10, 80);
        let frames: Vec<(Frame, Frame)> = (0..far.len() / 960)
            .map(|k| {
                let range = k * 960..(k + 1) * 960;
                (far[range.clone()].try_into().unwrap(), echo[range].try_into().unwrap())
            })
            .collect();
        let start = std::time::Instant::now();
        for (played, heard) in &frames {
            processing.played(played);
            let mut frame = *heard;
            processing.apply(&mut frame);
        }
        let per_frame = start.elapsed() / frames.len() as u32;
        ECHO_CANCELLATION.store(false, Ordering::Release);
        println!("Echo cancellation: {per_frame:?} per 20 ms frame = {:.2}% of one core", per_frame.as_secs_f64() / 0.02 * 100.0);
    }
}
