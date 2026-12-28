use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use calando_core::control::{Command, Event, QueuePart, QueueView, Repeat, Start};
use calando_core::queue::{Previous, Queue};
use cucumber::{given, then, when};

use crate::world::*;

/// The queue on its own, with made-up track names as paths.
#[derive(Debug, Default)]
pub(crate) struct QueueTest {
    queue: Queue,
    list: Option<(String, Vec<PathBuf>)>,
    /// What the last action asked to play, and what was playing before it.
    outcome: Option<Outcome>,
    before: Option<PathBuf>,
    /// The Queue changed view the last core step matched, for "it has".
    view: Option<Arc<QueueView>>,
    /// Every track played to its end, and "Next from" before the last shuffle step.
    played: Vec<PathBuf>,
    from_before: Vec<PathBuf>,
    starts: Vec<PathBuf>,
}

#[derive(Debug, PartialEq)]
enum Outcome {
    Play(Option<PathBuf>),
    Restart,
}

impl QueueTest {
    fn act(&mut self, action: impl FnOnce(&mut Queue) -> Outcome) {
        self.before = self.queue.current().map(Path::to_path_buf);
        self.outcome = Some(action(&mut self.queue));
    }
}

/// "A, B and C" or "A, B, C" as names.
fn names(text: &str) -> Vec<String> {
    text.replace(" and ", ", ")
        .split(", ")
        .map(|n| n.trim().to_string())
        .collect()
}

fn paths(text: &str) -> Vec<PathBuf> {
    names(text).into_iter().map(PathBuf::from).collect()
}

fn shown(paths: &[PathBuf]) -> String {
    let names: Vec<_> = paths.iter().map(|p| p.display().to_string()).collect();
    names.join(", ")
}

fn part(text: &str) -> QueuePart {
    match text {
        "Next in queue" => QueuePart::NextInQueue,
        "Next from" => QueuePart::NextFrom,
        _ => panic!("no queue part {text:?}"),
    }
}

fn repeat(text: &str) -> Repeat {
    match text {
        "Off" => Repeat::Off,
        "All" => Repeat::All,
        "One" => Repeat::One,
        _ => panic!("no repeat mode {text:?}"),
    }
}

/// Counted from 1 in the scenarios, from 0 in the queue.
fn place(number: usize) -> usize {
    number.checked_sub(1).expect("places count from 1")
}

fn play_from(world: &mut Calando, name: String, list: Vec<PathBuf>, track: &str) {
    let index = list
        .iter()
        .position(|p| p == Path::new(track))
        .unwrap_or_else(|| panic!("no track {track} in the list"));
    world.queue.list = Some((name.clone(), list.clone()));
    world
        .queue
        .act(|q| Outcome::Play(q.start(name, list, index)));
}

#[given(regex = r#"^a list "([^"]*)" with the tracks (.+)$"#)]
fn a_list(world: &mut Calando, name: String, tracks: String) {
    world.queue.list = Some((name, paths(&tracks)));
}

#[given(regex = r"^I play (\S+) from it$")]
#[when(regex = r"^I play (\S+) from it$")]
fn play_from_it(world: &mut Calando, track: String) {
    let (name, list) = world.queue.list.clone().expect("a list was given");
    play_from(world, name, list, &track);
}

#[when(regex = r#"^I play (\S+) from a list "([^"]*)" with the tracks (.+)$"#)]
fn play_from_list(world: &mut Calando, track: String, name: String, tracks: String) {
    play_from(world, name, paths(&tracks), &track);
}

#[given(regex = r"^I add (.+) to the queue$")]
#[when(regex = r"^I add (.+) to the queue$")]
fn add_to_queue(world: &mut Calando, tracks: String) {
    world.queue.queue.add(paths(&tracks));
}

#[given(regex = r"^repeat is (Off|All|One)$")]
fn repeat_is(world: &mut Calando, mode: String) {
    world.queue.queue.repeat = repeat(&mode);
}

