use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::control::{QueuePart, Repeat};

/// Before this much of a track has played, Previous goes back a track; after it, Previous
/// starts the track again.
pub const RESTART_AFTER: Duration = Duration::from_secs(3);

/// The queue as in `docs/design.md` section 6. "Next in queue" holds tracks added by hand:
/// they play first and leave the queue when they play. "Next from" is the whole list that was
/// started, kept whole so repeat All can start it again; `at` says where in it playback is.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Queue {
    pub added: Vec<PathBuf>,
    pub from_name: String,
    pub from: Vec<PathBuf>,
    /// The list track that plays now, or the last one that played while a hand-added track
    /// plays.
    pub at: Option<usize>,
    pub playing: Option<Playing>,
    pub repeat: Repeat,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Playing {
    /// The list track at `at`.
    FromList,
    /// A hand-added track, no longer in `added`.
    Added(PathBuf),
}

/// What Previous asks for.
#[derive(Debug, Clone, PartialEq)]
pub enum Previous {
    Restart,
    Play(PathBuf),
}

impl Queue {
    pub fn current(&self) -> Option<&Path> {
        match self.playing.as_ref()? {
            Playing::FromList => self
                .at
                .and_then(|at| self.from.get(at))
                .map(PathBuf::as_path),
            Playing::Added(path) => Some(path),
        }
    }

    /// The list tracks still to come.
    pub fn upcoming(&self) -> &[PathBuf] {
        let start = self.at.map_or(0, |at| at + 1).min(self.from.len());
        &self.from[start..]
    }

    /// Plays track `index` of a new list. Hand-added tracks stay.
    pub fn start(&mut self, name: String, list: Vec<PathBuf>, index: usize) -> Option<PathBuf> {
        if index >= list.len() {
            return None;
        }
        self.from_name = name;
        self.from = list;
        self.at = Some(index);
        self.playing = Some(Playing::FromList);
        self.current().map(Path::to_path_buf)
    }

    /// Added tracks play next, before the ones added earlier, in the order given.
    pub fn add(&mut self, paths: impl IntoIterator<Item = PathBuf>) {
        self.added.splice(0..0, paths);
    }

    /// The track after this one, or none at the end of the queue. `ended` is true when the
    /// track played to its end, where repeat One plays it again; Next always goes on.
    pub fn advance(&mut self, ended: bool) -> Option<PathBuf> {
        if ended && self.repeat == Repeat::One && self.playing.is_some() {
            return self.current().map(Path::to_path_buf);
        }
        if !self.added.is_empty() {
            self.playing = Some(Playing::Added(self.added.remove(0)));
        } else if !self.upcoming().is_empty() {
            self.at = Some(self.at.map_or(0, |at| at + 1));
            self.playing = Some(Playing::FromList);
        } else if self.repeat == Repeat::All && !self.from.is_empty() {
            self.at = Some(0);
            self.playing = Some(Playing::FromList);
        } else {
            if ended {
                self.playing = None;
            }
            return None;
        }
        self.current().map(Path::to_path_buf)
    }

    /// What `advance(true)` would play, without moving on: the file the player goes on with
    /// at the end of this one.
    pub fn peek(&self) -> Option<&Path> {
        if self.repeat == Repeat::One && self.playing.is_some() {
            return self.current();
        }
        self.next_up()
    }

    /// What `advance(false)` would play, without moving on: the track Next goes to.
    pub fn next_up(&self) -> Option<&Path> {
        fn first(paths: &[PathBuf]) -> Option<&Path> {
            paths.first().map(PathBuf::as_path)
        }
        first(&self.added)
            .or_else(|| first(self.upcoming()))
            .or_else(|| {
                (self.repeat == Repeat::All)
                    .then(|| first(&self.from))
                    .flatten()
            })
    }

    /// `played` is how far the current track has played.
    pub fn previous(&mut self, played: Duration) -> Option<Previous> {
        let Some(playing) = self.playing.clone() else {
            // After the end of the queue, Previous plays the last list track again.
            let at = self.at.filter(|&at| at < self.from.len())?;
            self.playing = Some(Playing::FromList);
            return Some(Previous::Play(self.from[at].clone()));
        };
        if played >= RESTART_AFTER {
            return Some(Previous::Restart);
        }
        match (playing, self.at) {
            // The hand-added track goes back to the front, so Next undoes Previous.
            (Playing::Added(path), Some(_)) => {
                self.added.insert(0, path);
                self.playing = Some(Playing::FromList);
            }
            (Playing::FromList, Some(at)) if at > 0 => self.at = Some(at - 1),
            (Playing::FromList, Some(_)) if self.repeat == Repeat::All => {
                self.at = Some(self.from.len() - 1)
            }
            _ => return Some(Previous::Restart),
        }
        self.current().map(|p| Previous::Play(p.to_path_buf()))
    }

