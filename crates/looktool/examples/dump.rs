//! Prints every piece of an NPC's look, with the flags the window draws it
//! by. `cargo run --release -p looktool --example dump -- <npp.…>`.

use std::collections::HashMap;

use looktool::npcs;
use looktool::scene;
use swtor_world::catalog::PrototypeCatalog;
use swtor_world::materials::Library;
use tor_vfs::Install;

fn main() {
    let root = std::env::var("OPENHERO_GAME_DIR").expect("set OPENHERO_GAME_DIR");
    let install = Install::open(std::path::Path::new(&root)).expect("the install opens");
    let catalog = PrototypeCatalog::new(&install);
    let names: Vec<String> = std::env::args().skip(1).collect();
    if names
        .first()
        .is_some_and(|first| first.starts_with("find:"))
    {
        let needle = names[0].trim_start_matches("find:").to_ascii_lowercase();
        for npc in npcs::index(&install).iter() {
            if npc.name.to_ascii_lowercase().contains(&needle) {
                println!("{}", npc.name);
            }
        }
        return;
    }
    if names.is_empty() {
        eprintln!("usage: dump <npp.…> [more]");
        return;
    }
    let mut indexes: HashMap<String, Option<fmt_swtor::appearance::Index>> = HashMap::new();
    for slot in scenes::slots() {
        indexes.insert(slot.to_string(), npcs::slot_index(&install, slot));
    }
    let mut library = Library::default();
    for name in names {
        match swtor_world::appearance::appearance_for_record(&install, &catalog, &name) {
            Ok(appearance) => {
                eprintln!(
                    "{name}: body {}, {} slots",
                    appearance.body_type,
                    appearance.slots.len()
                );
                let outfit = scene::outfit(&appearance, &indexes);
                eprintln!(
                    "  slots {:?}",
                    appearance
                        .slots
                        .iter()
                        .map(|slot| format!("{}={}", slot.slot, slot.model))
                        .collect::<Vec<_>>()
                );
                eprintln!("  no index for {:?}", outfit.no_index);
                // The record's own slot bytes, before any index resolves
                // them: an attachment the record does not carry cannot be
                // drawn, whatever the index says.
                let payload = npc_payload(&install, &name);
                let slots = looktool::record::slots(&payload);
                // The colours the record names, which no mesh index answers
                // for: they are written as a colour table of their own.
                for (slot, seen) in [
                    ("skincolor", "skin"),
                    ("haircolor", "hair"),
                    ("eyecolor", "eyes"),
                ] {
                    let id = slots
                        .iter()
                        .find(|at| looktool::record::slot_name(at.number) == slot)
                        .map(|at| at.model);
                    let colour = id.and_then(|id| {
                        looktool::npcs::colours(&install, slot).and_then(|table| table.get(id))
                    });
                    if let Some(colour) = colour {
                        eprintln!("  {seen} [{}, {}, {}]", colour[0], colour[1], colour[2]);
                    }
                }
                // What the viewer reads from the same record: the skin and
                // the garment dyes, so a difference from the raw line above
                // is the viewer's own reading and not the record's.
                let skin = swtor_world::appearance::skin_colour(&install, &appearance);
                let dyes = swtor_world::appearance::garment_dyes(&install, &appearance);
                let mut named: Vec<String> = dyes
                    .iter()
                    .map(|(slot, (primary, secondary))| format!("{slot}={primary:?}/{secondary:?}"))
                    .collect();
                named.sort();
                eprintln!("  viewer skin {skin:?}, dyes {named:?}");
                eprintln!(
                    "  raw slots {:?}",
                    slots
                        .iter()
                        .map(|slot| format!(
                            "{}={} m{:?} a{:?} h{:?}",
                            looktool::record::slot_name(slot.number),
                            slot.model,
                            slot.material,
                            slot.attachments,
                            slot.hues
                        ))
                        .collect::<Vec<_>>()
                );
                for part in &outfit.parts {
                    eprintln!(
                        "  part {}: mesh {}, {} attachment(s) {:?}",
                        part.slot,
                        part.mesh,
                        part.attachments.len(),
                        part.attachments
                    );
                    if let Ok(model) = scene::read_model(&install, &part.mesh) {
                        eprintln!("  {}: model materials {:?}", part.slot, model.materials);
                        for mesh in &model.meshes {
                            for sub in mesh.submeshes() {
                                eprintln!(
                                    "    mesh {}: {} faces via material {:?}",
                                    mesh.name,
                                    sub.indices.len() / 3,
                                    sub.material.and_then(|at| model.materials.get(at as usize))
                                );
                            }
                        }
                    }
                }
                let built = scene::build(&install, &outfit, &mut library);
                eprintln!("  {} pieces", built.pieces.len());
                for piece in &built.pieces {
                    let mut low = f32::INFINITY;
                    let mut high = f32::NEG_INFINITY;
                    for y in piece.positions.as_chunks::<3>().0.iter().map(|v| v[1]) {
                        low = low.min(y);
                        high = high.max(y);
                    }
                    eprintln!(
                        "    {}: {} faces, y {low:.2}..{high:.2}, texture {}, cut {:?}, blended {}, two-sided {}, overlay {}",
                        piece.slot,
                        piece.indices.len() / 3,
                        piece
                            .look
                            .texture
                            .as_ref()
                            .map(|texture| format!("{}x{}", texture.width, texture.height))
                            .unwrap_or_else(|| "none".into()),
                        piece.look.cut,
                        piece.look.blended,
                        piece.look.two_sided,
                        piece.overlay
                    );
                }
                let mut lows = [f32::INFINITY; 3];
                let mut highs = [f32::NEG_INFINITY; 3];
                for piece in &built.pieces {
                    for vertex in piece.positions.as_chunks::<3>().0 {
                        for axis in 0..3 {
                            lows[axis] = lows[axis].min(vertex[axis]);
                            highs[axis] = highs[axis].max(vertex[axis]);
                        }
                    }
                }
                eprintln!("  box {lows:?} to {highs:?}");
                for note in &built.notes {
                    eprintln!("  note: {note}");
                }
            }
            Err(e) => eprintln!("{name}: {e}"),
        }
    }
}

/// The record's own payload, read again here so the raw slots can be
/// printed beside the resolved look.
fn npc_payload(install: &Install, name: &str) -> Vec<u8> {
    use looktool::npcs;
    npcs::index(install)
        .iter()
        .find(|npc| npc.name == name)
        .and_then(|npc| npc.payload(install).ok())
        .unwrap_or_default()
}

mod scenes {
    /// The slot lists the window itself reads, so a look built here has the
    /// same parts as the same look built there.
    pub fn slots() -> &'static [&'static str] {
        &looktool::record::SLOT_NAMES
    }
}
