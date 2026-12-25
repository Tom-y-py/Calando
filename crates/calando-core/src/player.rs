use std::fs::File;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU64, AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use rtrb::{Consumer, Producer, RingBuffer};
use symphonia::core::codecs::audio::{AudioDecoder, AudioDecoderOptions};
use symphonia::core::errors::Error as SymError;
use symphonia::core::formats::probe::Hint;
use symphonia::core::formats::{FormatOptions, FormatReader, SeekMode, SeekTo, TrackType};
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;
use symphonia::core::units::{Time, TimeBase, Timestamp};

/// Room for about 1.4 s of 96 kHz stereo.
const BUFFER_SAMPLES: usize = 1 << 18;
const POSITION_EVERY: Duration = Duration::from_secs(1);

#[derive(Debug, Clone, PartialEq)]
pub enum PlayerEvent {
    /// The first sound of the file has been handed to the audio output.
    Started,
    Position(Duration),
    Finished,
    Error(String),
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
}

impl Player {
    pub fn new(sink: impl Fn(u64, PlayerEvent) + Send + Sync + 'static) -> Self {
        Self {
            sink: Arc::new(sink),
            plays: 0,
            session: None,
        }
    }

    /// Starts a file and returns its play number. Events from earlier plays can still be on
    /// their way after this returns; the number tells them apart.
    pub fn play(&mut self, path: &Path) -> u64 {
        self.stop();
        self.plays += 1;
        let (sink, play) = (self.sink.clone(), self.plays);
        let events: Events = Arc::new(move |event| sink(play, event));
        match Session::start(path, events.clone()) {
            Ok(session) => self.session = Some(session),
            Err(e) => events(PlayerEvent::Error(e)),
        }
        play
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

    pub fn seek(&mut self, position: Duration) {
        if let Some(session) = &self.session {
            session.send(Command::Seek(position));
        }
    }

    pub fn stop(&mut self) {
        self.session = None;
    }

    /// Where playback is in the current file, counted from the sound actually played.
    pub fn position(&self) -> Option<Duration> {
        self.session.as_ref().map(|s| s.shared.position())
    }
}

enum Command {
    Seek(Duration),
}

/// State shared by the caller, the decoding thread, the output callback and the watcher.
struct Shared {
    rate: u32,
    /// Frames of the file the output has played.
    played: AtomicU64,
    /// `played` minus this is the position in the file, in frames.
    start: AtomicI64,
    /// Total frames handed to the output once the file is fully decoded.
    end: AtomicU64,
    paused: AtomicBool,
    /// Set by the decoder to have the output drop what it holds (after a seek).
    flush: AtomicBool,
    pending_commands: AtomicUsize,
    quit: AtomicBool,
}

impl Shared {
    fn position(&self) -> Duration {
        let frames = (self.played.load(Ordering::Acquire) as i64
            - self.start.load(Ordering::Acquire))
        .max(0);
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
    fn start(path: &Path, events: Events) -> Result<Self, String> {
        let file = OpenFile::open(path)?;
        let shared = Arc::new(Shared {
            rate: file.rate,
            played: AtomicU64::new(0),
            start: AtomicI64::new(0),
            end: AtomicU64::new(u64::MAX),
            paused: AtomicBool::new(false),
            flush: AtomicBool::new(false),
            pending_commands: AtomicUsize::new(0),
            quit: AtomicBool::new(false),
        });
        let (producer, consumer) = RingBuffer::<f32>::new(BUFFER_SAMPLES);
        let stream = open_output(
            file.rate,
            file.channels,
            consumer,
            shared.clone(),
            events.clone(),
        )?;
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
}

impl OpenFile {
    fn open(path: &Path) -> Result<Self, String> {
        let fail = |e: &dyn std::fmt::Display| format!("{}: {e}", path.display());
        let file = File::open(path).map_err(|e| fail(&e))?;
        let mss = MediaSourceStream::new(Box::new(file), Default::default());
        let mut hint = Hint::new();
        if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
            hint.with_extension(ext);
        }
        let format = symphonia::default::get_probe()
            .probe(
                &hint,
                mss,
                FormatOptions::default(),
                MetadataOptions::default(),
            )
            .map_err(|e| fail(&e))?;
        let track = format
            .default_track(TrackType::Audio)
            .ok_or_else(|| fail(&"no audio track"))?;
        let params = track
            .codec_params
            .as_ref()
            .and_then(|p| p.audio())
            .ok_or_else(|| fail(&"no audio codec parameters"))?;
        let rate = params
            .sample_rate
            .ok_or_else(|| fail(&"unknown sample rate"))?;
        let channels = params
            .channels
            .as_ref()
            .map(|c| c.count())
            .ok_or_else(|| fail(&"unknown channels"))?;
        let decoder = symphonia::default::get_codecs()
            .make_audio_decoder(params, &AudioDecoderOptions::default())
            .map_err(|e| fail(&e))?;
        let (track_id, time_base) = (track.id, track.time_base);
        Ok(Self {
            format,
            decoder,
            track_id,
            time_base,
            rate,
            channels,
        })
    }
}

fn open_output(
    rate: u32,
    channels: usize,
    mut consumer: Consumer<f32>,
    shared: Arc<Shared>,
    events: Events,
) -> Result<cpal::Stream, String> {
    let device = cpal::default_host()
        .default_output_device()
        .ok_or("no audio output device")?;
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
                data[available..].fill(0.0);
                shared
                    .played
                    .fetch_add((available / channels) as u64, Ordering::AcqRel);
            },
            move |err| {
                events(PlayerEvent::Error(format!("audio output: {err}")));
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
    let fail =
        |e: &dyn std::fmt::Display| events(PlayerEvent::Error(format!("{}: {e}", path.display())));
    let channels = file.channels;
    let mut pushed: u64 = 0;
    let mut samples: Vec<f32> = Vec::new();
    let mut skip_frames: u64 = 0;
    let mut finished_decoding = false;

    loop {
        match commands.try_recv() {
            Ok(Command::Seek(position)) => {
                shared.pending_commands.fetch_sub(1, Ordering::AcqRel);
                match seek(&mut file, position, &shared) {
                    Ok((played, skip)) => {
                        pushed = played;
                        skip_frames = skip;
                        finished_decoding = false;
                        shared.end.store(u64::MAX, Ordering::Release);
                    }
                    Err(e) => fail(&format!("seek: {e}")),
                }
                continue;
            }
            Err(TryRecvError::Disconnected) => return,
            Err(TryRecvError::Empty) => {}
        }
        if shared.quit.load(Ordering::Acquire) {
            return;
        }
        if finished_decoding {
            std::thread::sleep(Duration::from_millis(50));
            continue;
        }

        let packet = match file.format.next_packet() {
            Ok(Some(p)) => p,
            Ok(None) | Err(SymError::ResetRequired) => {
                shared.end.store(pushed, Ordering::Release);
                finished_decoding = true;
                continue;
            }
            Err(e) => return fail(&e),
        };
        if packet.track_id != file.track_id {
            continue;
        }
        let decoded = match file.decoder.decode(&packet) {
            Ok(d) => d,
            Err(SymError::DecodeError(_)) | Err(SymError::IoError(_)) => continue,
            Err(e) => return fail(&e),
        };
        samples.resize(decoded.samples_interleaved(), 0.0);
        decoded.copy_to_slice_interleaved::<f32, _>(&mut samples[..]);
        let frames = samples.len() / channels;
        let skip = (skip_frames as usize).min(frames);
        skip_frames -= skip as u64;
        let out = &samples[skip * channels..];
        match push(&mut producer, out, &shared) {
            Pushed::All => pushed += (out.len() / channels) as u64,
            // The rest of this packet is dropped; the command that interrupted is a seek.
            Pushed::Interrupted => {}
            Pushed::Quit => return,
        }
    }
}

/// Seeks and has the output drop the old sound. Returns the frames played so far and how many
/// decoded frames to skip so the sound starts exactly at `position`.
fn seek(file: &mut OpenFile, position: Duration, shared: &Shared) -> Result<(u64, u64), String> {
    let time = Time::try_from_secs_f64(position.as_secs_f64()).ok_or("position out of range")?;
    let seeked = file
        .format
        .seek(
            SeekMode::Accurate,
            SeekTo::Time {
                time,
                track_id: Some(file.track_id),
            },
        )
        .map_err(|e| e.to_string())?;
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
    let gap = (seeked.required_ts.get() - seeked.actual_ts.get()).max(0);
    let skip = match file.time_base {
        Some(tb) => (tb.calc_time_saturating(Timestamp::new(gap)).as_secs_f64()
            * f64::from(shared.rate))
        .round() as u64,
        None => gap as u64,
    };
    Ok((played, skip))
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
