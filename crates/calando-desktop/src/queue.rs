//! The queue panel (docs/design.md sections 6 and 14): one scrolling column of "Next in queue"
//! and "Next from", each under its heading, made from the core's queue; the commands its
//! tracks send; and where focus goes when the queue changes under it.

use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

use calando_core::Track;
use calando_core::control::{self, Command, QueuePart, QueueView};
use slint::{Image, Model, ModelRc, VecModel};

use crate::grid::Grid;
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
    now: Option<usize>,
    now_art: Option<String>,
    added: Vec<usize>,
    from: Vec<usize>,
    /// The queue's place of each track of `added` and `from`, which the commands name.
    added_places: Vec<usize>,
    from_places: Vec<usize>,
    model: Rc<VecModel<QueueRow>>,
    /// The art hash of each line; none for the headings.
    art: Vec<Option<String>>,
    /// Lines on screen, first and last, if any.
    shown: Option<(usize, usize)>,
    expect: Option<Expect>,
}

impl QueuePanel {
    pub fn new(app: &AppWindow) -> Self {
        let model = Rc::new(VecModel::default());
        app.set_queue_rows(ModelRc::from(model.clone()));
        QueuePanel {
            view: None,
            tracks: Arc::new(Vec::new()),
            now: None,
            now_art: None,
            added: Vec::new(),
            from: Vec::new(),
            added_places: Vec::new(),
            from_places: Vec::new(),
            model,
            art: Vec::new(),
            shown: None,
            expect: None,
        }
    }

    /// A new queue from the core, or the same one after playback stopped. Gives where the
    /// panel's focus goes, for `queue-changed`, which the caller invokes once no Rust state is
    /// borrowed (its focus moves may call back).
    pub fn set_queue(
        &mut self,
        app: &AppWindow,
        grid: &mut Grid,
        view: Option<Arc<QueueView>>,
        stopped: bool,
    ) -> Option<(i32, i32)> {
        if let Some(view) = view {
            self.view = Some(view);
        }
        let view = self.view.clone()?;
        let item = app.get_queue_focus();
        let (item, old) = match item {
            LINE => self.part_of(app.get_queue_selected().max(0) as usize),
            other => (other, 0),
        };
        let focused = self.path_of(item, old);

        let tracks = grid.tracks().clone();
        self.tracks = tracks.clone();
        self.now = if stopped { None } else { view.playing };
        let known = |numbers: &[usize], places: &[usize]| -> (Vec<usize>, Vec<usize>) {
            (numbers.iter().zip(places))
                .filter(|&(&n, _)| n < tracks.len())
                .unzip()
        };
        (self.added, self.added_places) = known(&view.next_in_queue, &view.next_in_queue_places);
        (self.from, self.from_places) = known(&view.next_from, &view.next_from_places);
        let new = Shape {
            now: self.now,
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
        app.set_queue_added_count(self.added.len() as i32);
        app.set_queue_from_count(self.from.len() as i32);
        self.show_now(app, grid);
        self.want(grid);
        let item = if item == ADDED || item == FROM {
            LINE
        } else {
            item
        };
        Some((item, line as i32))
    }

    /// The part and place of a line of the column.
    fn part_of(&self, line: usize) -> (i32, usize) {
        let heading = usize::from(!self.added.is_empty());
        if line < heading + self.added.len() {
            (ADDED, line.saturating_sub(heading))
        } else {
            let first_from = heading + self.added.len() + 1;
            (FROM, line.saturating_sub(first_from))
        }
    }

    /// The line of a track of a part; 0 for the other items.
    fn line_of(&self, part: i32, place: usize) -> usize {
        let heading = usize::from(!self.added.is_empty());
        match part {
            ADDED => heading + place,
            FROM => heading + self.added.len() + 1 + place,
            _ => 0,
        }
    }

    fn path_of(&self, part: i32, place: usize) -> Option<PathBuf> {
        let numbers = match part {
            ADDED => &self.added,
            FROM => &self.from,
            _ => return None,
        };
        Some(self.tracks.get(*numbers.get(place)?)?.path.clone())
    }

    /// The column: "Next in queue" under its heading (with Clear), then "Next from: name"
    /// under its heading with the count.
    fn fill(&mut self, grid: &Grid, from_name: &str) {
        let mut lines = Vec::with_capacity(self.added.len() + self.from.len() + 2);
        self.art.clear();
        let heading = |kind: i32, title: String, artist: String| QueueRow {
            kind,
            position: 0,
            title: title.into(),
            artist: artist.into(),
            art: Image::default(),
            art_state: 0,
        };
        for (kind, numbers) in [(ADDED, &self.added), (FROM, &self.from)] {
            if numbers.is_empty() {
                continue;
            }
            if kind == ADDED {
                lines.push(heading(-ADDED, "Next in queue".into(), String::new()));
            } else {
                let count = match numbers.len() {
                    1 => "1 track".to_string(),
                    n => format!("{} tracks", crate::thousands(n)),
                };
                lines.push(heading(-FROM, format!("Next from: {from_name}"), count));
            }
            self.art.push(None);
            for (place, &number) in numbers.iter().enumerate() {
                let art = art_hash(grid, number);
                let mut line = row(&self.tracks[number], grid, art.as_deref());
                line.kind = kind;
                line.position = place as i32;
                lines.push(line);
                self.art.push(art);
            }
        }
        self.model.set_vec(lines);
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

    /// The track Next goes to, for the Now playing tab's Next up; none once stopped, when Next
    /// is disabled.
    pub fn next_up(&self) -> Option<usize> {
        let next = self.view.as_ref()?.next_up?;
        (self.now.is_some() && next < self.tracks.len()).then_some(next)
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
            let end = (last + 2).min(self.art.len());
            for art in self.art[first.saturating_sub(1).min(end)..end]
                .iter()
                .flatten()
            {
                hashes.push(art.clone());
            }
        }
        hashes.sort();
        hashes.dedup();
        grid.set_queue_art(hashes);
    }

    /// This art was loaded or dropped from memory.
    pub fn art_changed(&self, app: &AppWindow, grid: &Grid, hash: &str) {
        for (i, art) in self.art.iter().enumerate() {
            if art.as_deref() != Some(hash) {
                continue;
            }
            if let Some(mut data) = self.model.row_data(i) {
                (data.art, data.art_state) = grid.art_for(Some(hash));
                self.model.set_row_data(i, data);
            }
        }
        if self.now_art.as_deref() == Some(hash) {
            let mut now = app.get_queue_now();
            (now.art, now.art_state) = grid.art_for(Some(hash));
            app.set_queue_now(now);
        }
    }

    fn numbers(&self, part: i32) -> &[usize] {
        match part {
            ADDED => &self.added,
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
        let place = self.place(part, row)?;
        self.expect = Some(Expect::Jumped(number));
        Some(Command::JumpTo(queue_part(part), place))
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
    QueueRow {
        kind: 0,
        position: 0,
        title: track.title.as_str().into(),
        artist: control::artist_text(track).into(),
        art,
        art_state,
    }
}

/// The new queue, as far as focus cares.
struct Shape<'a> {
    now: Option<usize>,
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
        Shape { now, added, from }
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