#[given("I press Next")]
#[when("I press Next")]
fn press_next(world: &mut Calando) {
    world.queue.act(|q| Outcome::Play(q.advance(false)));
}

#[given("the track ends")]
#[when("the track ends")]
fn track_ends(world: &mut Calando) {
    world.queue.act(|q| Outcome::Play(q.advance(true)));
}

#[when(expr = "I press Previous after {int} s of play")]
fn press_previous(world: &mut Calando, secs: u64) {
    world
        .queue
        .act(|q| match q.previous(Duration::from_secs(secs)) {
            Some(Previous::Restart) => Outcome::Restart,
            Some(Previous::Play(path)) => Outcome::Play(Some(path)),
            None => Outcome::Play(None),
        });
}

#[when(regex = r#"^I remove track (\d+) of "(Next in queue|Next from)"$"#)]
fn remove(world: &mut Calando, number: usize, which: String) {
    world.queue.queue.remove(part(&which), place(number));
}

#[when(regex = r#"^I move track (\d+) of "(Next in queue|Next from)" to place (\d+)$"#)]
fn move_track(world: &mut Calando, number: usize, which: String, to: usize) {
    world
        .queue
        .queue
        .move_track(part(&which), place(number), place(to));
}

#[when(regex = r#"^I move track (\d+) of "Next from" to place (\d+) of "Next in queue"$"#)]
fn move_to_queue(world: &mut Calando, number: usize, to: usize) {
    world.queue.queue.move_to_queue(place(number), place(to));
}

#[when("I clear the queue")]
fn clear(world: &mut Calando) {
    world.queue.queue.clear();
}

#[given(regex = r#"^I jump to track (\d+) of "(Next in queue|Next from)"$"#)]
#[when(regex = r#"^I jump to track (\d+) of "(Next in queue|Next from)"$"#)]
fn jump(world: &mut Calando, number: usize, which: String) {
    world
        .queue
        .act(|q| Outcome::Play(q.jump(part(&which), place(number))));
}

#[when(regex = r"^the library no longer holds (.+)$")]
fn library_loses(world: &mut Calando, tracks: String) {
    let gone = paths(&tracks);
    let (_, list) = world.queue.list.clone().expect("a list was given");
    let held: Vec<PathBuf> = (list.iter().chain(&world.queue.queue.added))
        .filter(|p| !gone.contains(p))
        .cloned()
        .collect();
    let held: HashSet<&Path> = held.iter().map(PathBuf::as_path).collect();
    world.queue.queue.keep_only(&held);
}

#[then(regex = r"^the queue plays (\S+)$")]
fn queue_plays(world: &mut Calando, track: String) {
    assert_eq!(world.queue.queue.current(), Some(Path::new(&track)));
}

#[then(regex = r"^the queue plays (\S+) again$")]
fn plays_again(world: &mut Calando, track: String) {
    let track = PathBuf::from(track);
    assert_eq!(world.queue.queue.current(), Some(track.as_path()));
    assert_eq!(
        world.queue.before.as_ref(),
        Some(&track),
        "it was playing before"
    );
    let outcome = world.queue.outcome.as_ref().expect("an action");
    assert!(
        *outcome == Outcome::Restart || *outcome == Outcome::Play(Some(track)),
        "asked to play it again, got {outcome:?}"
    );
}

#[then(regex = r"^the queue still plays (\S+), without starting it again$")]
fn still_plays(world: &mut Calando, track: String) {
    assert_eq!(world.queue.queue.current(), Some(Path::new(&track)));
    assert_eq!(world.queue.outcome, Some(Outcome::Play(None)));
}

#[then(regex = r"^next up is (\S+)$")]
fn next_up_is(world: &mut Calando, track: String) {
    let want = (track != "nothing").then(|| PathBuf::from(&track));
    assert_eq!(world.queue.queue.next_up(), want.as_deref());
}

#[then("nothing is playing")]
fn nothing_playing(world: &mut Calando) {
    assert_eq!(world.queue.queue.current(), None);
}

