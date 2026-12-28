//! The queue panel (docs/design.md sections 6 and 14): one scrolling column of "Next in queue"
//! and "Next from", each under its heading, made from the core's queue; the commands its
//! tracks send; and where focus goes when the queue changes under it.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

use calando_core::Track;
use calando_core::control::{self, Command, QueuePart, QueueView};
use slint::{Image, ModelRc};

use crate::grid::Grid;
use crate::rows::{AlbumLookup, ArtImages, OnDemand, Rows};
use crate::{AppWindow, QueueRow};

/// The panel's items, as `queue.slint` numbers them. A track of the column is `ADDED` or
/// `FROM` here, by its part; the panel itself only knows "a track", its selected line.
const TABS: i32 = -1;
const NOW: i32 = 0;
const ADDED: i32 = 1;
const CLEAR: i32 = 2;
const FROM: i32 = 3;
/// The panel's number for "a track of the column".
const LINE: i32 = 1;
const HISTORY_BUTTON: i32 = 4;
/// A played track: a part of the column, as `ADDED` and `FROM` are.
const PLAYED: i32 = 5;
/// Lines left free for the Now playing row, between the played tracks and the queue.
const NOW_LINES: usize = 2;

/// Where an edit sent from the panel puts focus once the core answers. The track numbers say
/// which answer it is: an edit the core did not make leaves no answer, and the next change is
/// followed as any other.
#[derive(Debug, Clone, Copy)]
enum Expect {
    Removed(i32, usize),
    /// Part, place, and the track moved there.
    Moved(i32, usize, usize),
    /// The track jumped to.
    Jumped(usize),
    Cleared,
}

pub struct QueuePanel {
    view: Option<Arc<QueueView>>,
    /// The track list the lines were made from, to know a focused track by its file when the
    /// numbers change.
    tracks: Arc<Vec<Track>>,
    stopped: bool,
    now: Option<usize>,
    now_art: Option<String>,
    /// The played tracks, newest first, and whether the column shows them.
    history: Arc<Vec<usize>>,
    history_on: bool,
    /// The ones in the column, oldest first.
    played: Vec<usize>,
    added: Vec<usize>,
    from: Vec<usize>,
    /// The queue's place of each track of `added` and `from`, which the commands name.
    added_places: Vec<usize>,
    from_places: Vec<usize>,
    model: Rc<OnDemand<QueueLines>>,
    /// Lines on screen, first and last, if any.
    shown: Option<(usize, usize)>,
    expect: Option<Expect>,
}

impl QueuePanel {
    pub fn new(app: &AppWindow) -> Self {
        let model = OnDemand::new(QueueLines::default());
        app.set_queue_rows(ModelRc::from(model.clone()));
        QueuePanel {
            view: None,
            tracks: Arc::new(Vec::new()),
            stopped: false,
            now: None,
            now_art: None,
            history: Arc::default(),
            history_on: false,
            played: Vec::new(),
            added: Vec::new(),
            from: Vec::new(),
            added_places: Vec::new(),
            from_places: Vec::new(),
            model,
            shown: None,
            expect: None,
        }
    }

    /// The history under the numbers of a new track list, until the core sends its own: the
    /// queue comes before it.
    pub fn renumber_history(&mut self, tracks: &[Track]) {
        let path = |&n: &usize| self.tracks.get(n).map(|t| t.path.as_path());
        let paths: Vec<&Path> = self.history.iter().filter_map(path).collect();
        let wanted: HashSet<&Path> = paths.iter().copied().collect();
        let numbers: HashMap<&Path, usize> = (tracks.iter().enumerate())
            .filter(|(_, t)| wanted.contains(t.path.as_path()))
            .map(|(n, t)| (t.path.as_path(), n))
            .collect();
        self.history = Arc::new(
            paths
                .iter()
                .filter_map(|p| numbers.get(p).copied())
                .collect(),
        );
    }

    /// Shown with the next `set_queue`, as is `show_history`.
    pub fn set_history(&mut self, played: Arc<Vec<usize>>) {
        self.history = played;
    }

