//! A clip's bone names (or how many it leaves unnamed), length, and the
//! `Root` bone's offset at the start and end: to tell whose skeleton a clip
//! was made for when its folder has no library to name it.
//!
//! cargo run --release -p cli --example jba_bones -- <clip path> [names from library folder]

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let root = tor_vfs::Install::find().expect("no install");
    let install = tor_vfs::Install::open(&root).expect("open install");
    let bytes = install
        .read(&a[0])
        .expect("not in the install")
        .expect("read");
    let mut clip = fmt_swtor::jba::read(&bytes).expect("jba");
    if let Some(lib) = a.get(1) {
        let file = a[0].rsplit('/').next().unwrap();
        if let Some(names) = swtor_world::clips::library(&install, lib)
            .and_then(|n| n.bones_for(file).map(<[String]>::to_vec))
        {
            let refs: Vec<&str> = names.iter().map(String::as_str).collect();
            clip.name_bones(&refs);
        }
    }
    let named = clip.bones.iter().filter(|b| b.name.is_some()).count();
    println!(
        "length {:.2} s, {} bones, {named} named",
        clip.length,
        clip.bones.len()
    );
    println!(
        "{:?}",
        clip.bones
            .iter()
            .map(|b| b.name.clone().unwrap_or("?".into()))
            .collect::<Vec<_>>()
    );
    for t in [0.0, clip.length] {
        let pose = clip.pose_at(t);
        for (i, b) in clip
            .bones
            .iter()
            .enumerate()
            .take(if std::env::var_os("ALL").is_some() {
                99
            } else {
                4
            })
        {
            println!(
                "  t {t:.2} {:?}: rot {:?} pos {:?}",
                b.name, pose[i].0, pose[i].1
            );
        }
    }
}