fn next_in_queue_empty(world: &mut Calando) {
    assert_eq!(shown(&world.queue.queue.added), "");
}

#[then(regex = r"^next in queue is (.+)$")]
fn next_in_queue_is(world: &mut Calando, tracks: String) {
    if tracks == "empty" {
        return next_in_queue_empty(world);
    }
    assert_eq!(shown(&world.queue.queue.added), shown(&paths(&tracks)));
}

#[then(regex = r#"^next from "([^"]*)" is (.+)$"#)]
fn next_from_is(world: &mut Calando, name: String, tracks: String) {
    assert_eq!(world.queue.queue.from_name, name);
    assert_eq!(shown(world.queue.queue.upcoming()), shown(&paths(&tracks)));
}

// --- Through the core ---

fn send(world: &mut Calando, command: Command) {
    let core = world.core();
    core.queue_mark = core.queues_seen.len();
    core.handle.send(command);
}

/// Quoted titles: "Loud" and "Neon Rain".
fn titles(text: &str) -> Vec<String> {
    text.split('"')
        .skip(1)
        .step_by(2)
        .map(str::to_string)
        .collect()
}

#[given(regex = r"^I send Add to queue for (.+)$")]
#[when(regex = r"^I send Add to queue for (.+)$")]
fn send_add(world: &mut Calando, tracks: String) {
    let numbers = titles(&tracks)
        .iter()
        .map(|t| world.core().number(t))
        .collect();
    send(world, Command::AddToQueue(numbers));
}

#[when(regex = r#"^I send Move track (\d+) of "Next from" to place (\d+) of "Next in queue"$"#)]
fn send_move_to_queue(world: &mut Calando, number: usize, to: usize) {
    send(
        world,
        Command::MoveToQueue {
            from: place(number),
            to: place(to),
        },
    );
}

#[when("I send Clear queue")]
fn send_clear(world: &mut Calando) {
    send(world, Command::ClearQueue);
}

#[given(regex = r"^I send Repeat (Off|All|One)$")]
#[when(regex = r"^I send Repeat (Off|All|One)$")]
fn send_repeat(world: &mut Calando, mode: String) {
    send(world, Command::SetRepeat(repeat(&mode)));
}

#[when("I send Previous")]
fn send_previous(world: &mut Calando) {
    send(world, Command::Previous);
}

/// The first Queue changed view since the last queue command that `wanted` accepts, waiting
/// up to 2 s for it. `wanted` gets the titles of the tracks the view names by number.
fn queue_event(world: &mut Calando, what: &str, wanted: impl Fn(&Titled) -> bool) {
    let until = Instant::now() + Duration::from_secs(2);
    let core = world.core();
    let view = loop {
        // Titles come from the latest track list, which may arrive just before the queue.
        let tracks = core.tracks.clone();
        let found = core.queues_seen[core.queue_mark..]
            .iter()
            .find(|q| wanted(&Titled::of(q, &tracks)));
        if let Some(view) = found {
            break view.clone();
        }
        let left = until.saturating_duration_since(Instant::now());
        let queue = core.wait_for(left, |e| matches!(e, Event::QueueChanged(_)));
        if queue.is_none() {
            let seen: Vec<_> = (core.queues_seen.iter())
                .map(|q| Titled::of(q, &tracks))
                .collect();
            panic!("no Queue changed event with {what}; seen: {seen:#?}");
        }
    };
    world.queue.view = Some(view);
}

/// A Queue changed view with titles in place of track numbers.
#[derive(Debug)]
pub(crate) struct Titled {
    next_in_queue: Vec<String>,
    next_in_queue_places: Vec<usize>,
    next_from_name: String,
    next_from: Vec<String>,
    next_up: Option<String>,
    repeat: Repeat,
    shuffle: bool,
}

