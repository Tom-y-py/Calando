use std::path::PathBuf;
use std::sync::mpsc::Sender;
use std::time::Duration;

#[derive(Debug)]
pub enum Event {
    TrackStarted { index: usize, path: PathBuf },
    Position(Duration),
    Finished,
    Error(String),
}

/// What every audio engine must offer. Front-ends only use these commands
/// and the events sent on the channel given at creation.
pub trait Engine {
    /// Plays the files in order, without gaps between them.
    fn play(&mut self, files: Vec<PathBuf>) -> Result<(), String>;
    fn pause(&mut self);
    fn resume(&mut self);
    /// Seeks within the current track.
    fn seek(&mut self, position: Duration) -> Result<(), String>;
    fn stop(&mut self);
}

pub type EventSender = Sender<Event>;