    pub fn show_history(&mut self, on: bool) {
        self.history_on = on;
    }

    /// A new queue from the core, or the same one after playback stopped. Gives where the
    /// panel's focus goes, for `queue-changed`, which the caller invokes once no Rust state is
    /// borrowed (its focus moves may call back).
    pub fn set_queue(
        &mut self,
        app: &AppWindow,
        grid: &mut Grid,
        view: Option<Arc<QueueView>>,
        stopped: Option<bool>,
    ) -> Option<(i32, i32)> {
        if let Some(view) = view {
            self.view = Some(view);
        }
        self.stopped = stopped.unwrap_or(self.stopped);
        // The history comes alone when nothing was in the queue at the start.
        let view = self.view.clone().unwrap_or_default();
        let item = app.get_queue_focus();
        let (item, old) = match item {
            LINE => self.part_of(app.get_queue_selected().max(0) as usize),
            other => (other, 0),
        };
        let focused = self.path_of(item, old);

        let tracks = grid.tracks().clone();
        self.tracks = tracks.clone();
        self.now = if self.stopped { None } else { view.playing };
        let known = |numbers: &[usize], places: &[usize]| -> (Vec<usize>, Vec<usize>) {
            (numbers.iter().zip(places))
                .filter(|&(&n, _)| n < tracks.len())
                .unzip()
        };
        (self.added, self.added_places) = known(&view.next_in_queue, &view.next_in_queue_places);
        (self.from, self.from_places) = known(&view.next_from, &view.next_from_places);
        let shown = self.history.iter().rev().filter(|&&n| n < tracks.len());
        let played: Vec<usize> = shown.copied().collect();
        let has_history = !played.is_empty();
        self.played = if self.history_on { played } else { Vec::new() };
        let new = Shape {
            now: self.now,
            played: &self.played,
            has_history,
            added: &self.added,
            from: &self.from,
        };
        // A track removed by its [x] while focus is on another follows that one.
        let expect = self.expect.take().filter(|e| match *e {
            Expect::Removed(part, place) => (item, old) == (part, place),
            Expect::Moved(part, place, number) => new.part(part).get(place) == Some(&number),
            Expect::Jumped(number) => new.now == Some(number),
            Expect::Cleared => new.added.is_empty(),
        });
        let (item, place) = match expect {
            Some(expect) => new.after(expect),
            None => new.follow(item, old, focused.as_deref(), &tracks),
        };
        let line = self.line_of(item, place);

        self.fill(grid, &view.next_from_name);
        app.set_queue_has_history(has_history);
        app.set_queue_history_count(self.played.len() as i32);
        app.set_queue_added_count(self.added.len() as i32);
        app.set_queue_from_count(self.from.len() as i32);
        self.show_now(app, grid);
        self.want(grid);
        let item = if [ADDED, FROM, PLAYED].contains(&item) {
            LINE
        } else {
            item
        };
        Some((item, line as i32))
    }

    /// The part and place of a line of the column.
    fn part_of(&self, line: usize) -> (i32, usize) {
        if line < self.played.len() {
            return (PLAYED, line);
        }
        let line = line.saturating_sub(self.queue_line());
        let heading = usize::from(!self.added.is_empty());
        if line < heading + self.added.len() {
            (ADDED, line.saturating_sub(heading))
        } else {
            let first_from = heading + self.added.len() + 1;
            (FROM, line.saturating_sub(first_from))
        }
    }

    /// The queue's first line, after the played tracks and the lines left free.
    fn queue_line(&self) -> usize {
        self.played.len() + free_lines(&self.played, self.now)
    }

    /// The line of a track of a part; the queue's first line for the other items.
    fn line_of(&self, part: i32, place: usize) -> usize {
        let heading = self.queue_line() + usize::from(!self.added.is_empty());
        match part {
            PLAYED => place,
            ADDED => heading + place,
            FROM => heading + self.added.len() + 1 + place,
            _ => self.queue_line(),
        }
    }