impl Titled {
    fn of(view: &QueueView, tracks: &[calando_core::Track]) -> Self {
        let titles = |numbers: &[usize]| {
            (numbers.iter())
                .map(|&n| tracks.get(n).map_or("?".to_string(), |t| t.title.clone()))
                .collect()
        };
        Self {
            next_in_queue: titles(&view.next_in_queue),
            next_in_queue_places: view.next_in_queue_places.clone(),
            next_from_name: view.next_from_name.clone(),
            next_from: titles(&view.next_from),
            next_up: view
                .next_up
                .map(|n| tracks.get(n).map_or("?".to_string(), |t| t.title.clone())),
            repeat: view.repeat,
            shuffle: view.shuffle,
        }
    }
}

#[then(regex = r"^a Queue changed event has next in queue (.+)$")]
fn event_next_in_queue(world: &mut Calando, tracks: String) {
    let want = if tracks == "empty" {
        Vec::new()
    } else {
        titles(&tracks)
    };
    queue_event(world, &format!("next in queue {want:?}"), |q| {
        q.next_in_queue == want
    });
}

#[then(regex = r#"^a Queue changed event has next from "([^"]*)" with (.+)$"#)]
fn event_next_from(world: &mut Calando, name: String, tracks: String) {
    let want = titles(&tracks);
    queue_event(world, &format!("next from {name:?} {want:?}"), |q| {
        q.next_from_name == name && q.next_from == want
    });
}

#[then(regex = r#"^a Queue changed event has next up (nothing|"[^"]*")$"#)]
fn event_next_up(world: &mut Calando, track: String) {
    let want = titles(&track).into_iter().next();
    queue_event(world, &format!("next up {want:?}"), |q| q.next_up == want);
}

#[then(regex = r"^a Queue changed event has repeat (Off|All|One)$")]
fn event_repeat(world: &mut Calando, mode: String) {
    let want = repeat(&mode);
    queue_event(world, &format!("repeat {mode}"), |q| q.repeat == want);
}

#[then(regex = r"^it has repeat (Off|All|One)$")]
fn it_has_repeat(world: &mut Calando, mode: String) {
    let view = world
        .queue
        .view
        .as_ref()
        .expect("a Queue changed event was matched");
    assert_eq!(view.repeat, repeat(&mode));
}

#[then("a Paused event follows")]
fn paused_follows(world: &mut Calando) {
    let event = world
        .core()
        .wait_for(Duration::from_secs(2), |e| *e == Event::Paused);
    assert_eq!(event, Some(Event::Paused));
}

#[then(regex = r"^a Queue changed event shows next in queue (.+) at places (.+)$")]
fn event_next_in_queue_places(world: &mut Calando, tracks: String, places: String) {
    let want = titles(&tracks);
    let places: Vec<usize> = (places.split([',', ' ']))
        .filter_map(|p| p.parse::<usize>().ok())
        .map(place)
        .collect();
    queue_event(
        world,
        &format!("next in queue {want:?} at {places:?}"),
        |q| q.next_in_queue == want && q.next_in_queue_places == places,
    );
}

#[when(regex = r#"^I send Remove for "(.+)" of "Next in queue", at the place that event gives$"#)]
fn send_remove_shown(world: &mut Calando, title: String) {
    let view = world.queue.view.clone().expect("a Queue changed event");
    let number = world.core().number(&title);
    let row = (view.next_in_queue.iter())
        .position(|&n| n == number)
        .expect("shown");
    let place = view.next_in_queue_places[row];
    send(
        world,
        Command::RemoveFromQueue(QueuePart::NextInQueue, place),
    );
}

#[given("the second music folder's read permission is removed")]
fn second_folder_unreadable(world: &mut Calando) {
    use std::os::unix::fs::PermissionsExt;
    let folder = world.home.path("~/More");
    std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o300)).expect("chmod");
}

#[given("the second music folder's read permission is given back")]
#[when("the second music folder's read permission is given back")]
fn second_folder_readable(world: &mut Calando) {
    use std::os::unix::fs::PermissionsExt;
    let folder = world.home.path("~/More");
    std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o755)).expect("chmod");
}

