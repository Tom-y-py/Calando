use crate::engine::{Engine, Event, EventSender};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use rtrb::{Consumer, Producer, RingBuffer};
use std::collections::VecDeque;
use std::fs::File;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;
use symphonia::core::codecs::audio::{AudioDecoder, AudioDecoderOptions};
use symphonia::core::codecs::registry::CodecRegistry;
use symphonia::core::errors::Error as SymError;
use symphonia::core::formats::probe::Hint;
use symphonia::core::formats::{FormatOptions, FormatReader, SeekMode, SeekTo, TrackType};
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;
use symphonia::core::units::{Time, TimeBase};

/// Room for about 1.4 s of 96 kHz stereo.
const BUFFER_SAMPLES: usize = 1 << 18;

enum Command {
    Seek(Duration),
    Stop,
}

/// Where each track starts, counted in frames actually played.
struct Timeline {
    pending: VecDeque<(i64, usize)>,
    current: Option<(i64, usize)>,
    /// Total frames handed to the output once the last file is decoded.
    end: Option<u64>,
}

struct Shared {
    played: AtomicU64,
    flush: AtomicBool,
    quit: AtomicBool,
    timeline: Mutex<Timeline>,
}

pub struct SymEngine {
    events: EventSender,
    shared: Arc<Shared>,
    stream: Option<cpal::Stream>,
    commands: Option<Sender<Command>>,
    threads: Vec<JoinHandle<()>>,
}

struct OpenFile {
    format: Box<dyn FormatReader>,
    decoder: Box<dyn AudioDecoder>,
    track_id: u32,
    time_base: Option<TimeBase>,
    rate: u32,
    channels: usize,
}

fn codecs() -> CodecRegistry {
    let mut registry = CodecRegistry::new();
    symphonia::default::register_enabled_codecs(&mut registry);
    registry.register_audio_decoder::<symphonia_adapter_libopus::OpusDecoder>();
    registry
}

fn open(path: &PathBuf, registry: &CodecRegistry) -> Result<OpenFile, String> {
    let fail = |e: &dyn std::fmt::Display| format!("{}: {e}", path.display());
    let file = File::open(path).map_err(|e| fail(&e))?;
    let mss = MediaSourceStream::new(Box::new(file), Default::default());
    let mut hint = Hint::new();
    if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
        hint.with_extension(ext);
    }
    let format = symphonia::default::get_probe()
        .probe(&hint, mss, FormatOptions::default(), MetadataOptions::default())
        .map_err(|e| fail(&e))?;
    let track = format.default_track(TrackType::Audio).ok_or_else(|| fail(&"no audio track"))?;
    let params = track
        .codec_params
        .as_ref()
        .and_then(|p| p.audio())
        .ok_or_else(|| fail(&"no audio codec parameters"))?;
    let rate = params.sample_rate.ok_or_else(|| fail(&"unknown sample rate"))?;
    let channels = params.channels.as_ref().map(|c| c.count()).ok_or_else(|| fail(&"unknown channels"))?;
    let decoder = registry
        .make_audio_decoder(params, &AudioDecoderOptions::default())
        .map_err(|e| fail(&e))?;
    let track_id = track.id;
    let time_base = track.time_base;
    Ok(OpenFile { format, decoder, track_id, time_base, rate, channels })
}

impl SymEngine {
    pub fn new(events: EventSender) -> Result<Self, String> {
        Ok(Self {
            events,
            shared: Arc::new(Shared {
                played: AtomicU64::new(0),
                flush: AtomicBool::new(false),
                quit: AtomicBool::new(false),
                timeline: Mutex::new(Timeline { pending: VecDeque::new(), current: None, end: None }),
            }),
            stream: None,
            commands: None,
            threads: Vec::new(),
        })
    }
}

