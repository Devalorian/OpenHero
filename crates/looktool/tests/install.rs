//! The tool against a real install: every sampled record's bytes stay as
//! they are when its slots keep their own values, and an edited slot reads
//! back as the piece that was asked for.
//!
//! These read the game's archives, so they run only when
//! `OPENHERO_GAME_DIR` names an install; without one they pass and say so.

use looktool::modpkg::{Mod, Node};
use looktool::npcs;
use looktool::record::{self, Edit, Hues};
use tor_vfs::Install;

fn open() -> Option<Install> {
    let root = std::env::var("OPENHERO_GAME_DIR").ok()?;
    Some(Install::open(std::path::Path::new(&root)).expect("the install opens"))
}

#[test]
fn the_manager_folder_the_tool_saves_into_is_a_real_folder() {
    // Not an install fact, but it is what the save window offers before the
    // player has typed anything. A machine without the manager simply has
    // nothing to check.
    match looktool::manager::folder() {
        Some(folder) => {
            eprintln!("manager folder: {}", folder.display());
            assert!(folder.is_dir(), "{}", folder.display());
        }
        None => eprintln!("no manager folder found here"),
    }
}

#[test]
fn the_record_bytes_the_tool_writes_are_the_ones_the_game_has() {
    let Some(install) = open() else {
        eprintln!("no OPENHERO_GAME_DIR; skipped");
        return;
    };
    let npcs = npcs::index(&install);
    assert!(
        npcs.len() > 10_000,
        "only {} appearance records",
        npcs.len()
    );
    let mut checked = 0;
    let mut slots = 0;
    for npc in npcs.iter().step_by(97).take(160) {
        let payload = npc
            .payload(&install)
            .unwrap_or_else(|e| panic!("{}: {e}", npc.name));
        // Two independent ways of saying where the fields start have to
        // agree, or the node file would carry the header's ids too.
        assert_eq!(
            npc.stream_offset().unwrap(),
            npc.header_len(),
            "{}: the stream's start",
            npc.name
        );
        // The game's own decoder reads the payload from its first field,
        // which is also what the manager's node files start at.
        fmt_swtor::gom::fields::decode(&payload, 0, 0)
            .unwrap_or_else(|e| panic!("{}: the payload does not decode: {e:?}", npc.name));
        if record::slots(&payload).is_empty() {
            continue;
        }
        let mut now = payload.clone();
        for number in record::slots(&payload).iter().map(|slot| slot.number) {
            let slot = record::slot(&now, number).expect("the slot is still there");
            let edit = Edit {
                model: slot.model,
                material: slot.material,
                attachments: slot.attachments.clone(),
                hues: Hues::Keep,
            };
            now = record::set(&now, &slot, &edit)
                .unwrap_or_else(|e| panic!("{} slot {number}: {e}", npc.name));
            slots += 1;
        }
        assert_eq!(
            now, payload,
            "{}: rewriting its own slots changed it",
            npc.name
        );
        checked += 1;
    }
    eprintln!("{checked} records and {slots} slots kept their bytes");
    assert!(checked > 100, "only {checked} records were checked");
}

#[test]
fn the_preview_file_is_a_look_the_viewer_can_wear() {
    let Some(install) = open() else {
        eprintln!("no OPENHERO_GAME_DIR; skipped");
        return;
    };
    let npcs = npcs::index(&install);
    let (npc, payload) = npcs
        .iter()
        .find_map(|npc| {
            let payload = npc.payload(&install).ok()?;
            (!record::slots(&payload).is_empty()).then_some((npc, payload))
        })
        .expect("some record has slots");
    let path = std::env::temp_dir().join(format!("look-preview-{}.txt", std::process::id()));
    looktool::preview::write_to(&path, &npc.name, &payload).expect("the preview writes");
    let text = std::fs::read_to_string(&path).expect("the file is there");
    let looked = fmt_swtor::appearance::parse(&text).expect("the viewer can parse it");
    assert_eq!(looked.key.as_deref(), Some(npc.name.as_str()));
    // Every slot the tool reads is named, and names the piece the payload
    // wears: a look that dropped one would draw the NPC without it.
    let read: Vec<_> = record::slots(&payload)
        .into_iter()
        .filter(|slot| !slot.extra)
        .collect();
    assert_eq!(looked.slots.len(), read.len(), "{}", npc.name);
    for (worn, want) in looked.slots.iter().zip(&read) {
        assert_eq!(worn.slot, record::slot_name(want.number));
        assert_eq!(worn.model, want.model);
        assert_eq!(worn.material, want.material);
        assert_eq!(worn.attachments, want.attachments);
    }
    // The look holds only what it changes, so it is worn over the record's
    // own appearance rather than replacing it.
    assert!(looked.body.is_none());
    assert!(looked.removals.is_empty());
    eprintln!("{}: {} slots for the viewer", npc.name, looked.slots.len());
    std::fs::remove_file(&path).expect("the file is cleaned up");
}

