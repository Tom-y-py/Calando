use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant};

use calando_core::player::{FileProblem, Player, PlayerEvent};
use cucumber::{given, then, when};

use crate::world::*;

pub(crate) struct Playback {
    sound: PathBuf,
    next: Option<PathBuf>,
    player: Player,
    events: Receiver<PlayerEvent>,
    started: Option<Instant>,
    paused_at: Option<Duration>,
    seeked: Option<Instant>,
}

impl std::fmt::Debug for Playback {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Playback")
            .field("sound", &self.sound)
            .finish()
    }
}

impl Playback {
    fn new(sound: PathBuf) -> Self {
        let (sender, events) = mpsc::channel();
        Self {
            sound,
            next: None,
            player: Player::new(move |_, event| {
                let _ = sender.send(event);
            }),
            events,
            started: None,
            paused_at: None,
            seeked: None,
        }
    }

    /// Waits for the first event `wanted` accepts; the events before it are dropped.
    fn wait_for(
        &self,
        timeout: Duration,
        wanted: impl Fn(&PlayerEvent) -> bool,
    ) -> Option<PlayerEvent> {
        let until = Instant::now() + timeout;
        while let Some(left) = until.checked_duration_since(Instant::now()) {
            match self.events.recv_timeout(left) {
                Ok(event) if wanted(&event) => return Some(event),
                Ok(_) => {}
                Err(_) => return None,
            }
        }
        None
    }

    fn play_until_started(&mut self) {
        self.player.play(&self.sound);
        let event = self.wait_for(Duration::from_secs(2), |e| {
            matches!(e, PlayerEvent::Started | PlayerEvent::Error(_))
        });
        assert_eq!(event, Some(PlayerEvent::Started));
        self.started = Some(Instant::now());
    }

    fn position(&self) -> Duration {
        self.player.position().expect("a file is playing")
    }
}

impl Calando {
    fn playback(&mut self) -> &mut Playback {
        self.playback.as_mut().expect("a sound was chosen")
    }
}

pub(crate) fn seconds(minutes: u64, seconds: u64) -> Duration {
    Duration::from_secs(minutes * 60 + seconds)
}

fn assert_near(got: Duration, want: f64, tolerance: f64) {
    let got = got.as_secs_f64();
    assert!(
        (got - want).abs() <= tolerance,
        "position {got:.3} s, wanted {want} s ± {tolerance} s"
    );
}

#[given(expr = "the test sound {string}")]
fn test_sound(world: &mut Calando, file: String) {
    world.playback = Some(Playback::new(sound_path(&file)));
}

pub(crate) fn sound_path(file: &str) -> PathBuf {
    let path = PathBuf::from(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../test-data/sounds"
    ))
    .join(file);
    assert!(
        path.is_file(),
        "{} is missing: run python3 tools/make-test-sounds.py",
        path.display()
    );
    path
}

#[given(expr = "{string} is next")]
fn next_sound(world: &mut Calando, file: String) {
    world.playback().next = Some(sound_path(&file));
}

#[then(expr = "it goes on to the next file within {int} s, without \"finished\"")]
fn goes_on(world: &mut Calando, secs: u64) {
    let playback = world.playback();
    let next = playback.next.clone().expect("a next file was given");
    let event = playback.wait_for(Duration::from_secs(secs), |e| {
        matches!(
            e,
            PlayerEvent::Advanced(_) | PlayerEvent::Finished | PlayerEvent::Error(_)
        )
    });
    assert_eq!(event, Some(PlayerEvent::Advanced(next)));
    playback.seeked = Some(Instant::now());
}

#[given(expr = "{string} from the messy library")]
fn messy_file(world: &mut Calando, file: String) {
    let path = PathBuf::from(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../test-data/messy"
    ))
    .join(file);
    assert!(
        path.is_file(),
        "{} is missing: run python3 tools/make-test-library.py --messy",
        path.display()
    );
    world.playback = Some(Playback::new(path));
}

#[when("I play it")]
fn play_it(world: &mut Calando) {
    let playback = world.playback();
    playback.started = Some(Instant::now());
    let sound = playback.sound.clone();
    playback.player.play(&sound);
    let next = playback.next.clone();
    playback.player.set_next(next);
}

#[given(expr = "it has played for {int} s")]
fn has_played(world: &mut Calando, secs: u64) {
    world.playback().play_until_started();
    std::thread::sleep(Duration::from_secs(secs));
}

#[then(expr = "sound starts within {float} s")]
fn sound_starts(world: &mut Calando, limit: f64) {
    let playback = world.playback();
    let asked = playback.started.expect("play was asked");
    let event = playback.wait_for(Duration::from_secs(2), |e| {
        matches!(e, PlayerEvent::Started | PlayerEvent::Error(_))
    });
    assert_eq!(event, Some(PlayerEvent::Started));
    let took = asked.elapsed().as_secs_f64();
    assert!(took <= limit, "sound started after {took:.3} s");
    playback.started = Some(Instant::now());
}

#[then(expr = "after {int} s the position is between {float} and {float} s")]
fn position_after(world: &mut Calando, secs: u64, low: f64, high: f64) {
    let playback = world.playback();
    let started = playback.started.expect("sound started");
    std::thread::sleep(
        (started + Duration::from_secs(secs)).saturating_duration_since(Instant::now()),
    );
    let got = playback.position().as_secs_f64();
    assert!((low..=high).contains(&got), "position {got:.3} s");
}

