use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use calando_core::control::{Command, Event};
use calando_core::problems::{Group, Problem, Subject};
use cucumber::gherkin::Step;
use cucumber::{given, then, when};

use crate::commands::Core;
use crate::grouping::{spec, spec_cases};
use crate::scan::{cell, table_rows};
use crate::watch::wait_until;
use crate::world::*;

fn group_named(name: &str) -> Group {
    match name {
        "Failed" => Group::Failed,
        "Tags" => Group::Tags,
        "Art" => Group::Art,
        "Duplicates" => Group::Duplicates,
        "Missing" => Group::Missing,
        _ => panic!("no problem group {name:?}"),
    }
}

/// What a step names, as `the file "x"`, `the folder "x"`, `the album "t" by "a"`,
/// `"t" by "a"` (a set of copies) or `"t" in "p"` (a playlist's missing file).
enum What {
    File(String),
    Folder(String),
    Album(String, String),
    Copies(String, String),
    Missing(String, String),
}

fn what(text: &str) -> What {
    let parts: Vec<&str> = text.split('"').collect();
    match parts.as_slice() {
        ["the file ", path, ""] => What::File(path.to_string()),
        ["the folder ", path, ""] => What::Folder(path.to_string()),
        ["the album ", title, " by ", artist, ""] => {
            What::Album(title.to_string(), artist.to_string())
        }
        ["", title, " by ", artist, ""] => What::Copies(title.to_string(), artist.to_string()),
        ["", title, " in ", playlist, ""] => What::Missing(title.to_string(), playlist.to_string()),
        _ => panic!("cannot tell what {text:?} names"),
    }
}

impl Calando {
    fn music_path(&self, written: &str) -> PathBuf {
        let folder = self.music_folder.clone().expect("music folder set");
        if written == "." {
            folder
        } else {
            folder.join(written)
        }
    }

    fn is_named(&self, problem: &Problem, group: Group, named: &What) -> bool {
        problem.group == group
            && match (&problem.subject, named) {
                (Subject::File(path), What::File(p)) => *path == self.music_path(p),
                (Subject::Folder(path), What::Folder(p)) => *path == self.music_path(p),
                (Subject::Album { title, artist, .. }, What::Album(t, a))
                | (Subject::Copies { title, artist, .. }, What::Copies(t, a)) => {
                    title == t && artist == a
                }
                (Subject::Missing { title, name, .. }, What::Missing(t, p)) => {
                    title == t && name == p
                }
                _ => false,
            }
    }

    fn find_problem(&self, problems: &[Problem], group: &str, named: &str) -> Option<Problem> {
        let (group, named) = (group_named(group), what(named));
        let found: Vec<&Problem> = problems
            .iter()
            .filter(|p| self.is_named(p, group, &named))
            .collect();
        assert!(found.len() <= 1, "more than one problem matches: {found:?}");
        found.first().map(|p| (*p).clone())
    }

    /// A problem as the spec and the tables write it: group, what, reason; copies as their files.
    fn written(&self, problem: &Problem) -> (String, String, String) {
        let group = format!("{:?}", problem.group);
        let what = match &problem.subject {
            Subject::File(path) | Subject::Folder(path) => {
                let relative = self.relative(path);
                if relative.is_empty() {
                    ".".to_string()
                } else {
                    relative
                }
            }
            Subject::Album { title, .. } => title.clone(),
            Subject::Copies {
                title,
                artist,
                files,
            } => {
                let files: Vec<String> = files.iter().map(|f| self.relative(f)).collect();
                format!("{title} by {artist}: {}", files.join(", "))
            }
            Subject::Missing { title, name, .. } => format!("{title} in {name}"),
        };
        (group, what, problem.reason.clone())
    }
}

