//! `tor lights <area id>`: what an area's files carry that could light it,
//! printed without a window — the per-room settings text in `area.dat`,
//! the properties its rooms use beyond the four the engine reads, the
//! texture coordinates its models carry, and the material inputs the reader
//! does not use. `tor lights --areas` does the same across every area the
//! install names, listing each setting string, unknown property id and
//! unread material input once, with the areas it appears in. Nothing is
//! guessed: a run's lighting is chosen after this says what the install
//! has.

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

/// Every area the install names, swept in one pass. Areas are found by name,
/// so without a hash dictionary (`--names dict.txt`) there are none to sweep.
pub fn areas(install: &Install) {
    let ids = crate::palette::area_ids(install);
    let unnamed = install.unnamed().count();
    if ids.is_empty() {
        println!("no areas are named in the install, so none can be swept");
        println!("a hash dictionary names them: tor lights --areas --names dict.txt");
        if unnamed > 0 {
            println!("{unnamed} entries stay unnamed without one");
        }
        return;
    }
    println!(
        "{} areas named in the install{}",
        ids.len(),
        if unnamed > 0 {
            format!(
                "; {unnamed} entries are unnamed, so areas among them are not swept (--names dict.txt)"
            )
        } else {
            String::new()
        }
    );
    for line in lights::sweep_report(&lights::sweep(install, &ids)) {
        println!("{line}");
    }
}
