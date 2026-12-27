use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use calando_core::control::{Command, Event, QueuePart, QueueView, Repeat};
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
