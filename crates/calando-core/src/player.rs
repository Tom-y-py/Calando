use std::fs::File;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use rtrb::{Consumer, Producer, RingBuffer};
use symphonia::core::audio::Channels;
use symphonia::core::codecs::audio::{AudioDecoder, AudioDecoderOptions};
use symphonia::core::codecs::registry::CodecRegistry;
use symphonia::core::errors::{Error as SymError, SeekErrorKind};
use symphonia::core::formats::probe::Hint;
use symphonia::core::formats::{FormatOptions, FormatReader, SeekMode, SeekTo, TrackType};
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;
use symphonia::core::units::{Time, TimeBase, Timestamp};

use crate::config::Levelling;
use crate::convert::{Converter, OUT_CHANNELS};
use crate::gain;
use crate::trim::{self, Trim};

/// Room for about 2.7 s at 48 kHz (the output is always stereo).
const BUFFER_SAMPLES: usize = 1 << 18;
const POSITION_EVERY: Duration = Duration::from_secs(1);
/// How often the outputs are looked at while none is left.
const OUTPUT_RETRY: Duration = Duration::from_secs(1);
/// cpal reports a device change before PipeWire's device list shows it, so the outputs are
/// looked at again this often, for `OUTPUT_SETTLE` after each change.
const OUTPUT_RECHECK: Duration = Duration::from_millis(250);
const OUTPUT_SETTLE: Duration = Duration::from_secs(2);

