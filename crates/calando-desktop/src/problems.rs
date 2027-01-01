//! The library problems page (docs/design.md sections 9 and 14).

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::{Command as Program, Stdio};
use std::rc::Rc;
use std::sync::Arc;

use calando_core::control::{Command, CoreHandle};
use calando_core::problems::{Group, Problem, Subject};
use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel};

use crate::history::Visit;
use crate::rows::{OnDemand, Rows};
use crate::{
    AppWindow, NAV, Page, ProblemGroup, ProblemRow, adding, arrive, failed_text, leaving, open,
    playlist, say, say_undo, thousands, with_playlists, with_problems,
};

/// The groups in the order of the page, with their headings; tab 0 is All, the others follow.
const GROUPS: [(Group, &str); 5] = [
    (Group::Failed, "Failed to read"),
    (Group::Tags, "Tag problems"),
    (Group::Art, "Missing art"),
    (Group::Duplicates, "Duplicates"),
    (Group::Missing, "Missing files"),
];
const FAILED: usize = 1;
pub const MISSING: usize = 5;

/// Heights in problems.slint: a group's heading, and a row without its paths, which take a line
/// each.
const HEADING: f32 = 44.0;
const ROW: f32 = 32.0;
const PATH_LINE: f32 = 18.0;

#[derive(Default)]
struct GroupRows {
    home: PathBuf,
    problems: Vec<Problem>,
    /// Each row's place in the group's list.
    tops: Vec<f32>,
}

impl Rows for GroupRows {
    type Row = ProblemRow;

    fn count(&self) -> usize {
        self.problems.len()
    }

    fn row(&self, row: usize) -> Option<ProblemRow> {
        let problem = self.problems.get(row)?;
        Some(problem_row(problem, *self.tops.get(row)?, &self.home))
    }
}

/// Where the rows are, for the page to ask while it is laid out: apart from `Problems`, which
/// is borrowed while it changes the page.
#[derive(Default)]
struct Places {
    /// Each row's place on the page and its height.
    rows: Vec<(f32, f32)>,
    /// Each group's first row, and the place of its rows on the page.
    groups: [(usize, f32); GROUPS.len()],
}

impl Places {
    /// The first row that ends below `y`.
    fn row_at(&self, y: f32) -> usize {
        self.rows.partition_point(|(top, height)| top + height <= y)
    }

    /// The first row of a group that ends below `y` of the group's list, counted in the group.
    fn row_in(&self, group: usize, y: f32) -> usize {
        let Some(&(start, top)) = self.groups.get(group) else {
            return 0;
        };
        self.row_at(y + top).saturating_sub(start)
    }

    /// The row itself while part of it is between `y` and `y + height`, else the nearest one
    /// that is; -1 stands for the row at `y`.
    fn on_screen(&self, row: i32, y: f32, height: f32) -> usize {
        let last = self.rows.len().saturating_sub(1);
        let first = self.row_at(y).min(last);
        let end = self.rows.partition_point(|(top, _)| *top < y + height);
        let end = end.saturating_sub(1).max(first);
        match usize::try_from(row) {
            Ok(row) => row.clamp(first, end),
            Err(_) => first,
        }
    }
}

thread_local! {
    static PLACES: RefCell<Places> = RefCell::default();
}

pub struct Problems {
    home: PathBuf,
    /// As the core sent them, sorted by group and path.
    all: Arc<Vec<Problem>>,
    /// In the order of the page: while it is shown, new ones go to the end of their group.
    ordered: Vec<Problem>,
    /// Those the tab and "Show ignored" let through.
    shown: Vec<Problem>,
    tab: usize,
    show_ignored: bool,
    /// Whether a scan runs, and when the last one ended.
    scanning: bool,
    scanned_ms: Option<i64>,
    rows: [Rc<OnDemand<GroupRows>>; GROUPS.len()],
    groups: Rc<VecModel<ProblemGroup>>,
}

/// What a problem is about, to find it again in a new list also when its reason or its
/// playlist's name changed.
type Identity<'a> = (Group, &'a Path, &'a str, &'a str, i64);