#[test]
fn an_edited_slot_reads_back_as_the_piece_it_was_given() {
    let Some(install) = open() else {
        eprintln!("no OPENHERO_GAME_DIR; skipped");
        return;
    };
    let npcs = npcs::index(&install);
    let chest = npcs::slot_index(&install, "chest").expect("the install has a chest list");
    let (npc, payload) = npcs
        .iter()
        .find_map(|npc| {
            let payload = npc.payload(&install).ok()?;
            record::slot(&payload, 4).map(|_slot| (npc, payload))
        })
        .expect("some record wears a chest");
    let before = record::slot(&payload, 4).unwrap();
    // A model the record does not wear, with the first material its own
    // entry names: what the picker's list gives.
    let entry = chest
        .entries
        .iter()
        .find(|entry| entry.model != before.model && !entry.materials.is_empty())
        .expect("the chest list names a second piece");
    let edit = Edit {
        model: entry.model,
        material: entry.materials.first().map(|(id, _)| *id),
        attachments: vec![],
        hues: Hues::Clear,
    };
    let after = record::set(&payload, &before, &edit).expect("the slot takes the piece");
    fmt_swtor::gom::fields::decode(&after, 0, 0).expect("the edited record still decodes");
    let slot = record::slot(&after, 4).unwrap();
    assert_eq!(slot.model, entry.model, "{}", npc.name);
    assert_eq!(slot.material, edit.material);
    assert!(slot.attachments.is_empty());
    assert!(slot.hues.is_empty());
    assert!(!slot.extra, "the edited slot still reads as a slot");
    // Everything else in the look is untouched.
    assert_eq!(
        record::slots(&after).len(),
        record::slots(&payload).len(),
        "one slot changed, not the set"
    );

    let mod_ = Mod {
        name: "Test Look".into(),
        description: None,
        nodes: vec![Node {
            npc: npc.name.clone(),
            payload: after,
        }],
    };
    let settings = mod_.settings();
    assert!(settings.starts_with("#Test Look\r\n"), "{settings}");
    assert!(
        settings.contains(&format!("replacenode {} ", npc.name)),
        "{settings}"
    );
    assert!(mod_.bytes().starts_with(b"PK\x03\x04"));
    // Written out so the archive's own tooling can judge it, not just these
    // assertions: `unzip -t` on the file the run leaves behind.
    let path = mod_.write(&std::env::temp_dir()).expect("the mod writes");
    let written = std::fs::read(&path).expect("the zip is there");
    assert_eq!(
        written,
        mod_.bytes(),
        "the file is the archive that was built"
    );
    eprintln!("wrote {}", path.display());
}