#[when("the music folder's read permission is given back")]
fn music_folder_readable(world: &mut Calando) {
    use std::os::unix::fs::PermissionsExt;
    let folder = world.music_folder.clone().expect("music folder set");
    std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o755)).expect("chmod");
}

// --- Shuffle ---

fn upcoming(world: &Calando) -> Vec<PathBuf> {
    world.queue.queue.upcoming().to_vec()
}

fn sorted(mut paths: Vec<PathBuf>) -> Vec<PathBuf> {
    paths.sort();
    paths
}

fn whole_list(world: &Calando) -> Vec<PathBuf> {
    world.queue.list.clone().expect("a list was given").1
}

#[given(regex = r#"^a list "([^"]*)" with 30 tracks$"#)]
fn a_long_list(world: &mut Calando, name: String) {
    let list = (1..=30).map(|n| PathBuf::from(format!("T{n}"))).collect();
    world.queue.list = Some((name, list));
}

#[given(regex = r"^I turn shuffle (on|off)$")]
#[when(regex = r"^I turn shuffle (on|off)(?: again)?$")]
fn turn_shuffle(world: &mut Calando, mode: String) {
    world.queue.from_before = upcoming(world);
    world.queue.queue.set_shuffle(mode == "on");
}

#[when("I play the whole list")]
fn play_whole(world: &mut Calando) {
    let (name, list) = world.queue.list.clone().expect("a list was given");
    world.queue.queue.start(name, list, None);
}

#[when(expr = "I play the whole list {int} times")]
fn play_whole_times(world: &mut Calando, times: usize) {
    for _ in 0..times {
        play_whole(world);
        let playing = world.queue.queue.current().expect("it plays").to_path_buf();
        world.queue.starts.push(playing);
    }
}

#[then("it did not start with the same track every time")]
fn started_anywhere(world: &mut Calando) {
    let starts: HashSet<_> = world.queue.starts.iter().collect();
    assert!(starts.len() > 1, "always started with {starts:?}");
}

#[then(regex = r"^the queue still plays (T\d+|X)$")]
fn still_plays_it(world: &mut Calando, track: String) {
    assert_eq!(world.queue.queue.current(), Some(Path::new(&track)));
}

#[then(regex = r"^next from holds T(\d+) to T(\d+), (in order|out of order)$")]
fn next_from_range(world: &mut Calando, first: usize, last: usize, order: String) {
    let want: Vec<_> = (first..=last)
        .map(|n| PathBuf::from(format!("T{n}")))
        .collect();
    let got = upcoming(world);
    assert_eq!(sorted(got.clone()), sorted(want.clone()));
    assert_eq!(got == want, order == "in order", "{got:?}");
}

#[then(regex = r"^next from holds every track but (\S+|the playing one), out of order$")]
fn next_from_others(world: &mut Calando, but: String) {
    let but = match but.as_str() {
        "the playing one" => world.queue.queue.current().expect("it plays").to_path_buf(),
        track => PathBuf::from(track),
    };
    let mut want = whole_list(world);
    want.retain(|p| *p != but);
    let got = upcoming(world);
    assert_eq!(sorted(got.clone()), sorted(want.clone()));
    assert_ne!(got, want);
}

#[then("next from is as it was")]
fn next_from_unchanged(world: &mut Calando) {
    assert_eq!(upcoming(world), world.queue.from_before);
}

/// Plays on to the end of the queue, or for one round of the list under repeat All.
#[when("every track has played to its end")]
fn all_played(world: &mut Calando) {
    let count = world.queue.queue.from.len();
    world.queue.played.clear();
    for _ in 0..count {
        let playing = world.queue.queue.current().expect("it plays").to_path_buf();
        world.queue.played.push(playing);
        world.queue.queue.advance(true);
    }
}

#[then("each of the 30 tracks played once")]
fn each_played_once(world: &mut Calando) {
    let played = sorted(world.queue.played.clone());
    assert_eq!(played, sorted(whole_list(world)));
}