    fn path_of(&self, part: i32, place: usize) -> Option<PathBuf> {
        let numbers = match part {
            ADDED => &self.added,
            FROM => &self.from,
            PLAYED => &self.played,
            _ => return None,
        };
        Some(self.tracks.get(*numbers.get(place)?)?.path.clone())
    }

    /// The column: "Next in queue" under its heading (with Clear), then "Next from: name"
    /// under its heading with the count.
    fn fill(&mut self, grid: &Grid, from_name: &str) {
        let lookup = grid.lookup();
        let shown = self.played.iter().chain(&self.added).chain(&self.from);
        let art = ArtImages::of(grid, &lookup, shown.copied());
        let lines = QueueLines {
            tracks: self.tracks.clone(),
            lookup,
            played: self.played.clone(),
            free: free_lines(&self.played, self.now),
            added: self.added.clone(),
            from: self.from.clone(),
            from_name: from_name.to_string(),
            art,
        };
        self.model.reset(|old| *old = lines);
    }

    fn show_now(&mut self, app: &AppWindow, grid: &Grid) {
        let track = self.now.and_then(|n| self.tracks.get(n).map(|t| (n, t)));
        app.set_queue_has_now(track.is_some());
        self.now_art = None;
        if let Some((number, track)) = track {
            self.now_art = art_hash(grid, number);
            app.set_queue_now(row(track, grid, self.now_art.as_deref()));
        }
    }

    /// The track playing, for the Now playing row, which opens its album.
    pub fn now_playing(&self) -> Option<usize> {
        self.now
    }

    /// The track Next goes to, for the Now playing tab's Next up; with nothing playing only
    /// a track that waits in the queue, as Next does not wrap round then.
    pub fn next_up(&self) -> Option<usize> {
        let next = self.view.as_ref()?.next_up?;
        let waits = !self.added.is_empty() || !self.from.is_empty();
        ((self.now.is_some() || waits) && next < self.tracks.len()).then_some(next)
    }

    /// Enter on Next up plays it: Next goes to exactly that track.
    pub fn jump_next(&mut self) -> Option<Command> {
        let number = self.next_up()?;
        self.expect = Some(Expect::Jumped(number));
        Some(Command::Next)
    }

    /// Lines `first` to `last` are on screen, perhaps none of them (the column is empty and
    /// only the Now playing row shows); `None` while the Queue tab is not shown.
    pub fn rows_shown(&mut self, grid: &mut Grid, shown: Option<(usize, usize)>) {
        self.shown = shown;
        self.want(grid);
    }

    /// The art of the lines on screen and a line either side, and of the Now playing row.
    fn want(&self, grid: &mut Grid) {
        let mut hashes: Vec<String> = Vec::new();
        if let Some((first, last)) = self.shown {
            hashes.extend(self.now_art.iter().cloned());
            let lines = self.model.state();
            let end = (last + 2).min(lines.count());
            for line in first.saturating_sub(1).min(end)..end {
                hashes.extend(lines.art_of(line).map(str::to_string));
            }
        }
        hashes.sort();
        hashes.dedup();
        grid.set_queue_art(hashes);
    }

    /// This art was loaded or dropped from memory.
    pub fn art_changed(&self, app: &AppWindow, grid: &Grid, hash: &str) {
        self.model.change(|lines| {
            if !lines.art.update(grid, hash) {
                return Vec::new();
            }
            (0..lines.count())
                .filter(|&line| lines.art_of(line) == Some(hash))
                .collect()
        });
        if self.now_art.as_deref() == Some(hash) {
            let mut now = app.get_queue_now();
            (now.art, now.art_state) = grid.art_for(Some(hash));
            app.set_queue_now(now);
        }
    }

    fn numbers(&self, part: i32) -> &[usize] {
        match part {
            ADDED => &self.added,
            PLAYED => &self.played,
            _ => &self.from,
        }
    }

    /// The queue's place of a row: the same as the row's own place unless some queued tracks
    /// are not shown.
    fn place(&self, part: i32, row: usize) -> Option<usize> {
        match part {
            ADDED => self.added_places.get(row).copied(),
            _ => self.from_places.get(row).copied(),
        }
    }