#[derive(Debug, Clone, PartialEq)]
pub enum PlayerEvent {
    /// The first sound of the file has been handed to the audio output.
    Started,
    /// The next file, given with `set_next`, has started without a gap; positions now count
    /// in it.
    Advanced(PathBuf),
    /// How much of the file that ended was heard; comes just before `Advanced`.
    Heard(Duration),
    Position(Duration),
    Finished,
    /// A file could not be played, or stopped partway; `Finished` or `Advanced` follows, as
    /// at the end of any file.
    Unplayable {
        path: PathBuf,
        problem: FileProblem,
    },
    /// No audio output is left to play into, or the one in use broke. Sent with play
    /// number 0: it is about the player, not one play.
    OutputLost,
    /// An audio output can be used again after `OutputLost`; also sent with play number 0.
    OutputBack,
    Error(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileProblem {
    Missing,
    NoPermission,
    /// It could not be opened as audio.
    Unreadable,
    /// It opened but broke partway; what came before was played.
    Damaged,
}

/// Receives the player's events, with the number of the play they belong to.
type Sink = Arc<dyn Fn(u64, PlayerEvent) + Send + Sync>;

/// What a session's threads call to report an event; the play number is already filled in.
type Events = Arc<dyn Fn(PlayerEvent) + Send + Sync>;

/// Plays one file at a time. Results and errors go to the sink given to `new`.
pub struct Player {
    sink: Sink,
    plays: u64,
    session: Option<Session>,
    /// The factor the output multiplies by, as f32 bits; kept across plays.
    volume: Arc<AtomicU32>,
    levelling: Levelling,
    output: Arc<OutputWatch>,
}

impl Player {
    pub fn new(sink: impl Fn(u64, PlayerEvent) + Send + Sync + 'static) -> Self {
        let sink: Sink = Arc::new(sink);
        let output = Arc::new(OutputWatch::default());
        {
            let (output, sink) = (output.clone(), sink.clone());
            std::thread::spawn(move || watch_outputs(output, sink));
        }
        Self {
            sink,
            plays: 0,
            session: None,
            volume: Arc::new(AtomicU32::new(1.0f32.to_bits())),
            levelling: Levelling::Off,
            output,
        }
    }

    /// Takes effect at once, faded over one output block so it does not click.
    pub fn set_volume(&mut self, factor: f32) {
        self.volume.store(factor.to_bits(), Ordering::Release);
    }

    /// Takes effect from the next file opened.
    pub fn set_levelling(&mut self, levelling: Levelling) {
        self.levelling = levelling;
    }

    /// Starts a file and returns its play number. Events from earlier plays can still be on
    /// their way after this returns; the number tells them apart.
    pub fn play(&mut self, path: &Path) -> u64 {
        self.stop();
        self.plays += 1;
        let (sink, play) = (self.sink.clone(), self.plays);
        let events: Events = Arc::new(move |event| sink(play, event));
        self.output.check();
        let started = Session::start(
            path,
            events.clone(),
            self.volume.clone(),
            self.levelling,
            self.output.clone(),
        );
        match started {
            Ok(session) => self.session = Some(session),
            Err(StartError::File(problem)) => {
                let path = path.to_path_buf();
                events(PlayerEvent::Unplayable { path, problem });
                events(PlayerEvent::Finished);
            }
            // A real output that refuses a stream is not a lost output: waiting for one to
            // come back would retry every second for ever.
            Err(StartError::Output(reason)) if self.output.present() => {
                events(PlayerEvent::Error(format!("audio output: {reason}")))
            }
            Err(StartError::Output(_)) => {
                self.output.broken();
                events(PlayerEvent::OutputLost);
            }
        }
        play
    }

    /// Makes the player act as if no audio output were left (`false`) or one had come back.
    #[cfg(feature = "test-internals")]
    pub fn pretend_output(&self, present: bool) {
        let mut state = self.output.state.lock().expect("outputs");
        state.pretend = Some(present);
        state.checks += 1;
        self.output.wake.notify_all();
    }

    pub fn pause(&mut self) {
        if let Some(session) = &self.session {
            session.shared.paused.store(true, Ordering::Release);
        }
    }

    pub fn resume(&mut self) {
        if let Some(session) = &self.session {
            session.shared.paused.store(false, Ordering::Release);
        }
    }

    /// The file to go on with, without a gap, when the current one ends. A file that cannot be
    /// opened ends the play instead: `Finished` comes, and the caller starts the next file
    /// itself.
    pub fn set_next(&mut self, path: Option<PathBuf>) {
        if let Some(session) = &self.session {
            let mut next = session.shared.next.lock().expect("next");
            next.path = path;
            next.version += 1;
        }
    }

    pub fn seek(&mut self, position: Duration) {
        if let Some(session) = &self.session {
            session.send(Command::Seek(position));
        }
    }

    pub fn stop(&mut self) {
        self.session = None;
    }

    /// How much of the current file has been heard since it was opened: the sound played, so
    /// not what a pause or a seek left out.
    pub fn heard(&self) -> Duration {
        self.session
            .as_ref()
            .map_or(Duration::ZERO, |s| s.shared.heard())
    }

    /// Counts what is heard of the current file from here on.
    pub fn forget_heard(&mut self) {
        if let Some(session) = &self.session {
            let shared = &session.shared;
            (shared.heard_from).store(shared.played.load(Ordering::Acquire), Ordering::Release);
        }
    }

    /// Where playback is in the current file, counted from the sound actually played.
    pub fn position(&self) -> Option<Duration> {
        self.session.as_ref().map(|s| s.shared.position())
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        self.stop();
        // Not joined: it may be waiting on PipeWire, and closing must not wait with it.
        self.output.state.lock().expect("outputs").quit = true;
        self.output.wake.notify_all();
    }
}

/// Tells the player when no audio output is left, and when one is back.
#[derive(Default)]
struct OutputWatch {
    state: Mutex<WatchState>,
    wake: Condvar,
}

#[derive(Default)]
struct WatchState {
    /// Counts the requests to look at the outputs again.
    checks: u64,
    /// The output in use broke: it counts as lost whatever the outputs look like, and is
    /// looked at again after a while.
    broken: bool,
    quit: bool,
    #[cfg(feature = "test-internals")]
    pretend: Option<bool>,
}

impl OutputWatch {
    fn check(&self) {
        self.state.lock().expect("outputs").checks += 1;
        self.wake.notify_all();
    }

    fn broken(&self) {
        self.state.lock().expect("outputs").broken = true;
        self.wake.notify_all();
    }

    fn present(&self) -> bool {
        #[cfg(feature = "test-internals")]
        if let Some(present) = self.state.lock().expect("outputs").pretend {
            return present;
        }
        real_output_present()
    }
}

/// Looks at the outputs when asked to, again for a while after that, and every
/// `OUTPUT_RETRY` while none is left, and reports the changes.
fn watch_outputs(output: Arc<OutputWatch>, sink: Sink) {
    let mut lost = false;
    let mut seen = 0;
    let mut settle_until = Instant::now();
    loop {
        let broken = {
            let mut state = output.state.lock().expect("outputs");
            loop {
                if state.quit {
                    return;
                }
                if state.broken || state.checks != seen {
                    settle_until = Instant::now() + OUTPUT_SETTLE;
                    break;
                }
                let wait = if Instant::now() < settle_until {
                    Some(OUTPUT_RECHECK)
                } else if lost {
                    Some(OUTPUT_RETRY)
                } else {
                    None
                };
                match wait {
                    Some(wait) => {
                        let (next, waited) =
                            output.wake.wait_timeout(state, wait).expect("outputs");
                        state = next;
                        if waited.timed_out() {
                            break;
                        }
                    }
                    None => state = output.wake.wait(state).expect("outputs"),
                }
            }
            seen = state.checks;
            std::mem::take(&mut state.broken)
        };
        let present = !broken && output.present();
        if present == lost {
            lost = !present;
            sink(
                0,
                if lost {
                    PlayerEvent::OutputLost
                } else {
                    PlayerEvent::OutputBack
                },
            );
        }
    }
}

/// Whether an output someone can hear exists. With none left PipeWire offers a "Dummy
/// Output" (auto_null) that plays into nothing; it and cpal's stand-ins for "the default
/// output" do not count. cpal also lists the apps playing on PipeWire as outputs; real outputs
/// differ from them by also offering capture of what they play.
fn real_output_present() -> bool {
    let host = cpal::default_host();
    let pipewire = host.id() == cpal::HostId::PipeWire;
    let Ok(devices) = host.output_devices() else {
        return false;
    };
    devices
        .filter(|d| !pipewire || d.supports_input())
        .filter_map(|d| d.id().ok())
        .any(|id| !matches!(id.id(), "sink_default" | "output_default" | "auto_null"))
}

enum StartError {
    File(FileProblem),
    Output(String),
}

enum Command {
    Seek(Duration),
}

/// State shared by the caller, the decoding thread, the output callback and the watcher.
struct Shared {
    /// The output's sample rate; all frame counts here are at this rate.
    rate: u32,
    levelling: Levelling,
    volume: Arc<AtomicU32>,
    /// Frames the output has played.
    played: AtomicU64,
    /// `played` minus this is the position in the file, in frames.
    start: AtomicI64,
    /// `played` minus this is what was heard of the file.
    heard_from: AtomicU64,
    /// Total frames handed to the output once the file is fully decoded.
    end: AtomicU64,
    paused: AtomicBool,
    /// Set by the decoder to have the output drop what it holds (after a seek).
    flush: AtomicBool,
    pending_commands: AtomicUsize,
    quit: AtomicBool,
    /// The file to go on with when the current one is fully decoded.
    next: Mutex<Next>,
    /// A file the decoder has gone on with that the output has not reached: the `played`
    /// count where it starts, and its path.
    boundary: Mutex<Option<(u64, PathBuf)>>,
}

/// The file to go on with. `version` counts the caller's changes, so a file the decoder took
/// and has to give back (after a seek) does not undo a change made since.
#[derive(Default)]
struct Next {
    path: Option<PathBuf>,
    version: u64,
}

impl Shared {
    fn position(&self) -> Duration {
        let frames = (self.played.load(Ordering::Acquire) as i64
            - self.start.load(Ordering::Acquire))
        .max(0);
        Duration::from_secs_f64(frames as f64 / f64::from(self.rate))
    }

    fn heard(&self) -> Duration {
        self.heard_at(self.played.load(Ordering::Acquire))
    }

    fn heard_at(&self, played: u64) -> Duration {
        let frames = played.saturating_sub(self.heard_from.load(Ordering::Acquire));
        Duration::from_secs_f64(frames as f64 / f64::from(self.rate))
    }
}

struct Session {
    shared: Arc<Shared>,
    commands: Sender<Command>,
    _stream: cpal::Stream,
    threads: Vec<JoinHandle<()>>,
}

impl Session {
    fn start(
        path: &Path,
        events: Events,
        volume: Arc<AtomicU32>,
        levelling: Levelling,
        output: Arc<OutputWatch>,
    ) -> Result<Self, StartError> {
        let file = OpenFile::open(path, levelling).map_err(StartError::File)?;
        let (device, rate) = output_device().map_err(StartError::Output)?;
        let shared = Arc::new(Shared {
            rate,
            levelling,
            volume,
            played: AtomicU64::new(0),
            start: AtomicI64::new(0),
            heard_from: AtomicU64::new(0),
            end: AtomicU64::new(u64::MAX),
            paused: AtomicBool::new(false),
            flush: AtomicBool::new(false),
            pending_commands: AtomicUsize::new(0),
            quit: AtomicBool::new(false),
            next: Mutex::new(Next::default()),
            boundary: Mutex::new(None),
        });
        let (producer, consumer) = RingBuffer::<f32>::new(BUFFER_SAMPLES);
        let stream = open_output(
            &device,
            rate,
            consumer,
            shared.clone(),
            events.clone(),
            output,
        )
        .map_err(StartError::Output)?;
        let (commands, received) = mpsc::channel();
        let path = path.to_path_buf();
        let decoder = {
            let (shared, events) = (shared.clone(), events.clone());
            std::thread::spawn(move || decode(path, file, producer, received, shared, events))
        };
        let watcher = {
            let shared = shared.clone();
            std::thread::spawn(move || watch(shared, events))
        };
        Ok(Self {
            shared,
            commands,
            _stream: stream,
            threads: vec![decoder, watcher],
        })
    }

    fn send(&self, command: Command) {
        self.shared.pending_commands.fetch_add(1, Ordering::AcqRel);
        let _ = self.commands.send(command);
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        self.shared.quit.store(true, Ordering::Release);
        for thread in self.threads.drain(..) {
            let _ = thread.join();
        }
    }
}

struct OpenFile {
    format: Box<dyn FormatReader>,
    decoder: Box<dyn AudioDecoder>,
    track_id: u32,
    time_base: Option<TimeBase>,
    rate: u32,
    channels: usize,
    layout: Channels,
    /// The ReplayGain factor its samples are multiplied by.
    gain: f32,
    /// The part of the decoded frames that is the track (MP4 priming and padding left out).
    trim: Trim,
}

impl OpenFile {
    fn open(path: &Path, levelling: Levelling) -> Result<Self, FileProblem> {
        let file = File::open(path).map_err(|e| match e.kind() {
            std::io::ErrorKind::NotFound => FileProblem::Missing,
            std::io::ErrorKind::PermissionDenied => FileProblem::NoPermission,
            _ => FileProblem::Unreadable,
        })?;
        let fail = |_| FileProblem::Unreadable;
        let mss = MediaSourceStream::new(Box::new(file), Default::default());
        let mut hint = Hint::new();
        if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
            hint.with_extension(ext);
        }
        let mut format = symphonia::default::get_probe()
            .probe(
                &hint,
                mss,
                FormatOptions::default(),
                MetadataOptions::default(),
            )
            .map_err(fail)?;
        let track = format
            .default_track(TrackType::Audio)
            .ok_or(FileProblem::Unreadable)?;
        let params = track
            .codec_params
            .as_ref()
            .and_then(|p| p.audio())
            .ok_or(FileProblem::Unreadable)?;
        let rate = params.sample_rate.ok_or(FileProblem::Unreadable)?;
        // A broken header could claim gigahertz, which would make the resampler huge.
        if !(1..=768_000).contains(&rate) {
            return Err(FileProblem::Unreadable);
        }
        let layout = params
            .channels
            .clone()
            .filter(|c| c.count() > 0)
            .ok_or(FileProblem::Unreadable)?;
        let channels = layout.count();
        let header_gain = params.extra_data.as_deref().map_or(1.0, gain::opus_header);
        let decoder = codecs()
            .make_audio_decoder(params, &AudioDecoderOptions::default())
            .map_err(fail)?;
        let (track_id, time_base) = (track.id, track.time_base);
        let trim = trim::read(path, format.as_mut(), track_id, rate);
        Ok(Self {
            format,
            decoder,
            track_id,
            time_base,
            rate,
            channels,
            layout,
            gain: gain::level(path, levelling) * header_gain,
            trim,
        })
    }

    /// Frames at the file's own rate, as they are trimmed and skipped before converting.
    fn frames(&self, ts: Timestamp) -> u64 {
        let ts = Timestamp::new(ts.get().max(0));
        match self.time_base {
            Some(tb) => {
                (tb.calc_time_saturating(ts).as_secs_f64() * f64::from(self.rate)).round() as u64
            }
            None => ts.get() as u64,
        }
    }

    fn converter(&self, out_rate: u32) -> Converter {
        Converter::new(self.rate, &self.layout, out_rate)
    }
}

/// Symphonia's own decoders, and libopus for Opus, which Symphonia lacks.
fn codecs() -> &'static CodecRegistry {
    static CODECS: OnceLock<CodecRegistry> = OnceLock::new();
    CODECS.get_or_init(|| {
        let mut codecs = CodecRegistry::new();
        symphonia::default::register_enabled_codecs(&mut codecs);
        codecs.register_audio_decoder::<symphonia_adapter_libopus::OpusDecoder>();
        codecs
    })
}

