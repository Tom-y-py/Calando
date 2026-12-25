//! Plays one file through the core's player until it ends. Used by tools/audio-check.py.
//!
//!     cargo run --release --example play -- FILE [--seek SECONDS]

use std::path::PathBuf;
use std::sync::mpsc;
use std::time::Duration;

use calando_core::player::{Player, PlayerEvent};

fn main() {
    let mut args = std::env::args().skip(1);
    let mut file = None;
    let mut seek = None;
    while let Some(arg) = args.next() {
        if arg == "--seek" {
            let value = args.next().and_then(|v| v.parse::<f64>().ok());
            seek = Some(Duration::from_secs_f64(
                value.expect("--seek needs a number of seconds"),
            ));
        } else {
            file = Some(PathBuf::from(arg));
        }
    }
    let file = file.expect("usage: play FILE [--seek SECONDS]");

    let (sender, events) = mpsc::channel();
    let mut player = Player::new(move |_, event| {
        let _ = sender.send(event);
    });
    player.play(&file);
    for event in events {
        println!("{event:?}");
        match event {
            PlayerEvent::Started => {
                if let Some(position) = seek.take() {
                    player.seek(position);
                }
            }
            PlayerEvent::Finished => return,
            PlayerEvent::Error(_) => std::process::exit(1),
            PlayerEvent::Position(_) => {}
        }
    }
}