#[then(regex = r#"^the (\w+) problems are exactly those in messy-library\.toml, none ignored$"#)]
fn problems_as_spec(world: &mut Calando, group: String) {
    let problems = world.core().problems();
    let in_group: Vec<&Problem> = problems
        .iter()
        .filter(|p| p.group == group_named(&group))
        .collect();
    let ignored: Vec<&&Problem> = in_group.iter().filter(|p| p.ignored).collect();
    assert!(ignored.is_empty(), "ignored: {ignored:?}");
    let mut got: Vec<(String, String, String)> =
        in_group.iter().map(|p| world.written(p)).collect();
    got.sort();
    let spec = spec();
    let text = |t: &toml::Table, key: &str| t.get(key).and_then(|v| v.as_str()).map(str::to_string);
    let mut want: Vec<(String, String, String)> = spec_cases(&spec)
        .iter()
        .filter_map(|c| c.as_table()?.get("problem")?.as_array())
        .flatten()
        .filter_map(|p| p.as_table())
        .filter(|p| text(p, "group").as_deref() == Some(group.to_lowercase().as_str()))
        .map(|p| {
            if let Some(files) = p.get("files").and_then(|f| f.as_array()) {
                let mut files: Vec<&str> = files.iter().filter_map(|f| f.as_str()).collect();
                files.sort();
                let what = format!(
                    "{} by {}: {}",
                    text(p, "title").expect("title"),
                    text(p, "artist").expect("artist"),
                    files.join(", ")
                );
                (group.clone(), what, format!("{} copies", files.len()))
            } else {
                let what = text(p, "file")
                    .or_else(|| text(p, "folder"))
                    .or_else(|| text(p, "album"))
                    .expect("file, folder or album");
                (group.clone(), what, text(p, "reason").expect("reason"))
            }
        })
        .collect();
    want.sort();
    assert!(!want.is_empty(), "the spec lists no {group} problems");
    assert_eq!(got, want);
}

#[then(regex = r#"^the (\w+) problems include the (file|folder) "(.+)" with "(.+)"$"#)]
fn problems_include(
    world: &mut Calando,
    group: String,
    kind: String,
    path: String,
    reason: String,
) {
    let problems = world.core().problems();
    let named = format!("the {kind} \"{path}\"");
    let problem = world
        .find_problem(&problems, &group, &named)
        .unwrap_or_else(|| panic!("no {group} problem of {named}: {problems:?}"));
    assert_eq!(problem.reason, reason);
}

#[then(
    "the last Problems changed event lists Failed, then Tags, then Art, then Duplicates, each sorted by path"
)]
fn problems_sorted(world: &mut Calando) {
    let problems = world.core().problems();
    let order: Vec<(Group, &Path)> = problems.iter().map(|p| (p.group, p.path())).collect();
    let mut sorted = order.clone();
    sorted.sort();
    assert_eq!(order, sorted);
    let mut groups: Vec<Group> = order.iter().map(|(g, _)| *g).collect();
    groups.dedup();
    assert_eq!(
        groups,
        [Group::Failed, Group::Tags, Group::Art, Group::Duplicates]
    );
}

#[given("the music folder's read permission is removed")]
fn music_folder_unreadable(world: &mut Calando) {
    let folder = world.music_folder.clone().expect("music folder set");
    std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o300)).expect("chmod");
}

#[then("the problems are:")]
fn problems_are(world: &mut Calando, step: &Step) {
    let problems = world.core().problems();
    let got: Vec<(String, String, String)> = problems.iter().map(|p| world.written(p)).collect();
    let want: Vec<(String, String, String)> = table_rows(step)
        .iter()
        .map(|row| {
            (
                cell(row, "group").to_string(),
                cell(row, "what").to_string(),
                cell(row, "reason").to_string(),
            )
        })
        .collect();
    assert_eq!(got, want);
}

#[then("a Problems changed event arrives within 1 s, before any Scan is sent")]
fn problems_at_start(world: &mut Calando) {
    let core = world.core();
    wait_until(core, 1.0, |c| !c.problems_seen.is_empty());
    assert!(!core.problems_seen.is_empty(), "no Problems changed event");
    assert!(!core.scan_sent);
}

#[then("it lists the same problems as before the restart")]
fn same_problems_as_before(world: &mut Calando) {
    let before = world.problems_before.clone().expect("a restart");
    assert!(!before.is_empty());
    assert_eq!(world.core().problems_seen[0], before);
}