fn identity(problem: &Problem) -> Identity<'_> {
    let (title, artist, playlist) = match &problem.subject {
        Subject::Album { title, artist, .. } => (title.as_str(), artist.as_str(), 0),
        Subject::Missing { playlist, .. } => ("", "", *playlist),
        _ => ("", "", 0),
    };
    (problem.group, problem.path(), title, artist, playlist)
}

/// Who the new problems are in the old list. A duplicate is the one it shares a copy with: its
/// first copy, which stands for it, can go or change.
fn identities<'a>(old: &'a [Problem], new: &'a [Problem]) -> Vec<Identity<'a>> {
    let copies = |p: &Problem| matches!(p.subject, Subject::Copies { .. });
    let known: HashMap<&Path, &Path> = (old.iter().filter(|p| copies(p)))
        .flat_map(|p| files(p).iter().map(|f| (f.as_path(), p.path())))
        .collect();
    let same = |p: &'a Problem| {
        let mut id = identity(p);
        if copies(p)
            && let Some(first) = files(p).iter().find_map(|f| known.get(f.as_path()))
        {
            id.1 = first;
        }
        id
    };
    new.iter().map(same).collect()
}

/// The new list in the order of the old one; problems that were not in it go to the end of
/// their group, so the rows on screen stay where they are.
fn in_old_order(old: &[Problem], new: &[Problem]) -> Vec<Problem> {
    let places: HashMap<_, usize> = old.iter().zip(0..).map(|(p, n)| (identity(p), n)).collect();
    let place = |id: &Identity| places.get(id).copied().unwrap_or(usize::MAX);
    let mut ordered: Vec<_> = new.iter().zip(identities(old, new)).collect();
    ordered.sort_by_key(|(p, id)| (p.group, place(id)));
    ordered.into_iter().map(|(p, _)| p.clone()).collect()
}

/// Where a row went: its own place, or that of the next one that is left, in the order of
/// `old`, which also has the problems that were not shown.
fn follow(old: &[Problem], row: Option<&Problem>, new: &[Problem]) -> usize {
    // Nothing was shown before.
    let Some(row) = row.map(identity) else {
        return 0;
    };
    let from = old.iter().position(|p| identity(p) == row);
    let places: HashMap<_, usize> = identities(old, new).into_iter().zip(0..).collect();
    let left = old.iter().skip(from.unwrap_or(old.len()));
    left.filter_map(|p| places.get(&identity(p)).copied())
        .next()
        .unwrap_or(new.len().saturating_sub(1))
}

impl Problems {
    pub fn new(app: &AppWindow, home: PathBuf) -> Self {
        let rows: [_; GROUPS.len()] = std::array::from_fn(|_| {
            OnDemand::new(GroupRows {
                home: home.clone(),
                ..GroupRows::default()
            })
        });
        let groups = Rc::new(VecModel::from_iter(rows.iter().map(|rows| ProblemGroup {
            rows: ModelRc::from(rows.clone()),
            ..ProblemGroup::default()
        })));
        app.set_problems_groups(ModelRc::from(groups.clone()));
        Problems {
            home,
            all: Arc::default(),
            ordered: Vec::new(),
            shown: Vec::new(),
            tab: 0,
            show_ignored: false,
            scanning: false,
            scanned_ms: None,
            rows,
            groups,
        }
    }

    /// The page opens: sorted anew, on this tab, or on All when it has no problems. Gives the
    /// tab.
    pub fn open(&mut self, app: &AppWindow, tab: usize) -> usize {
        self.ordered = self.all.to_vec();
        self.tab = tab;
        self.fill(app);
        self.tab
    }

    /// The page was left: its lists go, as opening it makes them again (3 MB for 1,900 problems,
    /// step 5.11).
    pub fn close(&mut self) {
        self.ordered = Vec::new();
        self.shown = Vec::new();
        for rows in &self.rows {
            rows.reset(|rows| (rows.problems, rows.tops) = (Vec::new(), Vec::new()));
        }
    }

    /// The row of a problem that was shown before.
    pub fn row_of(&self, problem: &Problem) -> Option<usize> {
        let ids = identities(std::slice::from_ref(problem), &self.shown);
        ids.iter().position(|id| *id == identity(problem))
    }

