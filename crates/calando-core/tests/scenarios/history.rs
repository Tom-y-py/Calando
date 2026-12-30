use std::time::{Duration, Instant};

use calando_core::control::{Command, Event, Span};
use calando_core::history::counts;
use cucumber::{given, then, when};

use crate::world::*;

/// "1:29" or "2:00:00".
fn time(text: &str) -> Duration {
    let parts = text.split(':').map(|p| p.parse::<u64>().expect("a time"));
    Duration::from_secs(parts.fold(0, |total, part| total * 60 + part))
}

#[given(regex = r"^a track of ([\d:]+)$")]
fn a_track_of(world: &mut Calando, length: String) {
    world.history.length = time(&length);
}

#[when(regex = r"^([\d:]+) of it has been heard$")]
fn heard_of_it(world: &mut Calando, heard: String) {
    world.history.heard = time(&heard);
}

#[then(regex = r"^it (counts as played|does not count)$")]
fn it_counts(world: &mut Calando, counted: String) {
    let test = &world.history;
    assert_eq!(
        counts(test.heard, test.length),
        counted == "counts as played"
    );
}

#[derive(Debug, Default)]
pub(crate) struct HistoryTest {
    length: Duration,
    heard: Duration,
    answers: u8,
    listened: usize,
}

fn listen(world: &mut Calando, title: &str, secs: f64) {
    // After a restart the track list may not have come yet.
    if world.core().tracks.is_empty() {
        settle(world);
    }
    let core = world.core();
    let number = core.number(title);
    core.handle.send(Command::Play(number));
    listen_on(world, secs);
}

#[given(regex = r#"^I listen to "([^"]*)" for ([\d.]+) s$"#)]
#[when(regex = r#"^I listen to "([^"]*)" for ([\d.]+) s$"#)]
fn listen_to(world: &mut Calando, title: String, secs: f64) {
    listen(world, &title, secs);
}

#[when(regex = r#"^I listen to "([^"]*)" for ([\d.]+) s (\d+) times$"#)]
fn listen_times(world: &mut Calando, title: String, secs: f64, times: usize) {
    for _ in 0..times {
        listen(world, &title, secs);
    }
}

#[when(regex = r"^I listen on for ([\d.]+) s$")]
fn listen_on(world: &mut Calando, secs: f64) {
    let heard = Duration::from_secs_f64(secs);
    world.core().handle.send(Command::PretendHeard(heard));
}

#[when(expr = "I play {string} from the history")]
fn play_from_history(world: &mut Calando, title: String) {
    let core = world.core();
    // What came before says nothing about this play.
    while let Ok(event) = core.events.recv_timeout(Duration::from_millis(300)) {
        core.note(&event);
        core.seen.push(event);
    }
    core.queue_mark = core.queues_seen.len();
    let number = core.number(&title);
    core.handle.send(Command::PlayNow(number));
}

/// Commands are answered in order: once this volume is, so is everything sent before it.
pub(crate) fn settle(world: &mut Calando) {
    world.history.answers = world.history.answers % 90 + 1;
    let mark = world.history.answers;
    world.core().handle.send(Command::SetVolume(mark));
    let answered = world.core().wait_for(
        Duration::from_secs(20),
        |e| matches!(e, Event::VolumeChanged { volume, .. } if *volume == mark),
    );
    assert!(answered.is_some(), "the core answers");
}

fn shown(world: &mut Calando) -> Vec<String> {
    let core = world.core();
    (core.history.iter())
        .map(|&n| core.tracks[n].title.clone())
        .collect()
}

pub(crate) fn titles(text: &str) -> Vec<String> {
    let parts = text.split('"').skip(1).step_by(2);
    parts.map(str::to_string).collect()
}

#[then(regex = r#"^the history is ("[^"]*"(?:, "[^"]*")*)$"#)]
fn history_is(world: &mut Calando, want: String) {
    settle(world);
    assert_eq!(shown(world), titles(&want));
}

#[when(expr = "I listen to {int} different tracks")]
fn listen_to_different(world: &mut Calando, tracks: usize) {
    settle(world);
    for number in 0..tracks {
        world.core().handle.send(Command::Play(number));
        listen_on(world, 300.0);
    }
    world.history.listened = tracks;
}

#[then(expr = "the history is the {int} before the last, newest first")]
fn history_is_last(world: &mut Calando, count: usize) {
    settle(world);
    let last = world.history.listened - 1;
    let want: Vec<usize> = (last - count..last).rev().collect();
    assert_eq!(*world.core().history, want);
}