#[then("no Problems changed event came after the Scan was sent")]
fn no_problems_event(world: &mut Calando) {
    let core = world.core();
    let came: Vec<&Event> = core
        .seen
        .iter()
        .filter(|e| matches!(e, Event::ProblemsChanged(_)))
        .collect();
    assert!(came.is_empty(), "{came:?}");
}

#[given(regex = r#"^I sent (Ignore|Stop ignoring) for the (\w+) problem of (.+)$"#)]
#[when(regex = r#"^I send (Ignore|Stop ignoring) for the (\w+) problem of (.+)$"#)]
fn send_ignore(world: &mut Calando, command: String, group: String, named: String) {
    let problems = world.core().problems();
    let problem = world
        .find_problem(&problems, &group, &named)
        .unwrap_or_else(|| panic!("no {group} problem of {named}: {problems:?}"));
    let core = world.core();
    core.problems_mark = core.problems_seen.len();
    core.handle.send(match command.as_str() {
        "Ignore" => Command::Ignore(problem),
        _ => Command::StopIgnoring(problem),
    });
    // Given: the change has been made before the scenario goes on.
    wait_until(core, 2.0, |c| c.problems_seen.len() > c.problems_mark);
}

impl Core {
    /// The first list after the last command, or after the start.
    fn next_problems(&mut self) -> Arc<Vec<Problem>> {
        wait_until(self, 2.0, |c| c.problems_seen.len() > c.problems_mark);
        self.problems_seen
            .get(self.problems_mark)
            .cloned()
            .expect("a Problems changed event within 2 s")
    }
}

#[then(regex = r#"^the next Problems changed event marks the (\w+) problem of (.+) as ignored$"#)]
fn next_marks_ignored(world: &mut Calando, group: String, named: String) {
    let problems = world.core().next_problems();
    let problem = world
        .find_problem(&problems, &group, &named)
        .unwrap_or_else(|| panic!("no {group} problem of {named}: {problems:?}"));
    assert!(problem.ignored, "{problem:?}");
    world.core().checked = Some(problem);
}

#[then("no other problem is marked as ignored")]
fn no_other_ignored(world: &mut Calando) {
    let core = world.core();
    let checked = core.checked.clone().expect("a problem was checked");
    let list = core.problems_seen[core.problems_mark].clone();
    let others: Vec<&Problem> = list
        .iter()
        .filter(|p| p.ignored && **p != checked)
        .collect();
    assert!(others.is_empty(), "{others:?}");
}

#[then("the next Problems changed event marks no problem as ignored")]
fn next_marks_none(world: &mut Calando) {
    let problems = world.core().next_problems();
    assert!(!problems.is_empty());
    let ignored: Vec<&Problem> = problems.iter().filter(|p| p.ignored).collect();
    assert!(ignored.is_empty(), "{ignored:?}");
}

fn retag(path: &Path, change: impl FnOnce(&mut lofty::tag::Tag)) {
    use lofty::config::WriteOptions;
    use lofty::file::TaggedFileExt;
    use lofty::tag::TagExt;
    let mut file = lofty::read_from_path(path).expect("read tags");
    let tag = file.primary_tag_mut().expect("a tag");
    change(tag);
    tag.save_to_path(path, WriteOptions::default())
        .expect("write tags");
}

#[when(expr = "the title of {string} is set to {string}")]
fn set_title(world: &mut Calando, file: String, title: String) {
    use lofty::tag::Accessor;
    retag(&world.in_music_folder(&file), |tag| tag.set_title(title));
}

#[when(expr = "the album of {string} is set to {string}")]
fn set_album(world: &mut Calando, file: String, album: String) {
    use lofty::tag::Accessor;
    let core = world.core();
    core.problems_mark = core.problems_seen.len();
    retag(&world.in_music_folder(&file), |tag| tag.set_album(album));
}