/// The default output and the sample rate it runs at, which every file is converted to.
fn output_device() -> Result<(cpal::Device, u32), String> {
    let device = cpal::default_host()
        .default_output_device()
        .ok_or("no audio output device")?;
    let config = device
        .default_output_config()
        .map_err(|e| format!("could not read the audio output's settings: {e}"))?;
    match config.sample_rate() {
        0 => Err("the audio output reports a sample rate of 0".to_string()),
        rate => Ok((device, rate)),
    }
}

fn open_output(
    device: &cpal::Device,
    rate: u32,
    mut consumer: Consumer<f32>,
    shared: Arc<Shared>,
    events: Events,
    output: Arc<OutputWatch>,
) -> Result<cpal::Stream, String> {
    let channels = OUT_CHANNELS;
    // The factor last used; a change fades from it to the new one over one block.
    let mut volume = f32::from_bits(shared.volume.load(Ordering::Acquire));
    let config = cpal::StreamConfig {
        channels: channels as cpal::ChannelCount,
        sample_rate: rate,
        buffer_size: cpal::BufferSize::Default,
    };
    let stream = device
        .build_output_stream(
            config,
            move |data: &mut [f32], _: &cpal::OutputCallbackInfo| {
                if shared.flush.load(Ordering::Acquire) {
                    while consumer.pop().is_ok() {}
                    shared.flush.store(false, Ordering::Release);
                }
                // Pausing keeps the stream running with silence, so a seek while paused
                // can still flush the buffer.
                let available = if shared.paused.load(Ordering::Acquire) {
                    0
                } else {
                    let n = consumer.slots().min(data.len());
                    // Only whole frames, so the channels never get swapped.
                    n - n % channels
                };
                if let Ok(chunk) = consumer.read_chunk(available) {
                    let (a, b) = chunk.as_slices();
                    data[..a.len()].copy_from_slice(a);
                    data[a.len()..a.len() + b.len()].copy_from_slice(b);
                    chunk.commit_all();
                }
                let target = f32::from_bits(shared.volume.load(Ordering::Acquire));
                let frames = available / channels;
                if frames > 0 && (target != 1.0 || volume != 1.0) {
                    let step = (target - volume) / frames as f32;
                    for (i, frame) in data[..available].chunks_exact_mut(channels).enumerate() {
                        let g = if i + 1 == frames {
                            target
                        } else {
                            volume + step * (i + 1) as f32
                        };
                        frame.iter_mut().for_each(|s| *s *= g);
                    }
                    volume = target;
                }
                data[available..].fill(0.0);
                shared
                    .played
                    .fetch_add((available / channels) as u64, Ordering::AcqRel);
            },
            move |err: cpal::Error| match err.kind() {
                // PipeWire moved the sound to another output, perhaps the Dummy Output.
                cpal::ErrorKind::DeviceChanged => output.check(),
                cpal::ErrorKind::DeviceNotAvailable
                | cpal::ErrorKind::StreamInvalidated
                | cpal::ErrorKind::HostUnavailable => output.broken(),
                cpal::ErrorKind::Xrun | cpal::ErrorKind::RealtimeDenied => {}
                _ => events(PlayerEvent::Error(format!("audio output: {err}"))),
            },
            None,
        )
        .map_err(|e| format!("could not open the audio output: {e}"))?;
    stream
        .play()
        .map_err(|e| format!("could not start the audio output: {e}"))?;
    Ok(stream)
}

