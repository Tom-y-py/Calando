use calando_core::config::{self, Env};
use calando_core::control::{self, Command, Event};

fn main() {
    println!("Calando {}", calando_core::VERSION);
    let Some(env) = Env::from_process() else {
        eprintln!("calando: no home folder found; the config is not read");
        return;
    };
    let (config, warnings) = config::load(&env);
    for warning in &warnings {
        eprintln!("{warning}");
    }
    for folder in &config.music_folders {
        println!("Music folder: {}", folder.display());
    }
    let (core, events) = control::start(config);
    core.send(Command::Scan);
    for event in events {
        match event {
            Event::ScanFinished { tracks, failed } => {
                println!("Scanned {tracks} tracks, {failed} failed");
                break;
            }
            Event::Error(message) => eprintln!("calando: {message}"),
            _ => {}
        }
    }
}
