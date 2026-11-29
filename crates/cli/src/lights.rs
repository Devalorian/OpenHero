//! `tor lights <area id>`: what an area's files carry that could light it,
//! printed without a window — the per-room settings text in `area.dat`,
//! the properties its rooms use beyond the four the engine reads, the
//! texture coordinates its models carry, and the material inputs the reader
//! does not use yet. Nothing is guessed: a run's lighting is chosen after
//! this says what the install has.

use swtor_world::lights;
use tor_vfs::Install;

pub fn show(install: &Install, id: &str) {
    match lights::inventory(install, id) {
        Ok(inventory) => {
            for line in lights::report(&inventory) {
                println!("{line}");
            }
        }
        Err(error) => {
            eprintln!("{error}");
            std::process::exit(1);
        }
    }
}
