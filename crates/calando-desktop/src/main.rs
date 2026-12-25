use calando_core::config::{self, Env};
use calando_core::scan;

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
    let library = scan::scan(&config.music_folders);
    println!(
        "Scanned {} tracks, {} failed",
        library.tracks.len(),
        library.failed.len()
    );
    for failed in &library.failed {
        eprintln!("{}: {}", failed.path.display(), failed.reason);
    }
    for problem in &library.problems {
        eprintln!("{}: {}", problem.folder.display(), problem.reason);
    }
}
