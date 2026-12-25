use std::ffi::OsString;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;

use calando_core::config::{self, Env};
use cucumber::gherkin::Step;
use cucumber::{given, then, when};

use crate::world::*;

#[given("XDG_CONFIG_HOME is not set")]
fn xdg_not_set(world: &mut Calando) {
    world.xdg_config_home = None;
}

#[given(expr = "XDG_CONFIG_HOME is {string}")]
fn xdg_is(world: &mut Calando, value: String) {
    let value = if value.starts_with('~') {
        world.home.path(&value).into_os_string()
    } else {
        OsString::from(value)
    };
    world.xdg_config_home = Some(value);
}

#[given(expr = "{string} contains:")]
fn file_contains(world: &mut Calando, file: String, step: &Step) {
    let path = world.home.path(&file);
    std::fs::create_dir_all(path.parent().expect("file has a folder")).expect("create folder");
    std::fs::write(&path, doc_string(step)).expect("write file");
}

#[given("there is no config file")]
fn no_config_file(_world: &mut Calando) {}

#[given(expr = "the folder {string} exists")]
fn folder_exists(world: &mut Calando, folder: String) {
    std::fs::create_dir_all(world.home.path(&folder)).expect("create folder");
}

#[given(expr = "{string} has no read permission")]
fn no_read_permission(world: &mut Calando, file: String) {
    let path = world.home.path(&file);
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o000)).expect("chmod");
}

#[when("Calando reads its config")]
fn read_config(world: &mut Calando) {
    let env = Env {
        home: world.home.0.clone(),
        xdg_config_home: world.xdg_config_home.clone(),
        xdg_data_home: None,
        xdg_cache_home: None,
    };
    let (config, warnings) = config::load(&env);
    world.config = Some(config);
    world.warnings = warnings;
}

#[then(expr = "the music folders are {string}")]
fn music_folders_one(world: &mut Calando, a: String) {
    assert_eq!(world.music_folders(), [world.home.path(&a)]);
}

#[then(expr = "the music folders are {string} and {string}")]
fn music_folders_two(world: &mut Calando, a: String, b: String) {
    assert_eq!(
        world.music_folders(),
        [world.home.path(&a), world.home.path(&b)]
    );
}

#[then("there are no music folders")]
fn no_music_folders(world: &mut Calando) {
    assert_eq!(world.music_folders(), [] as [PathBuf; 0]);
}

#[then(regex = r"^volume levelling is (off|track|album)$")]
fn volume_levelling(world: &mut Calando, name: String) {
    let config = world.config.as_ref().expect("config was read");
    assert_eq!(config.volume_levelling.name(), name);
}

#[then("there are no warnings")]
fn no_warnings(world: &mut Calando) {
    assert_eq!(world.warning_lines(), Vec::<String>::new());
}

#[then("there is one warning")]
fn one_warning(world: &mut Calando) {
    assert_eq!(
        world.warnings.len(),
        1,
        "warnings: {:?}",
        world.warning_lines()
    );
}

#[then("the only warning is:")]
fn only_warning(world: &mut Calando, step: &Step) {
    assert_eq!(world.warning_lines(), [doc_string(step).trim_end()]);
}

#[then(expr = "it starts with {string}")]
fn warning_starts(world: &mut Calando, start: String) {
    let line = &world.warning_lines()[0];
    assert!(line.starts_with(&start), "warning: {line}");
}

#[then(expr = "it ends with {string}")]
fn warning_ends(world: &mut Calando, end: String) {
    let line = &world.warning_lines()[0];
    assert!(line.ends_with(&end), "warning: {line}");
}

#[then(expr = "{string} still does not exist")]
fn still_missing(world: &mut Calando, file: String) {
    assert!(!world.home.path(&file).exists());
}
