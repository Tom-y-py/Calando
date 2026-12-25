use std::time::{Duration, Instant};

use calando_core::control::{Command, Event};
use cucumber::{given, then, when};

use crate::world::*;

/// Sends a command once the core's first Volume changed event is in, so the events after
/// the mark answer this command and not the start.
fn send(world: &mut Calando, command: Command) {
    let core = world.core();
    if core.volumes_seen.is_empty() {
        let first = core.wait_for(Duration::from_secs(2), |e| {
            matches!(e, Event::VolumeChanged { .. })
        });
        assert!(first.is_some(), "no Volume changed event at the start");
    }
    core.volume_mark = core.volumes_seen.len();
    core.handle.send(command);
}

#[given(expr = "I send Set volume {int}")]
#[when(expr = "I send Set volume {int}")]
fn set_volume(world: &mut Calando, percent: u8) {
    send(world, Command::SetVolume(percent));
}

#[given(regex = r"^I send Mute (on|off)$")]
#[when(regex = r"^I send Mute (on|off)$")]
fn mute(world: &mut Calando, state: String) {
    send(world, Command::SetMute(state == "on"));
}

#[then(regex = r"^a Volume changed event says (\d+)%, (muted|not muted)$")]
fn volume_event(world: &mut Calando, percent: u8, state: String) {
    let want = (percent, state == "muted");
    let core = world.core();
    let until = Instant::now() + Duration::from_secs(2);
    while !core.volumes_seen[core.volume_mark..].contains(&want) {
        let left = until.saturating_duration_since(Instant::now());
        let event = core.wait_for(left, |e| matches!(e, Event::VolumeChanged { .. }));
        assert!(
            event.is_some(),
            "no Volume changed event with {want:?} after the last command; seen: {:?}",
            &core.volumes_seen[core.volume_mark..]
        );
    }
}