    fn fill(&mut self, app: &AppWindow) {
        let show_ignored = self.show_ignored;
        let listed = |p: &&Problem| show_ignored || !p.ignored;
        let mut counts = [0; GROUPS.len() + 1];
        for problem in self.ordered.iter().filter(listed) {
            counts[0] += 1;
            counts[1 + group_number(problem)] += 1;
        }
        if counts[self.tab] == 0 {
            self.tab = 0;
        }
        let in_tab = |p: &&Problem| self.tab == 0 || self.tab == 1 + group_number(p);
        self.shown = (self.ordered.iter())
            .filter(listed)
            .filter(in_tab)
            .cloned()
            .collect();

        let mut places = Places::default();
        let mut groups = Vec::new();
        let mut y = 0.0;
        for (n, (group, heading)) in GROUPS.iter().enumerate() {
            let start = places.rows.len();
            let problems: Vec<Problem> = (self.shown.iter())
                .filter(|p| p.group == *group)
                .cloned()
                .collect();
            let count = problems.len();
            let list = if count == 0 { y } else { y + HEADING };
            let mut tops = Vec::with_capacity(count);
            let mut top = 0.0;
            for problem in &problems {
                let height = ROW + PATH_LINE * files(problem).len() as f32;
                tops.push(top);
                places.rows.push((list + top, height));
                top += height;
            }
            places.groups[n] = (start, list);
            groups.push(ProblemGroup {
                heading: format!("{heading} ({})", thousands(count)).into(),
                spoken: format!("{heading}, {}", thousands(count)).into(),
                y,
                height: top,
                start: start as i32,
                rows: ModelRc::from(self.rows[n].clone()),
            });
            y = list + top;
            self.rows[n].reset(|rows| (rows.problems, rows.tops) = (problems, tops));
        }
        PLACES.set(places);
        for (n, group) in groups.into_iter().enumerate() {
            self.groups.set_row_data(n, group);
        }
        app.set_problems_tab(self.tab as i32);
        let counts = counts.to_vec();
        app.set_problems_counts(ModelRc::from(Rc::new(VecModel::from(counts))));
        app.set_problems_count(self.shown.len() as i32);
        app.set_problems_height(y);
        app.set_problems_revision(app.get_problems_revision().wrapping_add(1));
        self.show_empty_text(app);
    }

    fn show_empty_text(&self, app: &AppWindow) {
        let ignored = self.all.iter().filter(|p| p.ignored).count();
        let mut text = match self.scanned_ms {
            _ if self.scanning => "A scan is running.".to_string(),
            Some(ms) => format!("Last scan: {}", playlist::date_time(ms)),
            None => "The library has not been scanned yet.".to_string(),
        };
        if ignored > 0 {
            text += &format!("\n{} ignored", thousands(ignored));
        }
        app.set_problems_empty(text.into());
    }

    /// The page again after a change, with the problems in this order: gives where the selected
    /// row went, and how far the rows on screen moved.
    fn refill(&mut self, app: &AppWindow, ordered: Vec<Problem>) -> (usize, f32) {
        let old = std::mem::replace(&mut self.ordered, ordered);
        let (shown, scroll) = (self.shown.clone(), app.get_problems_scroll());
        let selected = app.get_problems_selected().max(0) as usize;
        let place = |row: usize| PLACES.with_borrow(|p| p.rows.get(row).map(|r| r.0));
        let top = PLACES.with_borrow(|p| p.row_at(scroll));
        let before = place(top);
        self.fill(app);
        let after = place(follow(&old, shown.get(top), &self.shown));
        let shift = match (before, after) {
            (Some(before), Some(after)) if scroll > 0.0 => after - before,
            _ => 0.0,
        };
        (follow(&old, shown.get(selected), &self.shown), shift)
    }

    pub fn problem(&self, row: i32) -> Option<Problem> {
        self.shown.get(usize::try_from(row).ok()?).cloned()
    }

    pub fn scanning(&mut self, app: &AppWindow) {
        self.scanning = true;
        app.set_can_show_failed(false);
        self.show_empty_text(app);
    }

