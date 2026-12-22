use crate::engine::{Engine, Event, EventSender};
use gstreamer as gst;
use gstreamer::prelude::*;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

struct Queue {
    files: Vec<PathBuf>,
    /// Index of the file most recently handed to playbin.
    queued: usize,
    /// Index of the file whose audio is playing now.
    playing: Option<usize>,
}

pub struct GstEngine {
    playbin: gst::Element,
    queue: Arc<Mutex<Queue>>,
    events: EventSender,
    quit: Arc<AtomicBool>,
    bus_thread: Option<JoinHandle<()>>,
}

fn uri(path: &PathBuf) -> Result<String, String> {
    let absolute = std::fs::canonicalize(path).map_err(|e| format!("{}: {e}", path.display()))?;
    gst::glib::filename_to_uri(&absolute, None)
        .map(|u| u.to_string())
        .map_err(|e| e.to_string())
}

impl GstEngine {
    pub fn new(events: EventSender) -> Result<Self, String> {
        gst::init().map_err(|e| e.to_string())?;
        let playbin = gst::ElementFactory::make("playbin3")
            .build()
            .map_err(|e| format!("playbin3: {e}"))?;
        // pipewiresink scrambles planar audio (left and right in separate blocks),
        // which the ffmpeg-based AAC and ALAC decoders produce, so interleave first.
        // pulsesink (through PipeWire's PulseAudio layer) by default: pipewiresink
        // skipped about 1024 samples at stream starts and some track changes.
        // Spike only: SPIKE_GST_SINK=pipewiresink brings it back for comparison.
        let sink_name = std::env::var("SPIKE_GST_SINK").unwrap_or_else(|_| "pulsesink".into());
        let sink = gst::parse::bin_from_description(
            &format!("audioconvert ! audio/x-raw,layout=interleaved ! {sink_name} name=out"),
            true,
        )
        .map_err(|e| format!("audio sink: {e}"))?;
        let out = sink.by_name("out").ok_or("audio sink: missing")?;
        if sink_name == "pipewiresink" {
            out.set_property("client-name", "calando-spike");
            let stream_props = gst::Structure::builder("props")
                .field("node.name", "calando-spike-gst")
                .field("media.role", "Music")
                .build();
            out.set_property("stream-properties", stream_props);
        }
        playbin.set_property("audio-sink", &sink);
        // Audio only, and no software volume: samples must pass unchanged.
        playbin.set_property_from_str("flags", "audio");

        Ok(Self {
            playbin,
            queue: Arc::new(Mutex::new(Queue { files: Vec::new(), queued: 0, playing: None })),
            events,
            quit: Arc::new(AtomicBool::new(false)),
            bus_thread: None,
        })
    }

    fn wait_for_state(&self) {
        let _ = self.playbin.state(gst::ClockTime::from_seconds(5));
    }
}

impl Engine for GstEngine {
    fn play(&mut self, files: Vec<PathBuf>) -> Result<(), String> {
        let first = uri(&files[0])?;
        *self.queue.lock().unwrap() = Queue { files, queued: 0, playing: None };
        self.playbin.set_property("uri", first);

        // Called by playbin shortly before the current file runs out: handing
        // it the next URI here is what makes playback gapless.
        let queue = self.queue.clone();
        let events = self.events.clone();
        self.playbin.connect("about-to-finish", false, move |values| {
            let playbin = values[0].get::<gst::Element>().unwrap();
            let mut q = queue.lock().unwrap();
            let next = q.queued + 1;
            if next < q.files.len() {
                match uri(&q.files[next]) {
                    Ok(next_uri) => {
                        q.queued = next;
                        playbin.set_property("uri", next_uri);
                    }
                    Err(e) => {
                        let _ = events.send(Event::Error(e));
                    }
                }
            }
            None
        });

        let bus = self.playbin.bus().ok_or("playbin has no bus")?;
        let playbin = self.playbin.clone();
        let queue = self.queue.clone();
        let events = self.events.clone();
        let quit = self.quit.clone();
        self.bus_thread = Some(std::thread::spawn(move || {
            let mut last_position = Instant::now();
            while !quit.load(Ordering::Relaxed) {
                if let Some(msg) = bus.timed_pop(gst::ClockTime::from_mseconds(50)) {
                    use gst::MessageView;
                    match msg.view() {
                        MessageView::StreamStart(_) => {
                            let mut q = queue.lock().unwrap();
                            let index = q.playing.map_or(0, |i| i + 1);
                            q.playing = Some(index);
                            let path = q.files[index].clone();
                            let _ = events.send(Event::TrackStarted { index, path });
                        }
                        MessageView::Eos(_) => {
                            let _ = events.send(Event::Finished);
                            return;
                        }
                        MessageView::Error(err) => {
                            let _ = events.send(Event::Error(format!(
                                "{} ({:?})",
                                err.error(),
                                err.debug()
                            )));
                            return;
                        }
                        _ => {}
                    }
                }
                if last_position.elapsed() >= Duration::from_millis(500) {
                    last_position = Instant::now();
                    if let Some(pos) = playbin.query_position::<gst::ClockTime>() {
                        let _ = events.send(Event::Position(Duration::from_nanos(pos.nseconds())));
                    }
                }
            }
        }));

        self.playbin
            .set_state(gst::State::Playing)
            .map_err(|e| format!("could not start playing: {e}"))?;
        Ok(())
    }

    fn pause(&mut self) {
        let _ = self.playbin.set_state(gst::State::Paused);
    }

    fn resume(&mut self) {
        let _ = self.playbin.set_state(gst::State::Playing);
    }

    fn seek(&mut self, position: Duration) -> Result<(), String> {
        // A seek only works once the pipeline has finished starting up.
        self.wait_for_state();
        self.playbin
            .seek_simple(
                gst::SeekFlags::FLUSH | gst::SeekFlags::ACCURATE,
                gst::ClockTime::from_nseconds(position.as_nanos() as u64),
            )
            .map_err(|e| e.to_string())
    }

    fn stop(&mut self) {
        let _ = self.playbin.set_state(gst::State::Null);
    }
}

impl Drop for GstEngine {
    fn drop(&mut self) {
        self.quit.store(true, Ordering::Relaxed);
        let _ = self.playbin.set_state(gst::State::Null);
        if let Some(thread) = self.bus_thread.take() {
            let _ = thread.join();
        }
    }
}