    pub fn jump(&mut self, part: i32, row: usize) -> Option<Command> {
        let number = *self.numbers(part).get(row)?;
        let command = match part {
            PLAYED => Command::PlayNow(number),
            _ => Command::JumpTo(queue_part(part), self.place(part, row)?),
        };
        self.expect = Some(Expect::Jumped(number));
        Some(command)
    }

    pub fn remove(&mut self, part: i32, row: usize) -> Option<Command> {
        let place = self.place(part, row)?;
        self.expect = Some(Expect::Removed(part, row));
        Some(Command::RemoveFromQueue(queue_part(part), place))
    }

    pub fn move_track(&mut self, part: i32, from: usize, to: usize) -> Option<Command> {
        if from == to {
            return None;
        }
        let number = *self.numbers(part).get(from)?;
        let (from_place, to_place) = (self.place(part, from)?, self.place(part, to)?);
        self.expect = Some(Expect::Moved(part, to, number));
        Some(Command::MoveInQueue {
            part: queue_part(part),
            from: from_place,
            to: to_place,
        })
    }

    pub fn move_to_queue(&mut self, from: usize, to: usize) -> Option<Command> {
        let number = *self.from.get(from)?;
        let from_place = self.place(FROM, from)?;
        let to_place = match self.place(ADDED, to) {
            Some(place) => place,
            None if to == self.added.len() => self.added_places.last().map_or(0, |p| p + 1),
            None => return None,
        };
        self.expect = Some(Expect::Moved(ADDED, to, number));
        Some(Command::MoveToQueue {
            from: from_place,
            to: to_place,
        })
    }

    pub fn clear(&mut self) -> Option<Command> {
        (!self.added.is_empty()).then(|| {
            self.expect = Some(Expect::Cleared);
            Command::ClearQueue
        })
    }
}

fn free_lines(played: &[usize], now: Option<usize>) -> usize {
    match now {
        Some(_) if !played.is_empty() => NOW_LINES,
        _ => 0,
    }
}

fn queue_part(part: i32) -> QueuePart {
    match part {
        ADDED => QueuePart::NextInQueue,
        _ => QueuePart::NextFrom,
    }
}

fn art_hash(grid: &Grid, number: usize) -> Option<String> {
    grid.album_of(number)?.art.as_ref().map(|a| a.hash.clone())
}

fn row(track: &Track, grid: &Grid, art: Option<&str>) -> QueueRow {
    let (art, art_state) = grid.art_for(art);
    track_row(track, art, art_state)
}

fn track_row(track: &Track, art: Image, art_state: i32) -> QueueRow {
    QueueRow {
        kind: 0,
        position: 0,
        title: track.title.as_str().into(),
        artist: control::artist_text(track).into(),
        art,
        art_state,
    }
}

/// The column's lines, made when Slint asks for them.
#[derive(Default)]
struct QueueLines {
    tracks: Arc<Vec<Track>>,
    lookup: Rc<AlbumLookup>,
    played: Vec<usize>,
    free: usize,
    added: Vec<usize>,
    from: Vec<usize>,
    from_name: String,
    art: ArtImages,
}

/// A line of the column.
enum Line {
    Free,
    Heading(i32),
    Track(i32, usize),
}

impl QueueLines {
    fn line(&self, line: usize) -> Option<Line> {
        if line < self.played.len() {
            return Some(Line::Track(PLAYED, line));
        }
        let mut at = line - self.played.len();
        if at < self.free {
            return Some(Line::Free);
        }
        at -= self.free;
        for (kind, numbers) in [(ADDED, &self.added), (FROM, &self.from)] {
            if numbers.is_empty() {
                continue;
            }
            if at == 0 {
                return Some(Line::Heading(kind));
            }
            if at <= numbers.len() {
                return Some(Line::Track(kind, at - 1));
            }
            at -= numbers.len() + 1;
        }
        None
    }

    fn number(&self, kind: i32, place: usize) -> usize {
        match kind {
            ADDED => self.added[place],
            PLAYED => self.played[place],
            _ => self.from[place],
        }
    }

