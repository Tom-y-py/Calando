use cucumber::{World, then, when};

#[derive(Debug, Default, World)]
struct Calando {
    answer: Option<String>,
}

#[when("I ask Calando for its version")]
fn ask_version(world: &mut Calando) {
    world.answer = Some(calando_core::VERSION.to_string());
}

#[then(expr = "it answers {string}")]
fn answers(world: &mut Calando, expected: String) {
    assert_eq!(world.answer.as_deref(), Some(expected.as_str()));
}

fn main() {
    let features = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/features");
    futures::executor::block_on(Calando::cucumber().fail_on_skipped().run_and_exit(features));
}