enum Pushed {
    All,
    Interrupted,
    Quit,
}

fn push(producer: &mut Producer<f32>, mut samples: &[f32], shared: &Shared) -> Pushed {
    while !samples.is_empty() {
        if shared.quit.load(Ordering::Acquire) {
            return Pushed::Quit;
        }
        // A full buffer while paused would otherwise hold a seek back until resume.
        if shared.pending_commands.load(Ordering::Acquire) > 0 {
            return Pushed::Interrupted;
        }
        let n = producer.slots().min(samples.len());
        if n == 0 {
            // The buffer holds over a second of audio, so checking for room
            // 20 times a second is plenty and keeps wake-ups (CPU) low.
            std::thread::sleep(Duration::from_millis(50));
            continue;
        }
        if let Ok(mut chunk) = producer.write_chunk(n) {
            let (a, b) = chunk.as_mut_slices();
            a.copy_from_slice(&samples[..a.len()]);
            b.copy_from_slice(&samples[a.len()..n]);
            chunk.commit_all();
        }
        samples = &samples[n..];
    }
    Pushed::All
}

fn decode(
    path: PathBuf,
    mut file: OpenFile,
    mut producer: Producer<f32>,
    commands: Receiver<Command>,
    shared: Arc<Shared>,
    events: Events,
) {
    let fail = |path: &Path, e: &dyn std::fmt::Display| {
        events(PlayerEvent::Error(format!("{}: {e}", path.display())))
    };
    // What was decoded before the break plays; the file ends there.
    let damaged = |path: &Path, frames: u64| {
        events(PlayerEvent::Unplayable {
            path: path.to_path_buf(),
            problem: match frames {
                0 => FileProblem::Unreadable,
                _ => FileProblem::Damaged,
            },
        })
    };
    // The file being decoded and the one the output plays differ between going on with the
    // next file and the output reaching it.
    let mut decoding = path.clone();
    let mut playing = path;
    let mut pushed: u64 = 0;
    // Frames decoded from the file being decoded: a file that breaks before any is unreadable.
    let mut file_frames: u64 = 0;
    let mut samples: Vec<f32> = Vec::new();
    let mut skip_frames: u64 = 0;
    let mut decoded_all = false;
    let mut ended = false;
    let mut taken_version = 0;
    let mut convert = file.converter(shared.rate);
    let mut gains = Gains::new(file.gain);
    let mut converted: Vec<f32> = Vec::new();
    // What the converter held back has gone to the output: a file that follows needs a new one.
    let mut finished = false;

    loop {
        if playing != decoding && shared.boundary.lock().expect("boundary").is_none() {
            playing = decoding.clone();
        }
        match commands.try_recv() {
            Ok(Command::Seek(position)) => {
                shared.pending_commands.fetch_sub(1, Ordering::AcqRel);
                // A seek is in the file the output plays. If the decoder has gone on with the
                // next one, the playing file is opened again and the next one waits its turn.
                let gone_on = shared.boundary.lock().expect("boundary").take();
                let reopened = gone_on.is_some();
                if let Some((_, path)) = gone_on {
                    give_back(&shared, path, taken_version);
                    decoding = playing.clone();
                    match OpenFile::open(&playing, shared.levelling) {
                        Ok(opened) => {
                            file_frames = 0;
                            convert = opened.converter(shared.rate);
                            gains = Gains::new(opened.gain);
                            file = opened;
                        }
                        Err(problem) => {
                            let path = playing.clone();
                            events(PlayerEvent::Unplayable { path, problem });
                            pushed = end_here(&shared);
                            (decoded_all, ended) = (true, false);
                            // The converter holds the file gone on with; nothing may follow in it.
                            finished = true;
                            continue;
                        }
                    }
                }
                match seek(&mut file, position, &shared) {
                    Ok(seeked) => {
                        pushed = seeked.played;
                        skip_frames = seeked.skip;
                        decoded_all = seeked.past_end;
                        ended = false;
                        convert.reset();
                        gains = Gains::new(file.gain);
                        finished = false;
                        shared.end.store(u64::MAX, Ordering::Release);
                    }
                    // The buffer still holds the file gone on with: end the playing file here,
                    // so what follows comes in order.
                    Err(e) if reopened => {
                        fail(&decoding, &format!("seek: {e}"));
                        pushed = end_here(&shared);
                        (decoded_all, ended) = (true, false);
                        shared.end.store(u64::MAX, Ordering::Release);
                    }
                    Err(e) => fail(&decoding, &format!("seek: {e}")),
                }
                continue;
            }
            Err(TryRecvError::Disconnected) => return,
            Err(TryRecvError::Empty) => {}
        }
        if shared.quit.load(Ordering::Acquire) {
            return;
        }
        if decoded_all {
            // One file ahead at most: the next is opened once the output reached this one. A
            // next file given after the end was marked still joins, unless the output is within
            // 0.1 s of the end, where the watcher may already be reporting Finished.
            let ahead = pushed.saturating_sub(shared.played.load(Ordering::Acquire));
            let can_join = !ended || ahead > u64::from(shared.rate) / 10;
            if can_join && shared.boundary.lock().expect("boundary").is_none() {
                if let Some((next, opened, version)) = go_on(&shared) {
                    // The same rate and channels go on in the same converter, so the sound is
                    // resampled as one stream; the boundary is after what it still holds.
                    let follows = !finished && convert.takes(opened.rate, &opened.layout);
                    let held = if follows { convert.held() } else { 0 };
                    if !follows && !finished {
                        match finish(
                            &mut convert,
                            &gains,
                            pushed,
                            &mut converted,
                            &mut producer,
                            &shared,
                        ) {
                            Pushed::All => pushed += (converted.len() / OUT_CHANNELS) as u64,
                            Pushed::Interrupted => {
                                // The converter gave its end away; the seek starts it afresh.
                                finished = true;
                                give_back(&shared, next, version);
                                continue;
                            }
                            Pushed::Quit => return,
                        }
                    }
                    if follows {
                        gains.before = Some((pushed + held, gains.now));
                        gains.now = opened.gain;
                    } else {
                        convert = opened.converter(shared.rate);
                        gains = Gains::new(opened.gain);
                    }
                    finished = false;
                    if ended {
                        shared.end.store(u64::MAX, Ordering::Release);
                        ended = false;
                    }
                    *shared.boundary.lock().expect("boundary") =
                        Some((pushed + held, next.clone()));
                    taken_version = version;
                    skip_frames = 0;
                    file = opened;
                    file_frames = 0;
                    decoding = next;
                    decoded_all = false;
                    continue;
                }
                if !ended {
                    if !finished {
                        match finish(
                            &mut convert,
                            &gains,
                            pushed,
                            &mut converted,
                            &mut producer,
                            &shared,
                        ) {
                            Pushed::All => pushed += (converted.len() / OUT_CHANNELS) as u64,
                            Pushed::Interrupted => {
                                finished = true;
                                continue;
                            }
                            Pushed::Quit => return,
                        }
                        finished = true;
                    }
                    shared.end.store(pushed, Ordering::Release);
                    ended = true;
                }
            }
            std::thread::sleep(Duration::from_millis(50));
            continue;
        }

        let packet = match file.format.next_packet() {
            Ok(Some(p)) => p,
            Ok(None) | Err(SymError::ResetRequired) => {
                decoded_all = true;
                continue;
            }
            Err(_) => {
                damaged(&decoding, file_frames);
                decoded_all = true;
                continue;
            }
        };
        if packet.track_id != file.track_id {
            continue;
        }
        // Where the packet's first frame is in the file, from before the trim; taken from the
        // packet, so a packet that fails to decode cannot shift the trim.
        let at = file.frames(packet.pts);
        let decoded = match file.decoder.decode(&packet) {
            Ok(d) => d,
            Err(SymError::DecodeError(_)) | Err(SymError::IoError(_)) => continue,
            Err(_) => {
                damaged(&decoding, file_frames);
                decoded_all = true;
                continue;
            }
        };
        let channels = file.channels;
        samples.resize(decoded.samples_interleaved(), 0.0);
        decoded.copy_to_slice_interleaved::<f32, _>(&mut samples[..]);
        let frames = samples.len() / channels;
        file_frames += frames as u64;
        let skip = (skip_frames as usize).min(frames);
        skip_frames -= skip as u64;
        let keep_from = (file.trim.start.saturating_sub(at) as usize).clamp(skip, frames);
        let keep_to =
            (file.trim.end().saturating_sub(at).min(frames as u64) as usize).max(keep_from);
        // Past the sound, only the encoder's padding is left.
        if at + frames as u64 >= file.trim.end() {
            decoded_all = true;
        }
        converted.clear();
        convert.convert(
            &samples[keep_from * channels..keep_to * channels],
            &mut converted,
        );
        gains.apply(&mut converted, pushed);
        match push(&mut producer, &converted, &shared) {
            Pushed::All => pushed += (converted.len() / OUT_CHANNELS) as u64,
            // The rest of this packet is dropped; the command that interrupted is a seek.
            Pushed::Interrupted => {}
            Pushed::Quit => return,
        }
    }
}