    pub fn scanned(&mut self, app: &AppWindow) {
        self.scanning = false;
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
        self.scanned_ms = now.ok().map(|t| t.as_millis() as i64);
        self.show_empty_text(app);
        self.show_failed(app);
    }

    /// The failed-file count in the status strip: once a scan has ended, without ignored files,
    /// or the strip would never go away.
    fn show_failed(&self, app: &AppWindow) {
        if self.scanning || self.scanned_ms.is_none() {
            return;
        }
        let files = (self.all.iter())
            .filter(|p| p.group == Group::Failed && !p.ignored)
            .filter(|p| matches!(p.subject, Subject::File(_)));
        let failed = files.count();
        app.set_can_show_failed(failed > 0);
        app.set_status(match failed {
            0 => SharedString::default(),
            n => failed_text(n).into(),
        });
    }
}

/// New problems from the core.
pub fn changed(app: &AppWindow, list: Arc<Vec<Problem>>) {
    app.set_problems(list.iter().filter(|p| !p.ignored).count() as i32);
    app.set_has_problems(!list.is_empty());
    let shown = is_shown();
    let moved = with_problems(|p| {
        p.all = list;
        p.show_failed(app);
        shown.then(|| {
            let ordered = in_old_order(&p.ordered, &p.all);
            p.refill(app, ordered)
        })
    });
    show_moved(app, moved.flatten());
}

fn show_moved(app: &AppWindow, moved: Option<(usize, f32)>) {
    if let Some((line, shift)) = moved {
        note_tab();
        app.invoke_problem_rows_changed(line as i32, shift);
    }
}

fn is_shown() -> bool {
    NAV.with(|n| matches!(n.borrow().page, Page::Problems(..)))
}

/// Keeps the tab for Back and Forward.
fn note_tab() {
    if let Some(tab) = with_problems(|p| p.tab)
        && is_shown()
    {
        NAV.with(|n| n.borrow_mut().page = Page::Problems(tab, None));
    }
}

/// "Show" in the status strip: the page on this tab, with focus on its first row.
pub fn open_tab(app: &AppWindow, tab: usize) {
    app.invoke_leave_for_page();
    if is_shown() {
        switch_tab(app, tab);
        app.invoke_focus_problem();
    } else {
        open(app, Page::Problems(tab, None));
    }
}

fn switch_tab(app: &AppWindow, tab: usize) {
    with_problems(|p| {
        p.tab = tab;
        p.fill(app);
    });
    note_tab();
    app.invoke_problem_tab_changed();
}

