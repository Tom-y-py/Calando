use std::process::Command as Process;
use std::time::Duration;

use calando_core::control::{Command, Event};
use cucumber::gherkin::Step;
use cucumber::{given, then, when};

use crate::playback::sound_path;
use crate::world::*;

#[given(expr = "the files of {string}, {string} and {string} are deleted")]
fn delete_three(world: &mut Calando, a: String, b: String, c: String) {
    let core = world.core();
    for title in [a, b, c] {
        let path = core.tracks[core.number(&title)].path.clone();
        std::fs::remove_file(path).expect("delete track file");
    }
}

#[given(expr = "the file of {string} is replaced with text")]
fn replace_with_text(world: &mut Calando, title: String) {
    let core = world.core();
    let path = &core.tracks[core.number(&title)].path;
    std::fs::write(path, "not audio any more\n".repeat(200)).expect("write text");
}

#[given(expr = "the file of {string} is replaced with the first half of the test sound {string}")]
fn replace_with_half(world: &mut Calando, title: String, sound: String) {
    let bytes = std::fs::read(sound_path(&sound)).expect("read test sound");
    let core = world.core();
    let path = &core.tracks[core.number(&title)].path;
    std::fs::write(path, &bytes[..bytes.len() / 2]).expect("write half");
}

/// The first error event within the time must be this one: a wrong error before it fails.
#[then(expr = "within {int} s the next error event says {string}")]
fn next_error_within(world: &mut Calando, secs: u64, message: String) {
    let event = world
        .core()
        .wait_for(Duration::from_secs(secs), |e| matches!(e, Event::Error(_)));
    assert_eq!(event, Some(Event::Error(message)));
}

#[then(expr = "the next error event says {string}")]
fn next_error(world: &mut Calando, message: String) {
    next_error_within(world, 1, message);
}

#[then(expr = "within {int} s these error events arrive in order:")]
fn errors_in_order(world: &mut Calando, secs: u64, step: &Step) {
    let wanted: Vec<String> = step
        .table
        .as_ref()
        .expect("a table")
        .rows
        .iter()
        .map(|row| row[0].clone())
        .collect();
    let core = world.core();
    let until = std::time::Instant::now() + Duration::from_secs(secs);
    let mut got = Vec::new();
    while got.len() < wanted.len() {
        let left = until.saturating_duration_since(std::time::Instant::now());
        match core.wait_for(left, |e| matches!(e, Event::Error(_))) {
            Some(Event::Error(message)) => got.push(message),
            _ => break,
        }
    }
    assert_eq!(got, wanted);
}

#[then("no Playing event has arrived")]
fn never_playing(world: &mut Calando) {
    let core = world.core();
    let late = core.wait_for(Duration::from_millis(500), |e| *e == Event::Playing);
    assert_eq!(late, None);
    assert!(
        !core.seen.contains(&Event::Playing),
        "events: {:?}",
        core.seen
    );
}

#[then(expr = "no error event arrives within {int} s")]
fn no_error(world: &mut Calando, secs: u64) {
    let event = world
        .core()
        .wait_for(Duration::from_secs(secs), |e| matches!(e, Event::Error(_)));
    assert_eq!(event, None);
}

#[then(expr = "no error or Paused event arrives within {int} s")]
fn no_error_or_paused(world: &mut Calando, secs: u64) {
    let event = world.core().wait_for(Duration::from_secs(secs), |e| {
        matches!(e, Event::Error(_) | Event::Paused)
    });
    assert_eq!(event, None);
}

#[then(expr = "within {int} s a Paused event arrives")]
fn paused_within(world: &mut Calando, secs: u64) {
    let event = world
        .core()
        .wait_for(Duration::from_secs(secs), |e| *e == Event::Paused);
    assert_eq!(event, Some(Event::Paused));
}

#[then(expr = "within {int} s a Playing event arrives")]
fn playing_within(world: &mut Calando, secs: u64) {
    let event = world
        .core()
        .wait_for(Duration::from_secs(secs), |e| *e == Event::Playing);
    assert_eq!(event, Some(Event::Playing));
}

#[then(expr = "no Playing event arrives within {int} s")]
fn no_playing(world: &mut Calando, secs: u64) {
    let event = world
        .core()
        .wait_for(Duration::from_secs(secs), |e| *e == Event::Playing);
    assert_eq!(event, None);
}

/// Unlike "a position event says between", only the first position counts, so a position
/// still climbing cannot pass by crossing the range later.
#[then(expr = "within {int} s the first position event says between {float} and {float} s")]
fn first_position_between(world: &mut Calando, secs: u64, low: f64, high: f64) {
    let event = world.core().wait_for(Duration::from_secs(secs), |e| {
        matches!(e, Event::Position(_))
    });
    match event {
        Some(Event::Position(p)) => assert!(
            (low..=high).contains(&p.as_secs_f64()),
            "first position {:.3} s, wanted {low} to {high} s",
            p.as_secs_f64()
        ),
        other => panic!("no position event: {other:?}"),
    }
}

#[when("the audio output disappears")]
fn output_disappears(world: &mut Calando) {
    world.core().handle.send(Command::PretendOutput(false));
}

#[when("an audio output comes back")]
fn output_comes_back(world: &mut Calando) {
    world.core().handle.send(Command::PretendOutput(true));
}

/// Uses the two silent outputs tools/audio-check.py makes; the first is the default.
#[when("the default output switches to the second test output and back")]
fn switch_output(_world: &mut Calando) {
    for sink in ["calando_test_b", "calando_test_a"] {
        let done = Process::new("pactl")
            .args(["set-default-sink", sink])
            .status()
            .expect("run pactl");
        assert!(done.success(), "pactl set-default-sink {sink} failed");
        // PipeWire moves the stream shortly after.
        std::thread::sleep(Duration::from_millis(500));
    }
}