/// Opens the next file, if there is one. Returns it with the version of the caller's choice
/// it came from.
fn go_on(shared: &Shared) -> Option<(PathBuf, OpenFile, u64)> {
    let (path, version) = {
        let mut next = shared.next.lock().expect("next");
        (next.path.take()?, next.version)
    };
    let opened = OpenFile::open(&path, shared.levelling).ok()?;
    Some((path, opened, version))
}

/// Puts back a next file the decoder took, unless the caller has changed it since.
fn give_back(shared: &Shared, path: PathBuf, version: u64) {
    let mut next = shared.next.lock().expect("next");
    if next.version == version {
        next.path = Some(path);
    }
}

/// Sends the output what the converter still holds at the end of a file.
fn finish(
    convert: &mut Converter,
    gains: &Gains,
    pushed: u64,
    converted: &mut Vec<f32>,
    producer: &mut Producer<f32>,
    shared: &Shared,
) -> Pushed {
    converted.clear();
    convert.finish(converted);
    gains.apply(converted, pushed);
    push(producer, converted, shared)
}

/// The ReplayGain factor for the output: the file's, or before a frame where a file going on
/// in the same converter starts, the one before it.
struct Gains {
    now: f32,
    before: Option<(u64, f32)>,
}

impl Gains {
    fn new(gain: f32) -> Self {
        Self {
            now: gain,
            before: None,
        }
    }