pub fn connect(app: &AppWindow, core: &Rc<CoreHandle>) {
    app.on_problem_row_at(|group, y, _| {
        PLACES.with_borrow(|p| p.row_in(group.max(0) as usize, y)) as i32
    });
    app.on_problem_on_screen(|row, y, height| {
        PLACES.with_borrow(|p| p.on_screen(row, y, height)) as i32
    });
    app.on_problem_top(|row| {
        PLACES.with_borrow(|p| p.rows.get(row.max(0) as usize).map_or(0.0, |r| r.0))
    });
    app.on_problem_row(|row| {
        let place = PLACES.with_borrow(|p| p.rows.get(row.max(0) as usize).copied());
        let found = with_problems(|p| Some(problem_row(&p.problem(row)?, place?.0, &p.home)));
        found.flatten().unwrap_or_default()
    });
    let w = app.as_weak();
    app.on_open_problems(move || {
        if !is_shown() {
            open(&w.unwrap(), Page::Problems(0, None));
        }
    });
    let w = app.as_weak();
    app.on_show_failed(move || open_tab(&w.unwrap(), FAILED));
    let w = app.as_weak();
    app.on_problems_switch_tab(move |tab| switch_tab(&w.unwrap(), tab.max(0) as usize));
    let w = app.as_weak();
    app.on_problems_set_ignored(move |on| {
        let app = w.unwrap();
        app.set_problems_show_ignored(on);
        let moved = with_problems(|p| {
            p.show_ignored = on;
            p.refill(&app, p.ordered.clone())
        });
        show_moved(&app, moved);
    });
    let w = app.as_weak();
    app.on_problem_open_folder(move |row, x, y| {
        let app = w.unwrap();
        let Some(problem) = with_problems(|p| p.problem(row)).flatten() else {
            return;
        };
        match folder_of(&problem) {
            Some(folder) => open_folder(&app, folder),
            None => pick(&app, &problem, (x, y), |app, file| {
                open_folder(app, containing(file));
            }),
        }
    });
    let w = app.as_weak();
    app.on_problem_copy_path(move |row, x, y| {
        let app = w.unwrap();
        let Some(problem) = with_problems(|p| p.problem(row)).flatten() else {
            return;
        };
        match files(&problem) {
            [one] => copy_path(&app, one),
            _ => pick(&app, &problem, (x, y), copy_path),
        }
    });
    let w = app.as_weak();
    app.on_problem_go_to_playlist(move |row| {
        let problem = with_problems(|p| p.problem(row)).flatten();
        let Some(Subject::Missing {
            playlist, entries, ..
        }) = problem.map(|p| p.subject)
        else {
            return;
        };
        let row = with_playlists(|p| p.row_of(playlist, *entries.first()?)).flatten();
        if let Some(row) = row {
            let app = w.unwrap();
            let from = leaving(&app);
            NAV.with(|n| n.borrow_mut().history.open(from));
            let to = Visit {
                page: Page::Playlist(playlist),
                focus: row as i32,
                scroll: 0.0,
            };
            arrive(&app, to, false);
        }
    });
    let (c, w) = (core.clone(), app.as_weak());
    app.on_problem_remove(move |row| {
        let problem = with_problems(|p| p.problem(row)).flatten();
        if let Some(Subject::Missing {
            title,
            playlist,
            name,
            entries,
            ..
        }) = problem.map(|p| p.subject)
            && let Some(command) = with_playlists(|p| p.remove_unseen(playlist, entries))
        {
            c.send(command);
            say_undo(&w.unwrap(), format!("Removed {title} from {name}"));
        }
    });
    let c = core.clone();
    app.on_problem_ignore(move |row, on| {
        if let Some(problem) = with_problems(|p| p.problem(row)).flatten() {
            c.send(match on {
                true => Command::Ignore(problem),
                false => Command::StopIgnoring(problem),
            });
        }
    });
}

fn pick(app: &AppWindow, problem: &Problem, at: (f32, f32), act: fn(&AppWindow, &Path)) {
    let files = files(problem).to_vec();
    // The name first: a long path is cut at its end.
    let line = |file: &PathBuf, home: &Path| {
        let name = file.file_name().unwrap_or(file.as_os_str());
        let folder = shown_path(&containing(file), home);
        format!("{}, in {folder}", clean(&name.to_string_lossy()))
    };
    let lines = with_problems(|p| files.iter().map(|f| line(f, &p.home)).collect());
    adding::pick_copy(app, files, lines.unwrap_or_default(), at, act);
}

fn copy_path(app: &AppWindow, path: &Path) {
    match path.to_str() {
        Some(path) => {
            app.invoke_copy_text(path.into());
            say(app, "Path copied".to_string());
        }
        // The clipboard holds text, and would get another path than the file's.
        None => say(app, "This path cannot be copied as text".to_string()),
    }
}

/// Opens a folder in the desktop's file manager, on a thread of its own: a disk that is gone can
/// take long to answer. Only ever a folder, so nothing in the library can be started by it.
fn open_folder(app: &AppWindow, folder: PathBuf) {
    let w = app.as_weak();
    std::thread::spawn(move || {
        let shown = clean(&folder.to_string_lossy());
        let problem = if !folder.is_dir() {
            Some(format!("There is no folder {shown} now"))
        } else {
            let mut program = Program::new("xdg-open");
            program.arg(&folder);
            program.stdin(Stdio::null()).stdout(Stdio::null());
            match program.status() {
                Ok(status) if status.success() => None,
                Ok(_) => Some(format!("The file manager could not open {shown}")),
                Err(e) => Some(format!("Could not start xdg-open to open {shown}: {e}")),
            }
        };
        if let Some(problem) = problem {
            let _ = w.upgrade_in_event_loop(move |app| say(&app, problem));
        }
    });
}

