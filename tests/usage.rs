//! `phron.usage.kdl`, which phron.net builds its command reference from, is what the commands themselves say.

use phron::{Api, Config, cli};

#[test]
fn the_committed_usage_spec_is_current() {
    let api = Api::new(Config::default()).unwrap();
    let mut command = cli(api).unwrap().root_command().clone();
    let mut spec = Vec::new();
    clap_usage::generate(&mut command, "phron", &mut spec);
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/phron.usage.kdl");
    if std::fs::read(path).unwrap_or_default() != spec {
        std::fs::write(path, &spec).unwrap();
        panic!("phron.usage.kdl was out of date and has been rewritten: commit it");
    }
}
