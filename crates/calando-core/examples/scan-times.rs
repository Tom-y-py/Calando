//! Times a full scan, startup with the library already stored, and a rescan with nothing
//! changed, through the same commands the window uses. For docs/measurements.md.
//!
//! cargo run --release -p calando-core --example scan-times -- <music folder>

use std::path::PathBuf;
use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};

use calando_core::config::Config;
use calando_core::control::{self, Command, Event};

fn main() {
    let folder = PathBuf::from(std::env::args().nth(1).expect("a music folder"));
    let data = std::env::temp_dir().join(format!("calando-scan-times-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&data);
    let database = data.join("library.db");
    let config = || Config {
        music_folders: vec![folder.clone()],
        ..Config::default()
    };

    let started = Instant::now();
    let (core, events) = control::start(config(), database.clone(), data.join("art"));
    core.send(Command::Scan);
    let tracks = finished(&events);
    println!(
        "full scan: {tracks} tracks in {:.2} s",
        started.elapsed().as_secs_f64()
    );
    drop(core);

    let started = Instant::now();
    let (core, events) = control::start(config(), database.clone(), data.join("art"));
    let listed = loop {
        match events
            .recv_timeout(Duration::from_secs(60))
            .expect("an event")
        {
            Event::TrackListChanged(list) => break list.len(),
            Event::Error(e) => panic!("{e}"),
            _ => {}
        }
    };
    println!(
        "startup: {listed} tracks listed in {:.3} s",
        started.elapsed().as_secs_f64()
    );
    // A library with no problems sends no Problems changed event.
    let problems = loop {
        match events.recv_timeout(Duration::from_secs(5)) {
            Ok(Event::ProblemsChanged(list)) => break list.len(),
            Ok(Event::Error(e)) => panic!("{e}"),
            Ok(_) => {}
            Err(_) => break 0,
        }
    };
    if problems > 0 {
        println!(
            "startup: {problems} problems listed in {:.3} s",
            started.elapsed().as_secs_f64()
        );
    } else {
        println!("startup: no problems");
    }

    let started = Instant::now();
    core.send(Command::Scan);
    let tracks = finished(&events);
    println!(
        "rescan, nothing changed: {tracks} tracks in {:.2} s",
        started.elapsed().as_secs_f64()
    );
    drop(core);
    let _ = std::fs::remove_dir_all(&data);
}

fn finished(events: &Receiver<Event>) -> usize {
    loop {
        match events
            .recv_timeout(Duration::from_secs(600))
            .expect("an event")
        {
            Event::ScanFinished { tracks, .. } => return tracks,
            Event::Error(e) => panic!("{e}"),
            _ => {}
        }
    }
}
