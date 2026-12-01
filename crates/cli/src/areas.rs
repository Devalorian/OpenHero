//! `tor areas`: the map list the viewer's picker shows, without a window —
//! every area the install holds, by folder id and by the name its own data
//! carries, and with `--all` the listed ones this install does not have.

use std::collections::BTreeSet;

use tor_vfs::Install;

pub fn show(install: &Install, all: bool) {
    let path = swtor_world::arealist::path();
    let listed = match swtor_world::arealist::listed(&path) {
        Ok(listed) => listed,
        Err(error) => {
            eprintln!("{error}");
            std::process::exit(1);
        }
    };
    let areas = swtor_world::arealist::catalog(install, &listed);
    for area in &areas {
        println!("{}\t{}", area.id, area.name);
    }
    let here: BTreeSet<&str> = areas.iter().map(|area| area.id.as_str()).collect();
    let missing: Vec<&swtor_world::arealist::Area> = listed
        .iter()
        .filter(|area| !here.contains(area.id.as_str()))
        .collect();
    if all {
        for area in &missing {
            println!("not in the install\t{}\t{}", area.id, area.name);
        }
    }
    println!(
        "\n{} areas in the install, of {} listed{}",
        areas.len(),
        listed.len(),
        if missing.is_empty() {
            String::new()
        } else {
            format!(" ({} not in it; --all names them)", missing.len())
        }
    );
}
