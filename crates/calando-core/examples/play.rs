//! Plays files one after the other through the core's player, without gaps, until the last
//! ends or `--for` seconds have passed. Used by tools/audio-check.py.
//!
//!     cargo run --release --example play -- FILE... [--seek SECONDS] [--for SECONDS]
//!         [--levelling off|track|album] [--volume PERCENT] [--mute-until SECONDS]
//!
//! Levelling is off unless asked for; `--mute-until` plays muted from the start until then.

use std::path::PathBuf;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::{Duration, Instant};

use calando_core::config::Levelling;
use calando_core::gain;
use calando_core::player::{Player, PlayerEvent};

fn seconds(value: Option<String>, flag: &str) -> Duration {
    let value = value.and_then(|v| v.parse::<f64>().ok());
    Duration::from_secs_f64(value.unwrap_or_else(|| panic!("{flag} needs a number of seconds")))
}

fn main() {
    let mut args = std::env::args().skip(1);
    let mut files = Vec::new();
    let mut seek = None;
    let mut until = None;
    let mut levelling = Levelling::Off;
    let mut volume = 100;
    let mut mute_for = None;
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--seek" => seek = Some(seconds(args.next(), "--seek")),
            "--for" => until = Some(Instant::now() + seconds(args.next(), "--for")),
            "--levelling" => {
                levelling = match args.next().as_deref() {
                    Some("off") => Levelling::Off,
                    Some("track") => Levelling::Track,
                    Some("album") => Levelling::Album,
                    other => panic!("--levelling needs off, track or album, not {other:?}"),
                }
            }
            "--volume" => {
                volume = args
                    .next()
                    .and_then(|v| v.parse().ok())
                    .expect("--volume needs a percent")
            }
            "--mute-until" => mute_for = Some(seconds(args.next(), "--mute-until")),
            _ => files.push(PathBuf::from(arg)),
        }
    }
    assert!(
        !files.is_empty(),
        "usage: play FILE... [--seek SECONDS] [--for SECONDS]"
    );

    let (sender, events) = mpsc::channel();
    let mut player = Player::new(move |_, event| {
        let _ = sender.send(event);
    });
    let mut playing = 0;
    player.set_levelling(levelling);
    let unmuted = gain::volume(volume);
    player.set_volume(if mute_for.is_some() { 0.0 } else { unmuted });
    let mut unmute_at = None;
    player.play(&files[0]);
    player.set_next(files.get(1).cloned());
    loop {
        let wake = match (until, unmute_at) {
            (Some(u), Some(m)) => Some(std::cmp::min(u, m)),
            (u, m) => u.or(m),
        };
        let left = wake.map_or(Duration::MAX, |w: Instant| {
            w.saturating_duration_since(Instant::now())
        });
        let event = match events.recv_timeout(left) {
            Ok(event) => event,
            Err(RecvTimeoutError::Timeout) if unmute_at.is_some_and(|m| m <= Instant::now()) => {
                unmute_at = None;
                player.set_volume(unmuted);
                continue;
            }
            Err(RecvTimeoutError::Timeout) => return,
            Err(RecvTimeoutError::Disconnected) => std::process::exit(1),
        };
        println!("{event:?}");
        match event {
            PlayerEvent::Started => {
                if let Some(muted) = mute_for.take() {
                    unmute_at = Some(Instant::now() + muted);
                }
                if let Some(position) = seek.take() {
                    player.seek(position);
                }
            }
            PlayerEvent::Advanced(_) => {
                playing += 1;
                player.set_next(files.get(playing + 1).cloned());
            }
            PlayerEvent::Finished => return,
            PlayerEvent::Error(_) => std::process::exit(1),
            PlayerEvent::Position(_)
            | PlayerEvent::Heard(_)
            | PlayerEvent::Unplayable { .. }
            | PlayerEvent::OutputLost
            | PlayerEvent::OutputBack => {}
        }
    }
}