/// The folder "Open containing folder" opens; none for copies, which may be in several.
fn folder_of(problem: &Problem) -> Option<PathBuf> {
    match &problem.subject {
        Subject::File(path) | Subject::Missing { path, .. } => Some(containing(path)),
        // One that cannot be opened is shown in the folder that holds it; one with old tags is
        // where the files to fix are.
        Subject::Folder(path) if problem.group == Group::Failed => Some(containing(path)),
        Subject::Folder(path) => Some(path.clone()),
        Subject::Album { folder, .. } => Some(folder.clone()),
        Subject::Copies { .. } => None,
    }
}

fn containing(path: &Path) -> PathBuf {
    path.parent().unwrap_or(path).to_path_buf()
}

/// The paths a row shows.
fn files(problem: &Problem) -> &[PathBuf] {
    match &problem.subject {
        Subject::Copies { files, .. } => files,
        Subject::File(path) | Subject::Folder(path) | Subject::Missing { path, .. } => {
            std::slice::from_ref(path)
        }
        Subject::Album { folder, .. } => std::slice::from_ref(folder),
    }
}

fn group_number(problem: &Problem) -> usize {
    let found = GROUPS.iter().position(|(group, _)| *group == problem.group);
    found.unwrap_or_default()
}

fn problem_row(problem: &Problem, top: f32, home: &Path) -> ProblemRow {
    let paths: Vec<String> = files(problem).iter().map(|f| shown_path(f, home)).collect();
    let by = |title: &str, artist: &str| {
        (
            format!("{title} - {artist}"),
            format!("{title} by {artist}"),
        )
    };
    let mut reason = problem.reason.clone();
    let (name, said) = match &problem.subject {
        Subject::File(path) | Subject::Folder(path) => {
            let name = path
                .file_name()
                .unwrap_or(path.as_os_str())
                .to_string_lossy();
            (name.to_string(), name.to_string())
        }
        Subject::Album { title, artist, .. } | Subject::Copies { title, artist, .. } => {
            by(title, artist)
        }
        Subject::Missing { title, name, .. } => {
            reason = format!("In playlist {name}");
            (title.clone(), format!("{title}, file missing"))
        }
    };
    let place = match &problem.subject {
        Subject::File(path) | Subject::Folder(path) => shown_path(&containing(path), home),
        _ => paths.join(", "),
    };
    let ignored = if problem.ignored { ", ignored" } else { "" };
    ProblemRow {
        spoken: clean(&format!("{said}, {reason}, in {place}{ignored}")).into(),
        name: clean(&name).into(),
        reason: clean(&reason).into(),
        height: ROW + PATH_LINE * paths.len() as f32,
        paths: ModelRc::from(Rc::new(VecModel::from_iter(
            paths.iter().map(SharedString::from),
        ))),
        y: top,
        failed: problem.group == Group::Failed,
        ignored: problem.ignored,
        missing: problem.group == Group::Missing,
    }
}

/// "~/Music/Misc/broken.mp3"
fn shown_path(path: &Path, home: &Path) -> String {
    let text = match path.strip_prefix(home) {
        Ok(rest) if home.parent().is_some() => format!("~/{}", rest.display()),
        _ => path.display().to_string(),
    };
    clean(&text)
}

