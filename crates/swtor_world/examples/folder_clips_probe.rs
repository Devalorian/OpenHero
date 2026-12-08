//! Which clips an animation folder holds, read from the folder's own clip
//! library rather than from the hash dictionary's name lists.
//!
//! Usage: `folder_clips_probe <folder> [<folder> ...]`, where a folder is
//! written as a character specification writes it, such as
//! `anim\droid\astromech\` or `droid/astromech`.
//!
//! For each folder it prints whether `anim_library.mph` is in the install,
//! how many clips the library names, how many of those clip files
//! (`<folder>/<name>.jba`) are in the install, and the clip names, so a
//! body's idle and movement clips can be picked by name. It also checks the
//! folder's skeleton at `/resources/art/dynamic/spec/<last part>_skeleton.gr2`.
fn main() {
    let root = tor_vfs::Install::find().expect("no install");
    let install = tor_vfs::Install::open(&root).expect("install");
    for arg in std::env::args().skip(1) {
        let folder = arg.replace('\\', "/");
        let folder = folder.trim_matches('/');
        let folder = folder.strip_prefix("anim/").unwrap_or(folder);
        let base = format!("/resources/anim/{folder}");
        let last = folder.rsplit('/').next().unwrap_or(folder);
        let skeleton = format!("/resources/art/dynamic/spec/{last}_skeleton.gr2");
        let has_skeleton = matches!(install.read(&skeleton), Some(Ok(_)));
        println!("== {base}");
        println!(
            "   skeleton {skeleton}: {}",
            if has_skeleton {
                "in the install"
            } else {
                "missing"
            }
        );
        let library = format!("{base}/anim_library.mph");
        let Some(Ok(bytes)) = install.read(&library) else {
            println!("   no anim_library.mph");
            continue;
        };
        let network = match fmt_swtor::mph::read(&bytes) {
            Ok(n) => n,
            Err(e) => {
                println!("   anim_library.mph does not read: {e:?}");
                continue;
            }
        };
        let mut names: Vec<String> = network.clips.iter().map(|c| c.name.clone()).collect();
        names.sort();
        names.dedup();
        let present: Vec<&String> = names
            .iter()
            .filter(|n| {
                let file = if n.ends_with(".jba") {
                    (*n).clone()
                } else {
                    format!("{n}.jba")
                };
                matches!(
                    install.read_prefix(&format!("{base}/{file}"), 4),
                    Some(Ok(_))
                )
            })
            .collect();
        println!(
            "   {} clips named by the library, {} of them in the install, {} rigs",
            names.len(),
            present.len(),
            network.rigs.len()
        );
        for rig in network.rigs.values().take(1) {
            let bones: Vec<&str> = rig.bones.iter().take(12).map(|b| b.name.as_str()).collect();
            println!(
                "   first rig: {} bones, starting {}",
                rig.bones.len(),
                bones.join(" ")
            );
        }
        let shown: Vec<&str> = present.iter().map(|s| s.as_str()).collect();
        println!("   {}", shown.join(" "));
    }
}