    /// Multiplies output samples whose first frame is number `at`.
    fn apply(&self, samples: &mut [f32], at: u64) {
        let split = match self.before {
            Some((until, gain)) if until > at => {
                let n = ((until - at) as usize * OUT_CHANNELS).min(samples.len());
                scale(&mut samples[..n], gain);
                n
            }
            _ => 0,
        };
        scale(&mut samples[split..], self.now);
    }
}

fn scale(samples: &mut [f32], gain: f32) {
    if gain != 1.0 {
        samples.iter_mut().for_each(|s| *s *= gain);
    }
}

/// Drops what the output holds and returns the frames played, where the file now ends.
fn end_here(shared: &Shared) -> u64 {
    shared.flush.store(true, Ordering::Release);
    while shared.flush.load(Ordering::Acquire) && !shared.quit.load(Ordering::Acquire) {
        std::thread::sleep(Duration::from_millis(1));
    }
    shared.played.load(Ordering::Acquire)
}

struct Seeked {
    /// Frames played so far.
    played: u64,
    /// Decoded frames to skip so the sound starts exactly at the position.
    skip: u64,
    /// The position is at or past the end of the file.
    past_end: bool,
}

/// Seeks and has the output drop the old sound. A position past the end counts as the end,
/// so the next file follows as if this one had played out.
fn seek(file: &mut OpenFile, position: Duration, shared: &Shared) -> Result<Seeked, String> {
    let time = Time::try_from_secs_f64(position.as_secs_f64()).ok_or("position out of range")?;
    let to = SeekTo::Time {
        time,
        track_id: Some(file.track_id),
    };
    let seeked = match file.format.seek(SeekMode::Accurate, to) {
        Ok(seeked) => Some(seeked),
        Err(SymError::SeekError(SeekErrorKind::OutOfRange)) => None,
        Err(e) => return Err(e.to_string()),
    };
    file.decoder.reset();
    shared.flush.store(true, Ordering::Release);
    while shared.flush.load(Ordering::Acquire) && !shared.quit.load(Ordering::Acquire) {
        std::thread::sleep(Duration::from_millis(1));
    }
    let played = shared.played.load(Ordering::Acquire);
    let seek_frames = (position.as_secs_f64() * f64::from(shared.rate)).round() as i64;
    shared
        .start
        .store(played as i64 - seek_frames, Ordering::Release);
    let Some(seeked) = seeked else {
        return Ok(Seeked {
            played,
            skip: 0,
            past_end: true,
        });
    };
    let gap = (seeked.required_ts.get() - seeked.actual_ts.get()).max(0);
    // The track's position is that many frames past the same time in the file. Decoding them
    // too primes the decoder, as at the start of the file, so the sound starts clean.
    Ok(Seeked {
        played,
        skip: file.frames(Timestamp::new(gap)) + file.trim.start,
        past_end: false,
    })
}