#[when(expr = "the artist of {string} is removed")]
fn remove_artist(world: &mut Calando, file: String) {
    use lofty::tag::Accessor;
    retag(&world.in_music_folder(&file), |tag| tag.remove_artist());
}

#[then(expr = "within {int} s a track in the list is called {string}")]
fn within_track_called(world: &mut Calando, secs: u64, title: String) {
    // Until Scan finished, the problems of the scan that read the file have not come yet.
    let core = world.core();
    let done = |c: &Core| {
        c.tracks.iter().any(|t| t.title == title)
            && c.seen
                .iter()
                .any(|e| matches!(e, Event::ScanFinished { .. }))
    };
    wait_until(core, secs as f64, done);
    assert!(done(core), "no track {title:?} after a finished scan");
}

#[then(regex = r#"^the (\w+) problem of (.+) says "(.+)" and is marked as ignored$"#)]
fn problem_says_ignored(world: &mut Calando, group: String, named: String, reason: String) {
    let problems = world.core().problems();
    let problem = world
        .find_problem(&problems, &group, &named)
        .unwrap_or_else(|| panic!("no {group} problem of {named}: {problems:?}"));
    assert_eq!(
        (problem.reason.as_str(), problem.ignored),
        (reason.as_str(), true)
    );
}

/// Waits until the latest list has the problem `done` accepts, or none when `done` takes `None`.
fn within_problem(
    world: &mut Calando,
    secs: u64,
    group: &str,
    named: &str,
    done: impl Fn(Option<&Problem>) -> bool,
) -> Option<Problem> {
    let until = Instant::now() + Duration::from_secs(secs);
    loop {
        let problems = world.core().problems();
        let found = world.find_problem(&problems, group, named);
        if done(found.as_ref()) {
            return found;
        }
        let Some(left) = until.checked_duration_since(Instant::now()) else {
            panic!("within {secs} s: {group} problem of {named} is {found:?}");
        };
        let core = world.core();
        let seen = core.problems_seen.len();
        wait_until(core, left.as_secs_f64(), |c| c.problems_seen.len() > seen);
    }
}

#[then(regex = r#"^within (\d+) s the (\w+) problem of (.+) says "(.+)"$"#)]
fn within_problem_says(
    world: &mut Calando,
    secs: u64,
    group: String,
    named: String,
    reason: String,
) {
    let found = within_problem(world, secs, &group, &named, |p| {
        p.is_some_and(|p| p.reason == reason)
    });
    world.core().checked = found;
}

#[then(regex = r#"^within (\d+) s the (\w+) problem of (.+) lists (\d+) copies$"#)]
fn within_copies(world: &mut Calando, secs: u64, group: String, named: String, copies: usize) {
    let found = within_problem(world, secs, &group, &named, |p| {
        p.is_some_and(
            |p| matches!(&p.subject, Subject::Copies { files, .. } if files.len() == copies),
        )
    });
    world.core().checked = found;
}

#[then("it is not marked as ignored")]
fn checked_not_ignored(world: &mut Calando) {
    let checked = world.core().checked.clone().expect("a problem was checked");
    assert!(!checked.ignored, "{checked:?}");
}

#[when(expr = "the file {string} from the messy library is copied in as {string}")]
fn copy_messy_file_in_as(world: &mut Calando, file: String, name: String) {
    std::fs::copy(world.messy_source(&file), world.in_music_folder(&name)).expect("copy file");
}

#[then(regex = r#"^within (\d+) s there is no (\w+) problem of (.+)$"#)]
fn within_no_problem(world: &mut Calando, secs: u64, group: String, named: String) {
    within_problem(world, secs, &group, &named, |p| p.is_none());
}

#[then("the other Tags problems are unchanged")]
fn other_tags_unchanged(world: &mut Calando) {
    let core = world.core();
    let before = core.problems_seen[..core.problems_mark]
        .last()
        .cloned()
        .expect("a list before the change");
    let after = core.problems();
    let tags = |list: &[Problem]| -> Vec<Problem> {
        list.iter()
            .filter(|p| p.group == Group::Tags)
            .cloned()
            .collect()
    };
    let (before, after) = (tags(&before), tags(&after));
    assert_eq!(
        before.len(),
        after.len() + 1,
        "before {before:?}, after {after:?}"
    );
    assert!(after.iter().all(|p| before.contains(p)), "after {after:?}");
}