/// A file name or tag can hold a line break, which would run over the next row.
fn clean(text: &str) -> String {
    text.replace(char::is_control, "\u{fffd}")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(group: Group, path: &str) -> Problem {
        Problem {
            group,
            subject: Subject::File(path.into()),
            reason: "why".to_string(),
            ignored: false,
        }
    }

    fn paths(problems: &[Problem]) -> Vec<&str> {
        problems
            .iter()
            .map(|p| p.path().to_str().unwrap())
            .collect()
    }

    #[test]
    fn new_problems_go_to_the_end_of_their_group() {
        let old = [
            file(Group::Failed, "/m"),
            file(Group::Failed, "/p"),
            file(Group::Tags, "/x"),
        ];
        let mut changed = file(Group::Failed, "/p");
        changed.reason = "another".to_string();
        let new = [
            file(Group::Failed, "/a"),
            file(Group::Failed, "/m"),
            changed,
            file(Group::Tags, "/x"),
        ];
        let ordered = in_old_order(&old, &new);
        assert_eq!(paths(&ordered), ["/m", "/p", "/a", "/x"]);
        assert_eq!(ordered[1].reason, "another");
    }

    #[test]
    fn a_row_that_goes_leaves_its_place_to_the_next() {
        let all = ["/a", "/b", "/c"].map(|p| file(Group::Tags, p));
        let without = |n: usize| {
            let mut left = all.to_vec();
            left.remove(n);
            left
        };
        assert_eq!(follow(&all, all.get(1), &without(1)), 1);
        assert_eq!(follow(&all, all.get(2), &without(0)), 1);
        assert_eq!(follow(&all, all.get(2), &without(2)), 1);
        assert_eq!(follow(&all, all.first(), &[]), 0);
        assert_eq!(follow(&[], None, &all), 0);
    }

    #[test]
    fn a_duplicate_is_known_by_any_of_its_copies() {
        let copies = |files: &[&str]| Problem {
            subject: Subject::Copies {
                title: "Song".to_string(),
                artist: "Someone".to_string(),
                files: files.iter().map(PathBuf::from).collect(),
            },
            ..file(Group::Duplicates, "")
        };
        let old = [copies(&["/b", "/c", "/d"]), copies(&["/x", "/y"])];
        let fewer = [copies(&["/c", "/d"]), copies(&["/x", "/y"])];
        let more = [copies(&["/a", "/x", "/y"]), copies(&["/b", "/c", "/d"])];
        assert_eq!(paths(&in_old_order(&old, &fewer)), ["/c", "/x"]);
        assert_eq!(paths(&in_old_order(&old, &more)), ["/b", "/a"]);
        assert_eq!(follow(&old, old.first(), &fewer), 0);
        assert_eq!(follow(&old, old.get(1), &more), 0);
    }

    #[test]
    fn rows_are_found_by_their_place() {
        // Two groups with headings: rows at 44-94 and 94-162, then at 206-256.
        let places = Places {
            rows: vec![(44.0, 50.0), (94.0, 68.0), (206.0, 50.0)],
            groups: [(0, 44.0), (2, 206.0), (3, 256.0), (3, 256.0), (3, 256.0)],
        };
        assert_eq!(places.row_in(0, 0.0), 0);
        assert_eq!(places.row_in(0, 50.0), 1);
        assert_eq!(places.row_in(1, -200.0), 0);
        assert_eq!(places.row_in(1, 60.0), 1);
        assert_eq!(places.on_screen(0, 0.0, 100.0), 0);
        assert_eq!(places.on_screen(0, 100.0, 100.0), 1);
        assert_eq!(places.on_screen(2, 0.0, 100.0), 1);
        assert_eq!(places.on_screen(-1, 210.0, 1.0), 2);
        assert_eq!(places.on_screen(-1, 900.0, 1.0), 2);
    }

    #[test]
    fn a_row_says_where_the_file_is() {
        let home = Path::new("/home/me");
        let row = problem_row(&file(Group::Failed, "/home/me/Music/a\nb.mp3"), 0.0, home);
        assert_eq!(row.name, "a\u{fffd}b.mp3");
        assert_eq!(row.spoken, "a\u{fffd}b.mp3, why, in ~/Music");
        assert_eq!(row.paths.row_data(0).unwrap(), "~/Music/a\u{fffd}b.mp3");
        assert_eq!(shown_path(Path::new("/mnt/x.mp3"), home), "/mnt/x.mp3");
    }

    #[test]
    fn only_folders_are_opened() {
        let failed = file(Group::Failed, "/m/a/b.mp3");
        assert_eq!(folder_of(&failed), Some("/m/a".into()));
        let folder = |group| Problem {
            subject: Subject::Folder("/m/old".into()),
            ..file(group, "")
        };
        assert_eq!(folder_of(&folder(Group::Failed)), Some("/m".into()));
        assert_eq!(folder_of(&folder(Group::Tags)), Some("/m/old".into()));
    }
}
