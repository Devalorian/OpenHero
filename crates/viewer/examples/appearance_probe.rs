//! `appearance_probe <npc.…|npp.…>`: resolves a face from the player's own
//! install the way the viewer does, and prints it: body type, every slot,
//! and the head's mesh, material and attachment meshes, each marked
//! present or missing in the install.
//!
//! `OPENHERO_GAME_DIR` points at the install when it is not found.

fn main() -> Result<(), String> {
    let name = std::env::args()
        .nth(1)
        .ok_or("usage: appearance_probe <npc.…|npp.…>")?;
    let root = tor_vfs::Install::find().ok_or("no game install found; set OPENHERO_GAME_DIR")?;
    let install = tor_vfs::Install::open(&root).map_err(|e| e.to_string())?;
    let catalog = viewer::talk::PrototypeCatalog::new(&install);
    let appearance = viewer::appearance::appearance_for_record(&install, &catalog, &name)?;
    println!("{name}: body type {}", appearance.body_type);
    for slot in &appearance.slots {
        println!(
            "  {:<12} model {} material {:?} attachments {:?}",
            slot.slot, slot.model, slot.material, slot.attachments
        );
    }
    let head = viewer::appearance::head_of(&install, &appearance)?;
    println!(
        "head mesh       {} ({})",
        head.mesh,
        present(&install, &head.mesh)
    );
    match &head.material {
        Some(path) => println!("head material   {path} ({})", present(&install, path)),
        None => println!("head material   none"),
    }
    for attachment in &head.attachments {
        println!(
            "head attachment {attachment} ({})",
            present(&install, attachment)
        );
    }
    Ok(())
}

fn present(install: &tor_vfs::Install, path: &str) -> &'static str {
    match install.read(path) {
        Some(Ok(_)) => "in the install",
        Some(Err(_)) => "unreadable",
        None => "missing",
    }
}
