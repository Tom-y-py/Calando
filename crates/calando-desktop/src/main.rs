use calando_core::config::{self, Env};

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
}