#[when(expr = "a cover image {string} is added to the music folder")]
fn add_cover(world: &mut Calando, name: String) {
    std::fs::copy(
        world.messy_source("Art/Cover Wins/cover.jpg"),
        world.in_music_folder(&name),
    )
    .expect("copy cover");
}

fn missing(problems: &[Problem]) -> Vec<(&str, &str)> {
    let named = problems.iter().filter_map(|p| match &p.subject {
        Subject::Missing { title, name, .. } => Some((title.as_str(), name.as_str())),
        _ => None,
    });
    named.collect()
}

#[then(regex = r#"^the Missing problems are ("[^"]*" in "[^"]*"(?: and "[^"]*" in "[^"]*")*)$"#)]
fn missing_problems_are(world: &mut Calando, wanted: String) {
    let quoted: Vec<&str> = wanted.split('"').skip(1).step_by(2).collect();
    let wanted: Vec<(&str, &str)> = quoted.chunks(2).map(|c| (c[0], c[1])).collect();
    assert_eq!(missing(&world.core().problems()), wanted);
}

#[then("there are no Missing problems")]
fn no_missing_problems(world: &mut Calando) {
    let core = world.core();
    let ever = core.problems_seen.iter().any(|p| !missing(p).is_empty());
    assert!(ever, "there was one before");
    assert_eq!(missing(&core.problems()), []);
}

#[then("no Missing problem was ever listed")]
fn never_missing_problem(world: &mut Calando) {
    for problems in &world.core().problems_seen {
        assert_eq!(missing(problems), []);
    }
}

#[then("the Missing problems are the last of the list")]
fn missing_last(world: &mut Calando) {
    let problems = world.core().problems();
    let first = problems.iter().position(|p| p.group == Group::Missing);
    let first = first.expect("a Missing problem");
    assert!(first > 0, "other problems come before: {problems:?}");
    assert!(problems[first..].iter().all(|p| p.group == Group::Missing));
}

#[then(regex = r#"^the Missing problem of (.+) names the file "([^"]*)" and (\d+) entr(?:y|ies)$"#)]
fn missing_names(world: &mut Calando, named: String, file: String, count: usize) {
    let problems = world.core().problems();
    let problem = world.find_problem(&problems, "Missing", &named);
    let problem = problem.unwrap_or_else(|| panic!("no Missing problem of {named}: {problems:?}"));
    assert_eq!(problem.reason, "File missing");
    match problem.subject {
        Subject::Missing { path, entries, .. } => {
            assert_eq!(path, world.in_music_folder(&file));
            assert_eq!(entries.len(), count);
        }
        other => panic!("{other:?}"),
    }
}

#[then(regex = r#"^the latest list marks the (\w+) problem of (.+) as ignored$"#)]
fn latest_marks_ignored(world: &mut Calando, group: String, named: String) {
    let core = world.core();
    core.problems_mark = core.problems_seen.len() - 1;
    next_marks_ignored(world, group, named);
}

#[then("the edit sent no Problems changed event")]
fn edit_sent_no_problems(world: &mut Calando) {
    assert_eq!(
        world.core().problems_seen.len(),
        world.playlists.problems_seen
    );
}

#[then(expr = "within {int} s the track list holds the file {string}")]
fn within_file_listed(world: &mut Calando, secs: u64, file: String) {
    let path = world.in_music_folder(&file);
    let core = world.core();
    // The problems of the scan that found the file come before its Scan finished.
    let done = |c: &Core| {
        c.tracks.iter().any(|t| t.path == path)
            && matches!(c.seen.last(), Some(Event::ThumbnailsReady(_)))
    };
    wait_until(core, secs as f64, done);
    assert!(done(core), "no {file:?} after a finished scan");
}
