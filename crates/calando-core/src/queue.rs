use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::control::{ALBUM_END, QueuePart, Repeat, Start};
use crate::history::Origin;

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
    /// The name is an artist's, not that of an album or playlist.
    pub from_artist: bool,
    /// What a play of a list track comes from.
    pub from_origin: Origin,
    /// The list track playing was picked by hand; the ones its list goes on to were not.
    pub picked: bool,
    pub from: Vec<PathBuf>,
    /// The list track that plays now, or the last one that played while a hand-added track
    /// plays.
    pub at: Option<usize>,
    pub playing: Option<Playing>,
    pub repeat: Repeat,
    pub shuffle: bool,
    /// With shuffle on, where each track of `from` stands in the list's own order; else empty.
    pub places: Vec<usize>,
    /// The random seed of repeat All's next shuffled round. Fixed ahead, so the track named
    /// as next, and made ready by the player, is the one that plays.
    pub next_round: u64,
    /// An album or playlist was started: after it the whole library plays, shuffled.
    pub goes_on: bool,
    /// The library track that starts it. Chosen ahead, for the reason `next_round` is.
    pub after: Option<PathBuf>,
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

    /// Plays track `index` of a new list, or with none the whole list: from its first track,
    /// or from any with shuffle on. Hand-added tracks stay.
    pub fn start(
        &mut self,
        name: String,
        list: Vec<PathBuf>,
        index: impl Into<Option<usize>>,
    ) -> Option<PathBuf> {
        let index = index.into();
        if index.unwrap_or(0) >= list.len() {
            return None;
        }
        self.from_name = name;
        self.from_artist = false;
        // A picked track starts the list it is in, which nobody picked.
        self.picked = index.is_some();
        self.from_origin = match self.picked {
            true => Origin::Automatic,
            false => Origin::Chosen,
        };
        self.from = list;
        self.goes_on = false;
        self.after = None;
        self.places.clear();
        self.at = Some(index.unwrap_or(0));
        self.playing = Some(Playing::FromList);
        if self.shuffle {
            let mut order: Vec<usize> = (0..self.from.len()).collect();
            fastrand::shuffle(&mut order);
            if let Some(first) = order.iter().position(|&i| Some(i) == index) {
                order.swap(0, first);
            }
            self.places = (0..self.from.len()).collect();
            self.arrange(&order);
            self.at = Some(0);
            self.next_round = fastrand::u64(..);
        }
        self.current().map(Path::to_path_buf)
    }

    /// Plays the library that follows an album, from track `index`.
    pub fn start_after(
        &mut self,
        library: Vec<PathBuf>,
        index: impl Into<Option<usize>>,
    ) -> Option<PathBuf> {
        let first = self.start(ALBUM_END.to_string(), library, index);
        self.from_origin = Origin::Automatic;
        self.picked = false;
        first
    }

    /// What a play of the playing track comes from.
    pub fn origin(&self) -> Origin {
        match self.playing {
            Some(Playing::FromList) if self.from_origin != Origin::Automatic || !self.picked => {
                self.from_origin
            }
            _ => Origin::Chosen,
        }
    }

    /// Plays an album or playlist, with the library to follow it.
    pub fn start_album(
        &mut self,
        name: String,
        list: Vec<PathBuf>,
        start: Start,
    ) -> Option<PathBuf> {
        let index = match start {
            Start::At(index) => Some(index),
            Start::Whole | Start::Shuffled => None,
        };
        if index.unwrap_or(0) >= list.len() {
            return None;
        }
        self.shuffle = start == Start::Shuffled;
        if start == Start::Whole {
            self.added.clear();
        }
        let first = self.start(name, list, index);
        self.goes_on = true;
        first
    }

    /// Chooses the library track that plays after the album, unless one is chosen that is still
    /// there. Not one of the album's own: with no other the album is the end.
    pub fn choose_after<'a>(&mut self, library: impl Iterator<Item = &'a Path> + Clone) {
        if !self.goes_on {
            return;
        }
        if let Some(after) = &self.after
            && library.clone().any(|p| p == after)
        {
            return;
        }
        let album: HashSet<&Path> = self.from.iter().map(PathBuf::as_path).collect();
        let others: Vec<&Path> = library.filter(|p| !album.contains(p)).collect();
        self.after = fastrand::choice(others).map(Path::to_path_buf);
    }

    /// On shuffles the list tracks still to come; off goes on after the last list track in the
    /// list's own order. False if it was so already.
    pub fn set_shuffle(&mut self, on: bool) -> bool {
        if on == self.shuffle {
            return false;
        }
        self.shuffle = on;
        let mut order: Vec<usize> = (0..self.from.len()).collect();
        if on {
            self.places = order.clone();
            let start = self.from.len() - self.upcoming().len();
            fastrand::shuffle(&mut order[start..]);
            self.next_round = fastrand::u64(..);
            self.arrange(&order);
        } else {
            order.sort_by_key(|&i| self.places[i]);
            self.at = (self.at).and_then(|at| order.iter().position(|&i| i == at));
            self.arrange(&order);
            self.places.clear();
        }
        true
    }

    /// Puts the list in the order of these indexes into it.
    fn arrange(&mut self, order: &[usize]) {
        self.from = order.iter().map(|&i| self.from[i].clone()).collect();
        self.places = order.iter().map(|&i| self.places[i]).collect();
    }

    /// The order of repeat All's next shuffled round, as indexes into `from`. It never starts
    /// with the track that played last, unless the list holds no other.
    fn round(&self) -> Vec<usize> {
        let mut order: Vec<usize> = (0..self.from.len()).collect();
        fastrand::Rng::with_seed(self.next_round).shuffle(&mut order);
        let last = self.at.and_then(|at| self.from.get(at));
        if let Some(first) = order.iter().position(|&i| Some(&self.from[i]) != last) {
            order.swap(0, first);
        }
        order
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
        self.picked = false;
        if !self.added.is_empty() {
            self.playing = Some(Playing::Added(self.added.remove(0)));
        } else if !self.upcoming().is_empty() {
            self.at = Some(self.at.map_or(0, |at| at + 1));
            self.playing = Some(Playing::FromList);
        } else if self.repeat == Repeat::All && !self.from.is_empty() {
            if self.shuffle {
                self.arrange(&self.round());
                self.next_round = fastrand::u64(..);
            }
            self.at = Some(0);
            self.playing = Some(Playing::FromList);
        } else if self.repeat == Repeat::Off
            && let Some(after) = self.after.take()
        {
            // The core puts the rest of the library behind it.
            self.shuffle = true;
            return self.start_after(vec![after], 0);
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
            .or_else(|| match self.shuffle {
                _ if self.repeat != Repeat::All => None,
                true => self.round().first().map(|&i| self.from[i].as_path()),
                false => first(&self.from),
            })
            .or(self.after.as_deref().filter(|_| self.repeat == Repeat::Off))
    }

    /// Whether playing on by itself reaches a track not in `skipped`. Meeting a skipped track
    /// again does not say so: a new shuffled round can start with one.
    pub fn goes_on_past(&self, skipped: &HashSet<PathBuf>) -> bool {
        let list = match self.repeat {
            Repeat::One => return false,
            Repeat::All => &self.from[..],
            Repeat::Off if self.after.is_some() => return true,
            Repeat::Off => self.upcoming(),
        };
        (self.added.iter().chain(list)).any(|p| !skipped.contains(p))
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
        let picked = std::mem::take(&mut self.picked);
        match (playing, self.at) {
            // The hand-added track goes back to the front, so Next undoes Previous.
            (Playing::Added(path), Some(_)) => {
                self.added.insert(0, path);
                self.playing = Some(Playing::FromList);
            }
            (Playing::FromList, Some(at)) if at > 0 => self.at = Some(at - 1),
            // The round before a shuffled one is not kept, so there is no track to go back to.
            (Playing::FromList, Some(_)) if self.repeat == Repeat::All && !self.shuffle => {
                self.at = Some(self.from.len() - 1)
            }
            _ => {
                self.picked = picked;
                return Some(Previous::Restart);
            }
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
                self.take(index);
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
        shift(tracks, from, to);
        if part == QueuePart::NextFrom && self.shuffle {
            shift(&mut self.places[start..], from, to);
        }
        true
    }

    /// Takes track `index` of "Next from" out of the list.
    fn take(&mut self, index: usize) -> PathBuf {
        let i = self.from.len() - self.upcoming().len() + index;
        if self.shuffle {
            self.places.remove(i);
        }
        self.from.remove(i)
    }

    /// Takes track `from` of "Next from" out of this play-through and puts it at place `to` of
    /// "Next in queue", where `to` may be its length (the end). False if either is past that.
    pub fn move_to_queue(&mut self, from: usize, to: usize) -> bool {
        if from >= self.upcoming().len() || to > self.added.len() {
            return false;
        }
        let path = self.take(from);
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
                self.picked = true;
            }
            _ => return None,
        }
        self.current().map(Path::to_path_buf)
    }

    /// Plays a track that is not taken from the queue, which then goes on where it was.
    pub fn play_now(&mut self, path: PathBuf) {
        self.playing = Some(Playing::Added(path));
    }

    /// Drops the tracks the library no longer holds. The playing track stays where it is, so
    /// a file deleted while it plays is the player's problem (step 3.5), not the queue's.
    pub fn keep_only(&mut self, library: &HashSet<&Path>) {
        self.added.retain(|p| library.contains(p.as_path()));
        let mut kept = Vec::with_capacity(self.from.len());
        let mut kept_places = Vec::with_capacity(self.places.len());
        let mut at = None;
        for (i, path) in self.from.drain(..).enumerate() {
            let is_at = Some(i) == self.at;
            if is_at || library.contains(path.as_path()) {
                if is_at {
                    at = Some(kept.len());
                }
                kept.push(path);
                kept_places.extend(self.places.get(i));
            }
        }
        self.from = kept;
        self.places = kept_places;
        self.at = at;
    }
}

fn shift<T>(tracks: &mut [T], from: usize, to: usize) {
    if from < to {
        tracks[from..=to].rotate_left(1);
    } else {
        tracks[to..=from].rotate_right(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn paths(names: &str) -> Vec<PathBuf> {
        names.split(", ").map(PathBuf::from).collect()
    }

    #[test]
    fn peek_names_the_library_track_after_an_album() {
        let library = paths("A, B, C, D, E");
        let mut q = Queue::default();
        q.start_album("L".into(), paths("A, B"), Start::Whole);
        q.choose_after(library.iter().map(PathBuf::as_path));
        q.advance(true);
        let peeked = q
            .peek()
            .map(Path::to_path_buf)
            .expect("the library follows");
        assert!(library[2..].contains(&peeked));
        assert_eq!(q.advance(true), Some(peeked));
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