#[then("the history is empty")]
fn history_empty(world: &mut Calando) {
    settle(world);
    assert_eq!(shown(world), Vec::<String>::new());
}

#[then(expr = "the history stays empty for {int} s")]
fn history_stays_empty(world: &mut Calando, secs: u64) {
    let until = Instant::now() + Duration::from_secs(secs);
    while let Some(left) = until.checked_duration_since(Instant::now()) {
        world
            .core()
            .wait_for(left, |e| matches!(e, Event::HistoryChanged(_)));
        assert_eq!(shown(world), Vec::<String>::new());
    }
}

#[then(regex = r"^the play counts for (this month|this year|all time) are (.+)$")]
fn play_counts(world: &mut Calando, span: String, want: String) {
    let counts = counted(world, span_named(&span));
    let tracks = &world.core().tracks;
    let counts: Vec<String> = (counts.iter())
        .map(|&(n, plays)| format!("\"{}\" {plays}", tracks[n].title))
        .collect();
    let want = if want == "empty" { "" } else { &want };
    assert_eq!(counts.join(", "), want);
}

pub(crate) fn span_named(name: &str) -> Span {
    match name {
        "this month" => Span::Month,
        "this year" => Span::Year,
        "all time" => Span::AllTime,
        other => panic!("no time span {other:?}"),
    }
}

pub(crate) fn counted(world: &mut Calando, span: Span) -> Vec<(usize, usize)> {
    world.core().handle.send(Command::CountPlays(span));
    let event = world.core().wait_for(
        Duration::from_secs(10),
        |e| matches!(e, Event::PlaysCounted(counted, _) if *counted == span),
    );
    let Some(Event::PlaysCounted(_, counts)) = event else {
        panic!("no Plays counted event");
    };
    counts.to_vec()
}

#[given(regex = r"^it is (\d+-\d+-\d+ \d+:\d+)$")]
#[when(regex = r"^it is (\d+-\d+-\d+ \d+:\d+)$")]
fn it_is(world: &mut Calando, local: String) {
    let db = rusqlite::Connection::open_in_memory().expect("SQLite");
    let secs: i64 = db
        .query_row(
            "SELECT CAST(strftime('%s', ?, 'utc') AS INTEGER)",
            [local],
            |row| row.get(0),
        )
        .expect("a time");
    world.core().handle.send(Command::PretendTime(secs * 1000));
}

#[then("the library was saved")]
fn library_saved(world: &mut Calando) {
    let is_unsaved =
        |e: &&Event| matches!(e, Event::Error(m) if m.starts_with("Could not save the library"));
    let unsaved: Vec<_> = world.core().seen.iter().filter(is_unsaved).collect();
    assert!(unsaved.is_empty(), "{unsaved:?}");
}

#[then("no error event is about plays")]
fn no_play_errors(world: &mut Calando) {
    let about_plays = |e: &&Event| matches!(e, Event::Error(m) if m.contains("play history"));
    let errors: Vec<_> = world.core().seen.iter().filter(about_plays).collect();
    assert!(errors.is_empty(), "{errors:?}");
}

/// The database is put back as it was before the core could store anything at quit.
#[when("the core is restarted as after a crash")]
fn crash(world: &mut Calando) {
    settle(world);
    let path = world.database().path;
    let crashed = std::fs::read(&path).expect("read the database");
    world.restart_core_with(|_| std::fs::write(&path, crashed).expect("write the database"));
}

#[when("the core is restarted on its database as schema version 12 left it")]
fn restart_from_version_12(world: &mut Calando) {
    let path = world.database().path;
    world.restart_core_with(|_| {
        let db = rusqlite::Connection::open(&path).expect("open the database");
        db.execute_batch(
            "DROP TABLE home_page; ALTER TABLE queue_state DROP COLUMN from_origin;
             ALTER TABLE queue_state DROP COLUMN from_playlist;
             ALTER TABLE queue_state DROP COLUMN picked;
             ALTER TABLE plays DROP COLUMN origin; ALTER TABLE plays DROP COLUMN playlist;
             DROP TABLE artist_page; ALTER TABLE queue_state DROP COLUMN from_artist;
             ALTER TABLE tracks DROP COLUMN release_type;
             ALTER TABLE tracks DROP COLUMN read_again;
             DROP TABLE plays; ALTER TABLE queue_state DROP COLUMN heard_ns;
             PRAGMA user_version = 12;",
        )
        .expect("take schema steps 13 to 15 back");
    });
}
