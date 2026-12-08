//! The loading picture the viewer picks for an area, and whether it reads.
//!
//! cargo run --release -p cli --example loading_pick -- <area id> [display name]

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let root = tor_vfs::Install::find().expect("no install");
    let install = tor_vfs::Install::open(&root).expect("open install");
    let table = swtor_world::loading::screen_names(&install);
    let dat = install
        .read(&format!("/resources/world/areas/{}/area.dat", args[0]))
        .unwrap()
        .unwrap();
    let own = fmt_swtor::area::internal_name(&dat).unwrap_or_default();
    let mut names = vec![own.as_str()];
    if let Some(d) = args.get(1) {
        names.push(d);
    }
    let pick = swtor_world::loading::screen_for(&table, &names);
    let reads = pick.as_deref().map(|p| {
        install
            .read(&swtor_world::loading::picture_path(p))
            .is_some_and(|r| r.is_ok())
    });
    let text = pick.as_deref().map(|p| {
        install
            .read(&swtor_world::loading::picture_path(&format!("{p}_text")))
            .is_some()
    });
    println!(
        "{} names in the table; {own:?} -> {pick:?}, picture reads: {reads:?}, nameplate: {text:?}",
        table.len()
    );
}
