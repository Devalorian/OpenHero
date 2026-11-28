//! `appearance_probe <npc.…|npp.…|short name>`: resolves a face from the
//! player's own install the way the viewer does, and prints it: the record,
//! its body type, every slot, and the head's mesh, material and attachment
//! meshes, each marked present or missing in the install.
//!
//! A short name is the last part of a record's name (`jaesadark` for
//! `npp.companion.sith_warrior.jaesadark`); when it names more than one
//! record, the probe lists them and asks for the full name.
//!
//! `OPENHERO_GAME_DIR` points at the install when it is not found.

fn main() -> Result<(), String> {
    let wanted = std::env::args()
        .nth(1)
        .ok_or("usage: appearance_probe <npc.…|npp.…|short name>")?;
    let root = tor_vfs::Install::find().ok_or("no game install found; set OPENHERO_GAME_DIR")?;
    let install = tor_vfs::Install::open(&root).map_err(|e| e.to_string())?;
    let catalog = viewer::talk::PrototypeCatalog::new(&install);
    let name = resolve(&catalog, &wanted)?;
    let appearance = viewer::appearance::appearance_for_record(&install, &catalog, &name)?;
    println!("record          {name}");
    println!("body type       {}", appearance.body_type);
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

/// The full name of a record, from a full `npc.`/`npp.` name or a short
/// one. An NPC wins when a short name finds one, since its record names the
/// appearance the probe then reads.
fn resolve(catalog: &viewer::talk::PrototypeCatalog, wanted: &str) -> Result<String, String> {
    let lower = wanted.trim().to_ascii_lowercase();
    if lower.starts_with("npc.") || lower.starts_with("npp.") {
        return Ok(lower);
    }
    let found: Vec<String> = catalog
        .names_ending_with(&lower)
        .into_iter()
        .filter(|name| name.starts_with("npc.") || name.starts_with("npp."))
        .collect();
    let npcs: Vec<&String> = found
        .iter()
        .filter(|name| name.starts_with("npc."))
        .collect();
    if let [npc] = npcs.as_slice() {
        return Ok((*npc).clone());
    }
    if let [only] = found.as_slice() {
        return Ok(only.clone());
    }
    if found.is_empty() {
        return Err(format!(
            "no npc. or npp. record ends with `{wanted}`; pass the full name"
        ));
    }
    let list: Vec<&str> = found.iter().map(String::as_str).take(8).collect();
    Err(format!(
        "`{wanted}` names {} records; pass one in full:\n  {}",
        found.len(),
        list.join("\n  ")
    ))
}

fn present(install: &tor_vfs::Install, path: &str) -> &'static str {
    match install.read(path) {
        Some(Ok(_)) => "in the install",
        Some(Err(_)) => "unreadable",
        None => "missing",
    }
}