#[then(regex = r"^(\S+) played (\d+) times$")]
fn played_times(world: &mut Calando, track: String, times: usize) {
    let played = &world.queue.played;
    let count = played.iter().filter(|p| **p == Path::new(&track)).count();
    assert_eq!(count, times, "{played:?}");
}

#[then("a new round of all 30 tracks starts, in another order")]
fn new_round(world: &mut Calando) {
    let round = world.queue.queue.from.clone();
    assert_eq!(world.queue.queue.at, Some(0));
    assert_eq!(sorted(round.clone()), sorted(whole_list(world)));
    assert_ne!(round, world.queue.played);
    assert_ne!(round, whole_list(world));
}

#[then(regex = r"^for (\d+) tracks?, next up is the track that then plays$")]
fn next_up_plays(world: &mut Calando, count: usize) {
    let queue = &mut world.queue.queue;
    for i in 0..count {
        let next = queue.next_up().map(Path::to_path_buf);
        assert!(next.is_some());
        assert_eq!(queue.peek(), next.as_deref());
        assert_eq!(queue.advance(i % 2 == 0), next);
    }
}

#[given(regex = r#"^I remove (T\d+) from "Next from"$"#)]
fn remove_named(world: &mut Calando, track: String) {
    let index = place_of(world, &track);
    assert!(world.queue.queue.remove(QueuePart::NextFrom, index));
}

#[given(regex = r#"^I move (T\d+) from "Next from" to "Next in queue"$"#)]
fn move_named(world: &mut Calando, track: String) {
    let index = place_of(world, &track);
    assert!(world.queue.queue.move_to_queue(index, 0));
}

fn place_of(world: &Calando, track: &str) -> usize {
    (world.queue.queue.upcoming().iter())
        .position(|p| p == Path::new(track))
        .expect("the track is in Next from")
}

#[given(regex = r"^I send Shuffle (on|off)$")]
#[when(regex = r"^I send Shuffle (on|off)$")]
fn send_shuffle(world: &mut Calando, mode: String) {
    send(world, Command::SetShuffle(mode == "on"));
}

#[then(regex = r"^a Queue changed event has shuffle (on|off)$")]
fn event_shuffle(world: &mut Calando, mode: String) {
    queue_event(world, &format!("shuffle {mode}"), |q| {
        q.shuffle == (mode == "on")
    });
}

#[then(regex = r"^it has shuffle (on|off)$")]
fn it_has_shuffle(world: &mut Calando, mode: String) {
    let view = world.queue.view.as_ref().expect("a view was matched");
    assert_eq!(view.shuffle, mode == "on");
}

#[given(regex = r#"^I jump to (T\d+) in "Next from"$"#)]
fn jump_named(world: &mut Calando, track: String) {
    let index = place_of(world, &track);
    world.queue.queue.jump(QueuePart::NextFrom, index);
}

#[given("I play on to the last track of the round")]
fn play_to_last(world: &mut Calando) {
    while !world.queue.queue.upcoming().is_empty() {
        world.queue.queue.advance(true);
    }
}

#[when(regex = r#"^\S+ and every track in "Next from" have played to their end$"#)]
fn rest_played(world: &mut Calando) {
    play_to_last(world);
    world.queue.played = world.queue.queue.from.clone();
    world.queue.queue.advance(true);
}

#[then("next from holds the tracks after the playing one in the list, in order")]
fn next_from_after_playing(world: &mut Calando) {
    let list = whole_list(world);
    let playing = world.queue.queue.current().expect("it plays");
    let at = list.iter().position(|p| p == playing).expect("in the list");
    assert_eq!(upcoming(world), list[at + 1..]);
}

#[then(regex = r"^next from holds every track but the playing one and (T\d+)$")]
fn next_from_without(world: &mut Calando, gone: String) {
    let playing = world.queue.queue.current().expect("it plays").to_path_buf();
    let mut want = whole_list(world);
    want.retain(|p| *p != playing && p != Path::new(&gone));
    assert_eq!(sorted(upcoming(world)), sorted(want));
}