fn build_stream(rate: u32, channels: usize, mut consumer: Consumer<f32>, shared: Arc<Shared>, events: EventSender)
    -> Result<cpal::Stream, String> {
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
                let available = consumer.slots().min(data.len());
                // Only whole frames, so the channels never get swapped.
                let available = available - available % channels;
                if let Ok(chunk) = consumer.read_chunk(available) {
                    let (a, b) = chunk.as_slices();
                    data[..a.len()].copy_from_slice(a);
                    data[a.len()..a.len() + b.len()].copy_from_slice(b);
                    chunk.commit_all();
                }
                data[available..].fill(0.0);
                shared.played.fetch_add((available / channels) as u64, Ordering::AcqRel);
            },
            move |err| {
                let _ = events.send(Event::Error(format!("output: {err}")));
            },
            None,
        )
        .map_err(|e| format!("could not open audio output: {e}"))?;
    stream.play().map_err(|e| e.to_string())?;
    Ok(stream)
}

fn push(producer: &mut Producer<f32>, mut samples: &[f32], shared: &Shared) -> bool {
    while !samples.is_empty() {
        if shared.quit.load(Ordering::Relaxed) {
            return false;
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
    true
}

fn decode_all(
    files: Vec<PathBuf>,
    first: OpenFile,
    registry: CodecRegistry,
    mut producer: Producer<f32>,
    commands: Receiver<Command>,
    shared: Arc<Shared>,
    events: EventSender,
) {
    let (rate, channels) = (first.rate, first.channels);
    let mut file = Some(first);
    let mut pushed: u64 = 0;
    let mut samples: Vec<f32> = Vec::new();
    let mut skip_frames: u64 = 0;

    for (index, path) in files.iter().enumerate() {
        let mut current = match file.take() {
            Some(f) => f,
            None => match open(path, &registry) {
                Ok(f) => f,
                Err(e) => {
                    let _ = events.send(Event::Error(e));
                    return;
                }
            },
        };
        if current.rate != rate || current.channels != channels {
            let _ = events.send(Event::Error(format!(
                "{}: different sample rate or channels; not handled in this spike",
                path.display()
            )));
            return;
        }
        shared.timeline.lock().unwrap().pending.push_back((pushed as i64, index));

        loop {
            match commands.try_recv() {
                Ok(Command::Seek(position)) => {
                    let Some(time) = Time::try_from_secs_f64(position.as_secs_f64()) else { continue };
                    match current.format.seek(
                        SeekMode::Accurate,
                        SeekTo::Time { time, track_id: Some(current.track_id) },
                    ) {
                        Ok(seeked) => {
                            current.decoder.reset();
                            shared.flush.store(true, Ordering::Release);
                            while shared.flush.load(Ordering::Acquire) && !shared.quit.load(Ordering::Relaxed) {
                                std::thread::sleep(Duration::from_millis(1));
                            }
                            let played = shared.played.load(Ordering::Acquire);
                            let seek_frames = (position.as_secs_f64() * rate as f64).round() as u64;
                            let mut timeline = shared.timeline.lock().unwrap();
                            if timeline.pending.iter().any(|&(_, i)| i == index) {
                                let _ = events.send(Event::TrackStarted { index, path: path.clone() });
                            }
                            timeline.pending.clear();
                            // Negative when seeking forward: the track "started" before
                            // the frames that have actually been played.
                            timeline.current = Some((played as i64 - seek_frames as i64, index));
                            pushed = played;
                            let gap = seeked.required_ts.get() - seeked.actual_ts.get();
                            skip_frames = match current.time_base {
                                Some(tb) => {
                                    let t = tb.calc_time_saturating(symphonia::core::units::Timestamp::new(gap.max(0)));
                                    (t.as_secs_f64() * rate as f64).round() as u64
                                }
                                None => gap.max(0) as u64,
                            };
                        }
                        Err(e) => {
                            let _ = events.send(Event::Error(format!("seek: {e}")));
                        }
                    }
                }
                Ok(Command::Stop) | Err(TryRecvError::Disconnected) => return,
                Err(TryRecvError::Empty) => {}
            }

            let packet = match current.format.next_packet() {
                Ok(Some(p)) => p,
                Ok(None) | Err(SymError::ResetRequired) => break,
                Err(e) => {
                    let _ = events.send(Event::Error(format!("{}: {e}", path.display())));
                    return;
                }
            };
            if packet.track_id != current.track_id {
                continue;
            }
            let decoded = match current.decoder.decode(&packet) {
                Ok(d) => d,
                Err(SymError::DecodeError(_)) | Err(SymError::IoError(_)) => continue,
                Err(e) => {
                    let _ = events.send(Event::Error(format!("{}: {e}", path.display())));
                    return;
                }
            };
            samples.resize(decoded.samples_interleaved(), 0.0);
            decoded.copy_to_slice_interleaved::<f32, _>(&mut samples[..]);
            let frames = samples.len() / channels;
            let skip = (skip_frames as usize).min(frames);
            skip_frames -= skip as u64;
            let out = &samples[skip * channels..];
            if !push(&mut producer, out, &shared) {
                return;
            }
            pushed += (out.len() / channels) as u64;
        }
    }
    shared.timeline.lock().unwrap().end = Some(pushed);
}

fn watch(shared: Arc<Shared>, files: Vec<PathBuf>, rate: u32, events: EventSender) {
    let mut ticks = 0u32;
    while !shared.quit.load(Ordering::Relaxed) {
        std::thread::sleep(Duration::from_millis(20));
        let played = shared.played.load(Ordering::Acquire);
        let mut timeline = shared.timeline.lock().unwrap();
        while let Some(&(start, index)) = timeline.pending.front() {
            if (played as i64) < start {
                break;
            }
            timeline.pending.pop_front();
            timeline.current = Some((start, index));
            let _ = events.send(Event::TrackStarted { index, path: files[index].clone() });
        }
        if let Some(end) = timeline.end {
            if played >= end {
                let _ = events.send(Event::Finished);
                return;
            }
        }
        ticks += 1;
        if ticks % 25 == 0 {
            if let Some((start, _)) = timeline.current {
                let frames = (played as i64 - start).max(0);
                let _ = events.send(Event::Position(Duration::from_secs_f64(frames as f64 / rate as f64)));
            }
        }
    }
}

impl Engine for SymEngine {
    fn play(&mut self, files: Vec<PathBuf>) -> Result<(), String> {
        let registry = codecs();
        let first = open(&files[0], &registry)?;
        let (rate, channels) = (first.rate, first.channels);
        let (producer, consumer) = RingBuffer::<f32>::new(BUFFER_SAMPLES);
        self.stream = Some(build_stream(rate, channels, consumer, self.shared.clone(), self.events.clone())?);

        let (tx, rx) = mpsc::channel();
        self.commands = Some(tx);
        let (shared, events, list) = (self.shared.clone(), self.events.clone(), files.clone());
        self.threads.push(std::thread::spawn(move || {
            decode_all(list, first, registry, producer, rx, shared, events)
        }));
        let (shared, events) = (self.shared.clone(), self.events.clone());
        self.threads.push(std::thread::spawn(move || watch(shared, files, rate, events)));
        Ok(())
    }

    fn pause(&mut self) {
        if let Some(stream) = &self.stream {
            let _ = stream.pause();
        }
    }

    fn resume(&mut self) {
        if let Some(stream) = &self.stream {
            let _ = stream.play();
        }
    }

    fn seek(&mut self, position: Duration) -> Result<(), String> {
        self.commands
            .as_ref()
            .ok_or("not playing")?
            .send(Command::Seek(position))
            .map_err(|_| "decoder has stopped".to_string())
    }

    fn stop(&mut self) {
        if let Some(commands) = &self.commands {
            let _ = commands.send(Command::Stop);
        }
        self.stream = None;
    }
}

impl Drop for SymEngine {
    fn drop(&mut self) {
        self.shared.quit.store(true, Ordering::Relaxed);
        self.stop();
        for thread in self.threads.drain(..) {
            let _ = thread.join();
        }
    }
}