    fn art_of(&self, line: usize) -> Option<&str> {
        match self.line(line)? {
            Line::Heading(_) | Line::Free => None,
            Line::Track(kind, place) => self.lookup.art(self.number(kind, place)),
        }
    }
}

impl Rows for QueueLines {
    type Row = QueueRow;

    fn count(&self) -> usize {
        let part = |n: &Vec<usize>| if n.is_empty() { 0 } else { n.len() + 1 };
        self.played.len() + self.free + part(&self.added) + part(&self.from)
    }

    fn row(&self, line: usize) -> Option<QueueRow> {
        let heading = |kind: i32, title: String, artist: String| QueueRow {
            kind,
            position: 0,
            title: title.into(),
            artist: artist.into(),
            art: Image::default(),
            art_state: 0,
        };
        Some(match self.line(line)? {
            Line::Free => heading(-PLAYED, String::new(), String::new()),
            Line::Heading(ADDED) => heading(-ADDED, "Next in queue".into(), String::new()),
            Line::Heading(_) => {
                let count = match self.from.len() {
                    1 => "1 track".to_string(),
                    n => format!("{} tracks", crate::thousands(n)),
                };
                heading(-FROM, format!("Next from: {}", self.from_name), count)
            }
            Line::Track(kind, place) => {
                let number = self.number(kind, place);
                let (art, art_state) = self.art.get(self.lookup.art(number));
                let mut row = track_row(&self.tracks[number], art, art_state);
                row.kind = kind;
                row.position = place as i32;
                row
            }
        })
    }
}

/// The new queue, as far as focus cares.
struct Shape<'a> {
    now: Option<usize>,
    /// The played tracks in the column, and whether there are any to show.
    played: &'a [usize],
    has_history: bool,
    added: &'a [usize],
    from: &'a [usize],
}

