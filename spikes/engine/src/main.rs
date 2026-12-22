mod engine;
mod gst;
mod sym;

use engine::{Engine, Event, EventSender};
use std::io::BufRead;
use std::path::PathBuf;
use std::sync::mpsc;
use std::time::Duration;

const USAGE: &str = "usage: spike-play --engine gst|sym [--seek SECONDS] FILE...

While playing, type a command and press Enter:
  pause | resume | seek SECONDS | stop";

struct Options {
    engine: String,
    seek: Option<Duration>,
    files: Vec<PathBuf>,
}

fn parse_args() -> Result<Options, String> {
    let mut engine = None;
    let mut seek = None;
    let mut files = Vec::new();
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--engine" => engine = args.next(),
            "--seek" => {
                let value = args.next().ok_or("--seek needs a number")?;
                seek = Some(parse_seconds(&value)?);
            }
            "-h" | "--help" => return Err(String::new()),
            _ if arg.starts_with("--") => return Err(format!("unknown option {arg}")),
            _ => files.push(PathBuf::from(arg)),
        }
    }
    let engine = engine.ok_or("--engine is required")?;
    if files.is_empty() {
        return Err("no files given".into());
    }
    Ok(Options { engine, seek, files })
}

fn parse_seconds(value: &str) -> Result<Duration, String> {
    value
        .parse::<f64>()
        .ok()
        .filter(|s| *s >= 0.0)
        .map(Duration::from_secs_f64)
        .ok_or_else(|| format!("not a number of seconds: {value}"))
}

fn create_engine(name: &str, events: EventSender) -> Result<Box<dyn Engine>, String> {
    match name {
        "gst" => Ok(Box::new(gst::GstEngine::new(events)?)),
        "sym" => Ok(Box::new(sym::SymEngine::new(events)?)),
        _ => Err(format!("unknown engine {name} (use gst or sym)")),
    }
}

fn main() {
    let options = match parse_args() {
        Ok(options) => options,
        Err(message) => {
            if !message.is_empty() {
                eprintln!("error: {message}");
            }
            eprintln!("{USAGE}");
            std::process::exit(2);
        }
    };

    let (events_tx, events_rx) = mpsc::channel();
    let mut engine = match create_engine(&options.engine, events_tx.clone()) {
        Ok(engine) => engine,
        Err(message) => {
            eprintln!("error: {message}");
            std::process::exit(1);
        }
    };

    if let Err(message) = engine.play(options.files) {
        eprintln!("error: {message}");
        std::process::exit(1);
    }
    if let Some(position) = options.seek {
        if let Err(message) = engine.seek(position) {
            eprintln!("error: seek failed: {message}");
        }
    }

    let (commands_tx, commands_rx) = mpsc::channel();
    std::thread::spawn(move || {
        for line in std::io::stdin().lock().lines().map_while(Result::ok) {
            if commands_tx.send(line).is_err() {
                break;
            }
        }
    });

    loop {
        while let Ok(line) = commands_rx.try_recv() {
            let words: Vec<&str> = line.split_whitespace().collect();
            match words.as_slice() {
                ["pause"] => engine.pause(),
                ["resume"] => engine.resume(),
                ["seek", value] => match parse_seconds(value) {
                    Ok(position) => {
                        if let Err(message) = engine.seek(position) {
                            println!("error: seek failed: {message}");
                        }
                    }
                    Err(message) => println!("error: {message}"),
                },
                ["stop"] => {
                    engine.stop();
                    println!("stopped");
                    return;
                }
                [] => {}
                _ => println!("error: unknown command: {line}"),
            }
        }

        match events_rx.recv_timeout(Duration::from_millis(50)) {
            Ok(Event::TrackStarted { index, path }) => {
                println!("track {} started: {}", index + 1, path.display())
            }
            Ok(Event::Position(position)) => println!("position {:.3}", position.as_secs_f64()),
            Ok(Event::Finished) => {
                println!("finished");
                return;
            }
            Ok(Event::Error(message)) => {
                println!("error: {message}");
                std::process::exit(1);
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => return,
        }
    }
}
