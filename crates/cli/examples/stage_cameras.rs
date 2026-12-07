//! A stage's camera marks: name, field of view, the depth of field numbers
//! and where each sits, in the stage's own units.
//!
//! cargo run --release -p cli --example stage_cameras -- <stg name> [...]

fn main() {
    let root = tor_vfs::Install::find().expect("no install");
    let install = tor_vfs::Install::open(&root).expect("open install");
    let catalog = swtor_world::catalog::PrototypeCatalog::new(&install);
    for name in std::env::args().skip(1) {
        let Some((fqn, stage)) = catalog.stage(&install, &name) else {
            println!("{name}: not found");
            continue;
        };
        println!("{fqn}:");
        for m in stage.cameras() {
            println!(
                "  {} fov {:?} dof {:?} at {:?} shot {:?}",
                m.name, m.field_of_view, m.numbers, m.position, m.shot_type
            );
        }
    }
}