#[test]
fn a_real_npcs_look_becomes_triangles_with_its_own_colour_map() {
    let Some(install) = open() else {
        eprintln!("no OPENHERO_GAME_DIR; skipped");
        return;
    };
    let catalog = swtor_world::catalog::PrototypeCatalog::new(&install);
    let npcs = npcs::index(&install);
    let mut library = swtor_world::materials::Library::default();
    let mut tried = 0;
    let mut found = None;
    for npc in npcs.iter().step_by(13) {
        if tried == 40 {
            break;
        }
        tried += 1;
        let Ok(appearance) =
            swtor_world::appearance::appearance_for_record(&install, &catalog, &npc.name)
        else {
            continue;
        };
        let mut indexes = std::collections::HashMap::new();
        for slot in &appearance.slots {
            indexes.insert(slot.slot.clone(), npcs::slot_index(&install, &slot.slot));
        }
        let outfit = looktool::scene::outfit(&appearance, &indexes);
        let scene = looktool::scene::build(&install, &outfit, &mut library);
        let textured = scene
            .pieces
            .iter()
            .filter(|piece| piece.look.texture.is_some())
            .count();
        if scene.pieces.len() >= 4 && textured > 0 {
            found = Some((npc.name.clone(), scene, textured));
            break;
        }
    }
    let Some((name, scene, textured)) = found else {
        panic!("none of {tried} records resolved to a drawn look");
    };
    for piece in &scene.pieces {
        assert!(
            piece.indices.len().is_multiple_of(3),
            "{name} {}: {} indices",
            piece.slot,
            piece.indices.len()
        );
        assert!(!piece.indices.is_empty(), "{name} {} is empty", piece.slot);
        let vertices = piece.positions.len() / 3;
        assert!(
            piece.indices.iter().all(|at| (*at as usize) < vertices),
            "{name} {} names a vertex it does not have",
            piece.slot
        );
        assert!(
            piece.positions.iter().all(|value| value.is_finite()),
            "{name} {} has a vertex that is not a number",
            piece.slot
        );
        assert_eq!(piece.normals.len(), piece.positions.len());
        assert_eq!(piece.uvs.len(), vertices * 2);
    }
    let radius = scene.radius();
    assert!(
        (0.2..50.0).contains(&radius),
        "{name}: the look is {radius} m across"
    );
    // A look is stored in its skeleton's rest pose, so the face stands on
    // the neck and not somewhere else: a head piece that had been moved to
    // the head bone twice would sit above the figure.
    let top = scene.max[1];
    for piece in &scene.pieces {
        if piece.slot != "head" && piece.slot != "hair" {
            continue;
        }
        let mut low = f32::INFINITY;
        let mut high = f32::NEG_INFINITY;
        for at in (0..piece.positions.len()).step_by(3) {
            low = low.min(piece.positions[at + 1]);
            high = high.max(piece.positions[at + 1]);
        }
        assert!(
            high <= top + 0.01,
            "{name} {}: reaches {high:.2} m of {top:.2} m",
            piece.slot
        );
        assert!(
            low > scene.min[1] + (top - scene.min[1]) * 0.6,
            "{name} {}: starts at {low:.2} m of {top:.2} m",
            piece.slot
        );
    }
    for piece in &scene.pieces {
        let (mut low, mut high) = (f32::INFINITY, f32::NEG_INFINITY);
        for at in (0..piece.positions.len()).step_by(3) {
            low = low.min(piece.positions[at + 1]);
            high = high.max(piece.positions[at + 1]);
        }
        eprintln!("  {}: y {low:.2}..{high:.2} m", piece.slot);
    }
    eprintln!(
        "{name}: {} pieces, {textured} with a colour map, radius {radius:.2} m, notes {:?}",
        scene.pieces.len(),
        scene.notes
    );
}