impl Shape<'_> {
    fn part(&self, part: i32) -> &[usize] {
        match part {
            ADDED => self.added,
            _ => self.from,
        }
    }

    /// Where focus goes after an edit the panel sent: (item, row).
    fn after(&self, expect: Expect) -> (i32, usize) {
        match expect {
            Expect::Removed(part, row) => self.after_removal(part, row),
            Expect::Moved(part, row, _) => (part, row),
            Expect::Jumped(_) => self.start(),
            Expect::Cleared if !self.from.is_empty() => (FROM, 0),
            Expect::Cleared => self.start(),
        }
    }

    /// Focus follows the track it was on: the copy nearest its old place in the same part,
    /// else in the other part; on the Now playing row once it plays; if it is gone, as after
    /// a removal. The other items keep focus while they are there.
    fn follow(
        &self,
        item: i32,
        row: usize,
        focused: Option<&std::path::Path>,
        tracks: &[Track],
    ) -> (i32, usize) {
        let is = |n: &usize| tracks.get(*n).map(|t| t.path.as_path()) == focused;
        match item {
            ADDED | FROM => {
                if focused.is_none() {
                    return self.after_removal(item, row);
                }
                let other = if item == ADDED { FROM } else { ADDED };
                for part in [item, other] {
                    let nearest = (self.part(part).iter().enumerate())
                        .filter(|(_, n)| is(n))
                        .min_by_key(|(i, _)| i.abs_diff(row));
                    if let Some((i, _)) = nearest {
                        return (part, i);
                    }
                }
                if self.now.as_ref().is_some_and(is) {
                    return (NOW, 0);
                }
                self.after_removal(item, row)
            }
            // Tracks that join come below it; past 50 the oldest goes.
            PLAYED => (self.played.iter().enumerate())
                .filter(|(_, n)| is(n))
                .min_by_key(|(i, _)| i.abs_diff(row))
                .map_or_else(|| self.start(), |(i, _)| (PLAYED, i)),
            HISTORY_BUTTON if !self.has_history => self.start(),
            NOW if self.now.is_none() => self.start(),
            CLEAR if self.added.is_empty() => {
                if self.from.is_empty() {
                    self.start()
                } else {
                    (FROM, 0)
                }
            }
            _ => (item, 0),
        }
    }

    /// The next row, across into "Next from" at the end of "Next in queue"; else the one
    /// before; else the Now playing row; else the tab bar.
    fn after_removal(&self, part: i32, row: usize) -> (i32, usize) {
        let len = self.part(part).len();
        if row < len {
            (part, row)
        } else if part == ADDED && !self.from.is_empty() {
            (FROM, 0)
        } else if len > 0 {
            (part, len - 1)
        } else if part == FROM && !self.added.is_empty() {
            (ADDED, self.added.len() - 1)
        } else {
            self.start()
        }
    }

    fn start(&self) -> (i32, usize) {
        if self.now.is_some() {
            (NOW, 0)
        } else if !self.added.is_empty() {
            (ADDED, 0)
        } else if !self.from.is_empty() {
            (FROM, 0)
        } else {
            (TABS, 0)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shape<'a>(now: Option<usize>, added: &'a [usize], from: &'a [usize]) -> Shape<'a> {
        Shape {
            now,
            played: &[],
            has_history: false,
            added,
            from,
        }
    }

    fn lines_of(added: &[usize], from: &[usize]) -> Vec<String> {
        let lines = QueueLines {
            added: added.to_vec(),
            from: from.to_vec(),
            ..QueueLines::default()
        };
        (0..lines.count() + 1)
            .map(|i| match lines.line(i) {
                Some(Line::Free) => "free".to_string(),
                Some(Line::Heading(kind)) => format!("heading {kind}"),
                Some(Line::Track(kind, place)) => format!("{kind}:{place}"),
                None => "none".to_string(),
            })
            .collect()
    }

    #[test]
    fn lines_are_each_part_under_its_heading() {
        assert_eq!(
            lines_of(&[7, 8], &[5]),
            ["heading 1", "1:0", "1:1", "heading 3", "3:0", "none"]
        );
        assert_eq!(lines_of(&[], &[5, 6]), ["heading 3", "3:0", "3:1", "none"]);
        assert_eq!(lines_of(&[7], &[]), ["heading 1", "1:0", "none"]);
        assert_eq!(lines_of(&[], &[]), ["none"]);
    }

    #[test]
    fn played_tracks_come_first_then_the_lines_for_now_playing() {
        let lines = QueueLines {
            played: vec![1, 2],
            free: NOW_LINES,
            from: vec![5],
            ..QueueLines::default()
        };
        assert_eq!(lines.count(), 6);
        assert!(matches!(lines.line(1), Some(Line::Track(PLAYED, 1))));
        assert!(matches!(lines.line(3), Some(Line::Free)));
        assert!(matches!(lines.line(4), Some(Line::Heading(FROM))));
        assert!(matches!(lines.line(5), Some(Line::Track(FROM, 0))));
        assert!(lines.line(6).is_none());
    }

    #[test]
    fn removal_moves_to_the_next_row_across_the_parts() {
        let s = shape(Some(9), &[1, 2], &[3, 4]);
        assert_eq!(s.after(Expect::Removed(ADDED, 1)), (ADDED, 1));
        assert_eq!(s.after(Expect::Removed(ADDED, 2)), (FROM, 0));
        assert_eq!(s.after(Expect::Removed(FROM, 2)), (FROM, 1));
        let s = shape(Some(9), &[1], &[]);
        assert_eq!(s.after(Expect::Removed(FROM, 0)), (ADDED, 0));
        let s = shape(Some(9), &[], &[]);
        assert_eq!(s.after(Expect::Removed(FROM, 0)), (NOW, 0));
        let s = shape(None, &[], &[]);
        assert_eq!(s.after(Expect::Removed(FROM, 0)), (TABS, 0));
    }

    #[test]
    fn clear_moves_to_next_from_or_the_start() {
        assert_eq!(shape(Some(9), &[], &[3]).after(Expect::Cleared), (FROM, 0));
        assert_eq!(shape(Some(9), &[], &[]).after(Expect::Cleared), (NOW, 0));
    }
}