#[then("for 100 rounds, no track plays twice in a row and each round holds A, B, C")]
fn rounds_differ(world: &mut Calando) {
    let mut last = None;
    for _ in 0..100 {
        all_played(world);
        let played = &world.queue.played;
        assert_eq!(sorted(played.clone()), paths("A, B, C"));
        assert_ne!(played.first(), last.as_ref());
        last = played.last().cloned();
    }
}

#[when(expr = "I play the whole album {string} by {string} {int} times")]
fn play_whole_album(world: &mut Calando, title: String, artist: String, times: usize) {
    let album = world.album_named(&title, Some(&artist));
    for _ in 0..times {
        send(
            world,
            Command::PlayList {
                name: album.title.clone(),
                tracks: album.tracks.clone(),
                start: None,
            },
        );
        let rest = album.tracks.len() - 1;
        queue_event(world, "a new start", |q| q.next_from.len() == rest);
        let view = world.queue.view.clone().expect("matched");
        let playing = view.playing.expect("it plays");
        let path = world.core().tracks[playing].path.clone();
        world.queue.starts.push(path);
    }
}

#[when("I note the tracks coming next")]
fn note_next(world: &mut Calando) {
    queue_event(world, "tracks to come", |q| q.next_from.len() > 10);
    world.queue.from_before = shown_next(world);
}

#[then("a Queue changed event has the noted tracks next, in the same order")]
fn noted_next(world: &mut Calando) {
    queue_event(world, "tracks to come", |q| q.next_from.len() > 10);
    // With a sound output the track plays, so the queue may have moved on by a track or two.
    let (now, noted) = (shown_next(world), &world.queue.from_before);
    assert!(
        noted.ends_with(&now) && noted.len() - now.len() <= 2,
        "{now:?}\nnoted: {noted:?}"
    );
}

fn shown_next(world: &mut Calando) -> Vec<PathBuf> {
    let view = world.queue.view.clone().expect("matched");
    let tracks = &world.core().tracks;
    let paths = view.next_from.iter().map(|&n| tracks[n].path.clone());
    paths.collect()
}

#[then(expr = "for the next {int} tracks, the track that was next up starts within {int} s")]
fn next_up_starts(world: &mut Calando, count: usize, secs: u64) {
    let core = world.core();
    let first = core.wait_for(Duration::from_secs(2), |e| {
        matches!(e, Event::TrackChanged(_))
    });
    assert!(first.is_some(), "the first track starts");
    for _ in 0..count {
        core.wait_for(Duration::from_secs(1), |e| {
            matches!(e, Event::QueueChanged(_))
        });
        let next = core.queues_seen.last().and_then(|q| q.next_up);
        assert!(next.is_some());
        let started = core.wait_for(Duration::from_secs(secs), |e| {
            matches!(e, Event::TrackChanged(_))
        });
        assert_eq!(started, next.map(Event::TrackChanged));
    }
}

#[then(expr = "within {int} s {string} has started {int} times and playback has not stopped")]
fn started_times(world: &mut Calando, secs: u64, title: String, times: usize) {
    let core = world.core();
    let number = core.number(&title);
    let until = Instant::now() + Duration::from_secs(secs);
    for n in 1..=times {
        let left = until.saturating_duration_since(Instant::now());
        let event = core.wait_for(left, |e| {
            *e == Event::TrackChanged(number) || *e == Event::Stopped
        });
        assert_eq!(event, Some(Event::TrackChanged(number)), "start {n}");
    }
}

#[then(expr = "within {int} s an error event says {string} after the skipped files")]
fn stopped_after_skips(world: &mut Calando, secs: u64, message: String) {
    let event = world.core().wait_for(
        Duration::from_secs(secs),
        |e| matches!(e, Event::Error(m) if *m == message),
    );
    assert!(event.is_some());
}