#[test]
fn the_picker_can_draw_a_real_models_small_picture() {
    let Some(install) = open() else {
        eprintln!("no OPENHERO_GAME_DIR; skipped");
        return;
    };
    let chest = npcs::slot_index(&install, "chest").expect("the install has a chest list");
    let mut library = swtor_world::materials::Library::default();
    let mut drawn = 0;
    let mut textured = 0;
    let body = "bmn";
    for entry in chest
        .entries
        .iter()
        .filter(|entry| !entry.materials.is_empty())
        .take(12)
    {
        let material = chest
            .material(entry.model, None)
            .map(|path| fmt_swtor::appearance::for_body_type(&path, body));
        let mesh = fmt_swtor::appearance::for_body_type(&chest.mesh(entry.model).unwrap(), body);
        let overrides: Vec<(i32, String)> = chest
            .overrides(entry.model)
            .into_iter()
            .map(|(at, path)| (at, fmt_swtor::appearance::for_body_type(&path, body)))
            .collect();
        let Some(picture) = looktool::thumbs::image(
            &install,
            &mesh,
            material.as_deref(),
            &overrides,
            &mut library,
        ) else {
            eprintln!("{}: nothing to draw", entry.model,);
            continue;
        };
        assert_eq!(
            picture.size,
            [looktool::thumbs::SIDE, looktool::thumbs::SIDE]
        );
        let background = picture.pixels[0];
        let covered = picture
            .pixels
            .iter()
            .filter(|pixel| **pixel != background)
            .count();
        assert!(
            covered > picture.pixels.len() / 20,
            "{}: only {covered} texels drawn",
            entry.model
        );
        if material.is_some() {
            textured += 1;
        }
        drawn += 1;
    }
    eprintln!("{drawn} pictures, {textured} with a colour map");
    assert!(drawn > 0, "no chest model could be drawn");
}

#[test]
fn a_head_that_uses_the_short_override_keeps_its_eye_material() {
    let Some(install) = open() else {
        eprintln!("no OPENHERO_GAME_DIR; skipped");
        return;
    };
    let head = npcs::slot_index(&install, "head").expect("the install has a head list");
    let mut short = 0;
    let mut eyes_named = 0;
    for entry in head
        .entries
        .iter()
        .filter(|entry| !entry.overrides.is_empty())
    {
        // The short form: `index="-1"`, which the reader used to drop. Nearly
        // half the head index is written this way, and every one of those
        // heads drew its eyeballs in skin before the fix.
        let Some((_, path)) = head
            .overrides(entry.model)
            .into_iter()
            .find(|(at, _)| *at < 0)
        else {
            continue;
        };
        short += 1;
        if path.to_ascii_lowercase().contains("eye") {
            eyes_named += 1;
        }
    }
    eprintln!("{short} heads use the short override, {eyes_named} of them for eyes");
    assert!(short > 500, "only {short} heads use the short override");
    assert_eq!(
        short, eyes_named,
        "a short override that is not an eye material"
    );
}

#[test]
fn a_head_draws_its_eyes_with_the_material_its_index_swaps_in() {
    let Some(install) = open() else {
        eprintln!("no OPENHERO_GAME_DIR; skipped");
        return;
    };
    let head = npcs::slot_index(&install, "head").expect("the install has a head list");
    let body = "bmn";
    let mut found = None;
    for entry in head
        .entries
        .iter()
        .filter(|entry| !entry.overrides.is_empty())
    {
        let eyes = head.overrides(entry.model);
        let Some(eye_path) = eyes
            .iter()
            .find(|(at, _)| *at == 1)
            .map(|(_, path)| fmt_swtor::appearance::for_body_type(path, body))
        else {
            continue;
        };
        let Some(skin_path) = head
            .material(entry.model, None)
            .map(|path| fmt_swtor::appearance::for_body_type(&path, body))
        else {
            continue;
        };
        let mut library = swtor_world::materials::Library::default();
        let eye = looktool::scene::look_of(&install, &mut library, &eye_path);
        let skin = looktool::scene::look_of(&install, &mut library, &skin_path);
        if eye.texture.is_some() && skin.texture.is_some() {
            found = Some((entry.model, eye_path, eye, skin));
            break;
        }
    }
    let Some((model, eye_path, eye, skin)) = found else {
        panic!("no head model with a readable eye material was found");
    };
    assert!(
        eye_path.to_ascii_lowercase().contains("eye"),
        "model {model}: the swapped material is {eye_path}"
    );
    // The point of the override: the eyes are not drawn in skin.
    let eye = eye.texture.expect("the eye material has a colour map");
    let skin = skin.texture.expect("the head material has a colour map");
    assert!(
        !std::sync::Arc::ptr_eq(&eye, &skin),
        "model {model}: the eyes are still drawn with the head's own material"
    );
    eprintln!("model {model}: eyes from {eye_path}");
}