    /// Removes track `index` (from 0) of a part. False if there is no such track.
    pub fn remove(&mut self, part: QueuePart, index: usize) -> bool {
        match part {
            QueuePart::NextInQueue if index < self.added.len() => {
                self.added.remove(index);
                true
            }
            QueuePart::NextFrom if index < self.upcoming().len() => {
                let start = self.from.len() - self.upcoming().len();
                self.from.remove(start + index);
                true
            }
            _ => false,
        }
    }

    /// Moves track `from` of a part to place `to` (both from 0). False if either is past the
    /// end.
    pub fn move_track(&mut self, part: QueuePart, from: usize, to: usize) -> bool {
        let start = self.from.len() - self.upcoming().len();
        let tracks = match part {
            QueuePart::NextInQueue => &mut self.added[..],
            QueuePart::NextFrom => &mut self.from[start..],
        };
        if from >= tracks.len() || to >= tracks.len() {
            return false;
        }
        if from < to {
            tracks[from..=to].rotate_left(1);
        } else {
            tracks[to..=from].rotate_right(1);
        }
        true
    }

    /// Takes track `from` of "Next from" out of this play-through and puts it at place `to` of
    /// "Next in queue", where `to` may be its length (the end). False if either is past that.
    pub fn move_to_queue(&mut self, from: usize, to: usize) -> bool {
        let start = self.from.len() - self.upcoming().len();
        if from >= self.upcoming().len() || to > self.added.len() {
            return false;
        }
        let path = self.from.remove(start + from);
        self.added.insert(to, path);
        true
    }

    /// Empties "Next in queue" only.
    pub fn clear(&mut self) {
        self.added.clear();
    }

    /// Plays track `index` of a part, skipping the ones before it in that part.
    pub fn jump(&mut self, part: QueuePart, index: usize) -> Option<PathBuf> {
        match part {
            QueuePart::NextInQueue if index < self.added.len() => {
                let path = self.added.drain(..=index).next_back()?;
                self.playing = Some(Playing::Added(path));
            }
            QueuePart::NextFrom if index < self.upcoming().len() => {
                let start = self.from.len() - self.upcoming().len();
                self.at = Some(start + index);
                self.playing = Some(Playing::FromList);
            }
            _ => return None,
        }
        self.current().map(Path::to_path_buf)
    }

    /// Drops the tracks the library no longer holds. The playing track stays where it is, so
    /// a file deleted while it plays is the player's problem (step 3.5), not the queue's.
    pub fn keep_only(&mut self, library: &HashSet<&Path>) {
        self.added.retain(|p| library.contains(p.as_path()));
        let mut kept = Vec::with_capacity(self.from.len());
        let mut at = None;
        for (i, path) in self.from.drain(..).enumerate() {
            let is_at = Some(i) == self.at;
            if is_at || library.contains(path.as_path()) {
                if is_at {
                    at = Some(kept.len());
                }
                kept.push(path);
            }
        }
        self.from = kept;
        self.at = at;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn paths(names: &str) -> Vec<PathBuf> {
        names.split(", ").map(PathBuf::from).collect()
    }

    #[test]
    fn peek_names_what_the_end_of_the_track_plays() {
        for repeat in [Repeat::Off, Repeat::All, Repeat::One] {
            for added in ["", "X, Y"] {
                for start in 0..3 {
                    let mut q = Queue {
                        repeat,
                        ..Queue::default()
                    };
                    q.start("L".into(), paths("A, B, C"), start);
                    if !added.is_empty() {
                        q.add(paths(added));
                    }
                    for _ in 0..6 {
                        let peeked = q.peek().map(Path::to_path_buf);
                        assert_eq!(q.advance(true), peeked, "{repeat:?} {added:?} {start}");
                    }
                }
            }
        }
    }

    #[test]
    fn moving_a_track_down_shifts_the_ones_between_up() {
        let mut q = Queue::default();
        q.add(paths("X, Y, Z"));
        assert!(q.move_track(QueuePart::NextInQueue, 0, 2));
        assert_eq!(q.added, paths("Y, Z, X"));
    }

    #[test]
    fn the_list_track_that_played_last_stays_when_it_leaves_the_library() {
        let mut q = Queue::default();
        q.start("L".into(), paths("A, B, C"), 1);
        q.add(paths("X"));
        q.advance(false);
        q.keep_only(&[Path::new("A"), Path::new("C"), Path::new("X")].into());
        assert_eq!(q.from, paths("A, B, C"));
        assert_eq!(q.upcoming(), &paths("C")[..]);
    }

    #[test]
    fn next_at_the_end_keeps_the_track_playing() {
        let mut q = Queue::default();
        q.start("L".into(), paths("A"), 0);
        assert_eq!(q.advance(false), None);
        assert_eq!(q.current(), Some(Path::new("A")));
    }

    #[test]
    fn previous_with_repeat_all_on_the_first_track_goes_to_the_last() {
        let mut q = Queue {
            repeat: Repeat::All,
            ..Queue::default()
        };
        q.start("L".into(), paths("A, B, C"), 0);
        assert_eq!(q.previous(Duration::ZERO), Some(Previous::Play("C".into())));
    }
}