#[then("a Queue changed event has the rest of the library next, in its own order")]
fn rest_of_library(world: &mut Calando) {
    queue_event(world, "shuffle off", |q| !q.shuffle);
    let view = world.queue.view.clone().expect("matched");
    let playing = view.playing.expect("a playing track");
    let rest: Vec<usize> = (playing + 1..world.core().tracks.len()).collect();
    assert_eq!(view.next_from, rest);
}

#[then(expr = "nothing starts within {int} s")]
fn nothing_starts(world: &mut Calando, secs: u64) {
    let started = world.core().wait_for(Duration::from_secs(secs), |e| {
        matches!(e, Event::TrackChanged(_) | Event::Playing)
    });
    assert_eq!(started, None);
}

fn play_album(world: &mut Calando, title: &str, start: Start) {
    let album = world.album_named(title, None);
    send(
        world,
        Command::PlayAlbum {
            name: album.title,
            tracks: album.tracks,
            start,
        },
    );
}

#[when(regex = r#"^I play the album "([^"]*)"$"#)]
fn play_the_album(world: &mut Calando, title: String) {
    play_album(world, &title, Start::Whole);
}

#[given(regex = r#"^I play the album "([^"]*)" from track (\d+)$"#)]
#[when(regex = r#"^I play the album "([^"]*)" from track (\d+)$"#)]
fn play_the_album_from(world: &mut Calando, title: String, track: usize) {
    play_album(world, &title, Start::At(track - 1));
    let album = world.album_named(&title, None);
    queue_event(world, "that track plays", |q| {
        q.next_from_name == title && q.next_from.len() == album.tracks.len() - track
    });
}

#[when(regex = r#"^I shuffle the album "([^"]*)"$"#)]
fn shuffle_the_album(world: &mut Calando, title: String) {
    play_album(world, &title, Start::Shuffled);
}

#[when("I play the last track of the track list")]
fn play_last(world: &mut Calando) {
    let last = world.core().tracks.len() - 1;
    send(world, Command::Play(last));
}

#[then(regex = r"^it has next in queue (.+) and shuffle (on|off)$")]
fn it_has_queue_and_shuffle(world: &mut Calando, tracks: String, shuffle: String) {
    let want = match tracks.as_str() {
        "empty" => Vec::new(),
        tracks => titles(tracks),
    };
    let view = world.queue.view.clone().expect("matched");
    let shown = Titled::of(&view, &world.core().tracks);
    assert_eq!(shown.next_in_queue, want);
    assert_eq!(shown.shuffle, shuffle == "on");
}

#[then(regex = r#"^a Queue changed event has (\d+) tracks next from "([^"]*)"$"#)]
fn event_count_from(world: &mut Calando, count: usize, name: String) {
    queue_event(world, &format!("{count} next from {name:?}"), |q| {
        q.next_from_name == name && q.next_from.len() == count
    });
}

#[then("a Queue changed event has a track of another album next up")]
fn event_other_album(world: &mut Calando) {
    queue_event(world, "a track next up after the last", |q| {
        q.next_from.is_empty() && q.next_in_queue.is_empty() && q.next_up.is_some()
    });
    let view = world.queue.view.clone().expect("matched");
    let playing = view.playing.expect("a playing track");
    let next = view.next_up.expect("matched");
    let tracks = &world.core().tracks;
    assert_ne!(tracks[next].album, tracks[playing].album);
}

#[then("that track plays and the rest of the library follows from \"All tracks\", shuffled")]
fn library_follows(world: &mut Calando) {
    let named = world.queue.view.clone().expect("matched").next_up;
    queue_event(world, "the library", |q| q.next_from_name == "All tracks");
    let view = world.queue.view.clone().expect("matched");
    assert_eq!(view.playing, named);
    assert!(view.shuffle);
    let in_order: Vec<usize> = (0..world.core().tracks.len())
        .filter(|n| Some(*n) != view.playing)
        .collect();
    assert_ne!(view.next_from, in_order);
    let mut all = view.next_from.clone();
    all.sort();
    assert_eq!(all, in_order);
}
