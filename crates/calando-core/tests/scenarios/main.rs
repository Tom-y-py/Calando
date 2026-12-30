use cucumber::World;

use world::Calando;

mod art;
mod artist;
mod browse;
mod commands;
mod config;
mod errors;
mod grouping;
mod history;
mod home;
mod library;
mod m3u;
mod playback;
mod playlists;
mod problems;
mod queue;
mod rescan;
mod scan;
mod search;
mod version;
mod volume;
mod watch;
mod world;

fn main() {
    // Months begin at local midnight: the history scenarios need one that is not UTC's. No other
    // thread runs yet.
    unsafe { std::env::set_var("TZ", "EST5") };
    let features = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/features");
    // Scenarios that play sound need PipeWire, which the sandbox blocks: tools/audio-check.py
    // runs them, one at a time so they do not disturb each other's timing.
    let audio = std::env::var_os("CALANDO_AUDIO").is_some();
    let cucumber = Calando::cucumber().fail_on_skipped();
    let cucumber = if audio {
        cucumber.max_concurrent_scenarios(1)
    } else {
        cucumber
    };
    futures::executor::block_on(cucumber.filter_run_and_exit(
        features,
        move |feature, rule, scenario| {
            let tagged = |tags: &[String]| tags.iter().any(|t| t == "audio");
            audio
                || !(tagged(&feature.tags)
                    || rule.is_some_and(|r| tagged(&r.tags))
                    || tagged(&scenario.tags))
        },
    ));
}