#[when("I pause")]
fn pause(world: &mut Calando) {
    let playback = world.playback();
    playback.player.pause();
    // The output may finish the block it is playing.
    std::thread::sleep(Duration::from_millis(100));
    playback.paused_at = Some(playback.position());
}

#[when("I resume")]
fn resume(world: &mut Calando) {
    world.playback().player.resume();
}

#[when(expr = "I wait {int} s")]
fn wait(_world: &mut Calando, secs: u64) {
    std::thread::sleep(Duration::from_secs(secs));
}

#[then("the position has not moved")]
fn not_moved(world: &mut Calando) {
    let playback = world.playback();
    assert_eq!(Some(playback.position()), playback.paused_at);
}

#[then(expr = "the position is about {int} s past where it was paused")]
fn past_paused(world: &mut Calando, secs: u64) {
    let playback = world.playback();
    let paused_at = playback.paused_at.expect("was paused").as_secs_f64();
    assert_near(playback.position(), paused_at + secs as f64, 0.2);
}

#[when(expr = "I seek to {int}:{int}")]
fn seek_to(world: &mut Calando, minutes: u64, secs: u64) {
    let playback = world.playback();
    playback.seeked = Some(Instant::now());
    playback.player.seek(seconds(minutes, secs));
}

#[then(expr = "the position is within {float} s of {int}:{int}")]
fn position_near(world: &mut Calando, tolerance: f64, minutes: u64, secs: u64) {
    let playback = world.playback();
    let target = seconds(minutes, secs);
    let seeked = playback.seeked.expect("seek was asked");
    // The seek is done on the decoding thread; watch for the jump, then read at once.
    let far = target.saturating_sub(Duration::from_secs(5));
    while playback.position() < far {
        assert!(
            seeked.elapsed() < Duration::from_secs(1),
            "the seek did not happen within 1 s"
        );
        std::thread::sleep(Duration::from_millis(2));
    }
    assert_near(playback.position(), target.as_secs_f64(), tolerance);
}

#[when("I stop")]
fn stop(world: &mut Calando) {
    let playback = world.playback();
    playback.player.stop();
    // stop() returns once the player's threads have ended, so what is queued now came before it.
    while playback.events.try_recv().is_ok() {}
}

#[then("no more position updates arrive")]
fn no_more_positions(world: &mut Calando) {
    let playback = world.playback();
    let late = playback.wait_for(Duration::from_secs(1), |e| {
        matches!(e, PlayerEvent::Position(_))
    });
    assert_eq!(late, None);
    assert_eq!(playback.player.position(), None);
}

#[then(expr = "\"finished\" arrives within {int} s")]
fn finished_within(world: &mut Calando, secs: u64) {
    let playback = world.playback();
    let event = playback.wait_for(Duration::from_secs(secs), |e| {
        matches!(e, PlayerEvent::Finished | PlayerEvent::Error(_))
    });
    assert_eq!(event, Some(PlayerEvent::Finished));
}

#[then("an error names the file, and \"finished\" follows without sound")]
fn error_names_file(world: &mut Calando) {
    let playback = world.playback();
    let event = playback.wait_for(Duration::from_secs(1), |e| {
        matches!(
            e,
            PlayerEvent::Started | PlayerEvent::Unplayable { .. } | PlayerEvent::Error(_)
        )
    });
    let wanted = PlayerEvent::Unplayable {
        path: playback.sound.clone(),
        problem: FileProblem::Unreadable,
    };
    assert_eq!(event, Some(wanted));
    let event = playback.wait_for(Duration::from_secs(1), |e| {
        matches!(
            e,
            PlayerEvent::Started | PlayerEvent::Finished | PlayerEvent::Error(_)
        )
    });
    assert_eq!(event, Some(PlayerEvent::Finished));
    let started = playback.wait_for(Duration::from_millis(500), |e| *e == PlayerEvent::Started);
    assert_eq!(started, None);
}

#[given(expr = "the first half of the test sound {string}")]
fn first_half(world: &mut Calando, file: String) {
    let bytes = std::fs::read(sound_path(&file)).expect("read test sound");
    let half = world.home.0.join("first-half.flac");
    std::fs::write(&half, &bytes[..bytes.len() / 2]).expect("write half");
    world.playback = Some(Playback::new(half));
}

#[then(expr = "within {int} s an error says the rest of the file is damaged")]
fn rest_damaged(world: &mut Calando, secs: u64) {
    let playback = world.playback();
    let event = playback.wait_for(Duration::from_secs(secs), |e| {
        matches!(
            e,
            PlayerEvent::Unplayable { .. } | PlayerEvent::Error(_) | PlayerEvent::Finished
        )
    });
    let wanted = PlayerEvent::Unplayable {
        path: playback.sound.clone(),
        problem: FileProblem::Damaged,
    };
    assert_eq!(event, Some(wanted));
}

#[then(expr = "\"finished\" arrives {float} to {float} s after the sound started")]
fn finished_after_start(world: &mut Calando, low: f64, high: f64) {
    let playback = world.playback();
    let started = playback.started.expect("sound started");
    let event = playback.wait_for(Duration::from_secs_f64(high + 1.0), |e| {
        matches!(e, PlayerEvent::Finished | PlayerEvent::Error(_))
    });
    assert_eq!(event, Some(PlayerEvent::Finished));
    let took = started.elapsed().as_secs_f64();
    assert!(
        (low..=high).contains(&took),
        "finished {took:.3} s after the sound started"
    );
}