fn watch(shared: Arc<Shared>, events: Events) {
    let mut started = false;
    let mut finished = false;
    let mut last_played = 0;
    let mut last_position = Instant::now();
    while !shared.quit.load(Ordering::Acquire) {
        std::thread::sleep(Duration::from_millis(20));
        let played = shared.played.load(Ordering::Acquire);
        if !started && played > 0 {
            started = true;
            events(PlayerEvent::Started);
        }
        let reached = {
            let mut boundary = shared.boundary.lock().expect("boundary");
            match &*boundary {
                // Under the lock, so a seek that finds the boundary gone sets its own start
                // after this one.
                Some((at, _)) if played >= *at => {
                    shared.start.store(*at as i64, Ordering::Release);
                    boundary.take()
                }
                _ => None,
            }
        };
        if let Some((at, next)) = reached {
            let heard = shared.heard_at(at);
            shared.heard_from.store(at, Ordering::Release);
            last_played = played;
            last_position = Instant::now();
            events(PlayerEvent::Heard(heard));
            events(PlayerEvent::Advanced(next));
        }
        let at_end = played >= shared.end.load(Ordering::Acquire);
        if at_end && !finished {
            events(PlayerEvent::Position(shared.position()));
            events(PlayerEvent::Finished);
        }
        finished = at_end;
        if at_end {
            continue;
        }
        let paused = shared.paused.load(Ordering::Acquire);
        if played != last_played && !paused && last_position.elapsed() >= POSITION_EVERY {
            last_played = played;
            last_position = Instant::now();
            events(PlayerEvent::Position(shared.position()));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gains_switch_at_the_boundary_frame() {
        let gains = Gains {
            now: 0.5,
            before: Some((12, 2.0)),
        };
        // Frames 10 to 14 in stereo: 10 and 11 belong to the file before.
        let mut samples = vec![1.0; 10];
        gains.apply(&mut samples, 10);
        assert_eq!(samples, [2.0, 2.0, 2.0, 2.0, 0.5, 0.5, 0.5, 0.5, 0.5, 0.5]);
        let mut later = vec![1.0; 4];
        gains.apply(&mut later, 12);
        assert_eq!(later, [0.5; 4]);
        let mut all_before = vec![1.0; 4];
        gains.apply(&mut all_before, 0);
        assert_eq!(all_before, [2.0; 4]);
    }
}
