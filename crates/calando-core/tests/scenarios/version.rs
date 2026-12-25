use cucumber::{then, when};

use crate::world::*;

#[when("I ask Calando for its version")]
fn ask_version(world: &mut Calando) {
    world.version = Some(calando_core::VERSION.to_string());
}

#[then(expr = "it answers {string}")]
fn answers(world: &mut Calando, expected: String) {
    assert_eq!(world.version.as_deref(), Some(expected.as_str()));
}
