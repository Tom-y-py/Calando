//! Times building the search index and searching it, with the track list a scan of the
//! given folder gives. For docs/measurements.md.
//!
//! cargo run --release -p calando-core --example search-times -- <music folder>

use std::path::PathBuf;
use std::time::{Duration, Instant};

use calando_core::config::Config;
use calando_core::control::{self, Command, Event, SearchIndex};

fn main() {
    let folder = PathBuf::from(std::env::args().nth(1).expect("a music folder"));
    let data = std::env::temp_dir().join(format!("calando-search-times-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&data);
    let config = Config {
        music_folders: vec![folder],
        ..Config::default()
    };
    let (core, events) = control::start(config, data.join("library.db"), data.join("art"));
    core.send(Command::Scan);
    let mut tracks = None;
    loop {
        match events
            .recv_timeout(Duration::from_secs(120))
            .expect("an event")
        {
            Event::TrackListChanged(list) => tracks = Some(list),
            Event::ScanFinished { .. } => break,
            Event::Error(e) => panic!("{e}"),
            _ => {}
        }
    }
    drop(core);
    let tracks = tracks.expect("a track list");

    let started = Instant::now();
    let albums = control::albums(&tracks);
    let grouped = started.elapsed();
    let index = SearchIndex::new(&tracks, &albums);
    let built = started.elapsed();
    println!(
        "{} tracks, {} albums: grouped in {:.1} ms, index built in {:.1} ms",
        tracks.len(),
        albums.len(),
        grouped.as_secs_f64() * 1000.0,
        (built - grouped).as_secs_f64() * 1000.0
    );

    // The byte map keeps 8 bytes for each byte of the titles, artists and album names it
    // marks, next to the folded text itself.
    let marked: usize = tracks
        .iter()
        .map(|t| t.title.len() + t.artists.join(", ").len())
        .chain(albums.iter().map(|a| a.title.len() + a.artist.len()))
        .sum();
    println!(
        "index byte maps: about {:.1} MB",
        (marked * 9) as f64 / 1_000_000.0
    );

    // A single common letter is the worst case: almost every track matches and is marked.
    for query in ["e", "a", "love", "night ri", "80s", "zzzz"] {
        let mut times: Vec<Duration> = (0..21)
            .map(|_| {
                let started = Instant::now();
                std::hint::black_box(index.search(query, &[]));
                started.elapsed()
            })
            .collect();
        times.sort();
        let results = index.search(query, &[]);
        println!(
            "{query:>10}: {:>5} tracks, {:>4} albums, median {:.1} ms, slowest {:.1} ms",
            results.tracks.len(),
            results.albums.len(),
            times[times.len() / 2].as_secs_f64() * 1000.0,
            times[times.len() - 1].as_secs_f64() * 1000.0
        );
    }
    let _ = std::fs::remove_dir_all(&data);
}
