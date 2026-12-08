//! Every clip name in every non-humanoid body type's clip library, one line
//! each, as `<body type>\t<folder>\t<clip name>`. Used to work out the names
//! creature and droid folders give their combat clips.
fn main() {
    let root = tor_vfs::Install::find().expect("no install");
    let install = tor_vfs::Install::open(&root).expect("install");
    let mut seen = std::collections::BTreeSet::new();
    for (body, _) in swtor_world::clips::body_table() {
        let Some(folder) = swtor_world::clips::body_folder(&install, &body) else {
            continue;
        };
        if folder.contains("/humanoid/") || !seen.insert(folder.clone()) {
            continue;
        }
        for name in swtor_world::clips::library_clip_names(&install, &folder) {
            println!(
                "{body}\t{}\t{name}",
                folder.trim_start_matches("/resources/anim/")
            );
        }
    }
}
