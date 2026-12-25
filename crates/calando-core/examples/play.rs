//! Plays files one after the other through the core's player, without gaps, until the last
//! ends or `--for` seconds have passed. Used by tools/audio-check.py.
//!
//!     cargo run --release --example play -- FILE... [--seek SECONDS] [--for SECONDS]

use std::path::PathBuf;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::{Duration, Instant};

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
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--seek" => seek = Some(seconds(args.next(), "--seek")),
            "--for" => until = Some(Instant::now() + seconds(args.next(), "--for")),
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
    player.play(&files[0]);
    player.set_next(files.get(1).cloned());
    loop {
        let left = until.map_or(Duration::MAX, |u| {
            u.saturating_duration_since(Instant::now())
        });
        let event = match events.recv_timeout(left) {
            Ok(event) => event,
            Err(RecvTimeoutError::Timeout) => return,
            Err(RecvTimeoutError::Disconnected) => std::process::exit(1),
        };
        println!("{event:?}");
        match event {
            PlayerEvent::Started => {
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
            PlayerEvent::Position(_) => {}
        }
    }
}
