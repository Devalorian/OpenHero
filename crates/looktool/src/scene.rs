//! A look as triangles: every mesh of every slot in metres, the colour map
//! its material names, and the box the whole thing fills.
//!
//! Nothing here touches OpenGL, so a look can be assembled and checked
//! without a window; [`crate::gl`] uploads what this builds and draws it.
//! The models and textures are read from the player's install, never
//! stored.
//!
//! Every part is drawn where its own vertices put it: a look's meshes are
//! stored in the skeleton's rest pose, which is the figure standing with
//! its face on its neck. Nothing is skinned, so a look stands still, and
//! nothing needs moving to the bone it would ride.

use std::collections::HashMap;
use std::sync::Arc;

use fmt_swtor::appearance::{Appearance, Index, Outfit};
use fmt_swtor::dds::Decoded;
use fmt_swtor::gr2;
use swtor_world::materials::{Alpha, Dye, Library, Resolved};
use swtor_world::spawners::GR2_TO_METRES;
use tor_vfs::Install;

/// A colour map the install holds, decoded.
#[derive(Debug)]
pub struct Texture {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// How one slot's pieces are drawn: the maps and flags of one resolved
/// material, the same ones the viewer turns into a `StandardMaterial`, so
/// both windows draw a look from one description.
#[derive(Debug, Clone, Default)]
pub struct Look {
    pub texture: Option<Arc<Texture>>,
    /// The rotation map unpacked to tangent space, for the shading detail
    /// the colour map alone does not carry.
    pub normal: Option<Arc<Texture>>,
    /// The gloss map as roughness, in its green channel as Bevy reads it.
    pub roughness: Option<Arc<Texture>>,
    /// Opacity below which a texel is not drawn; `None` draws every texel.
    pub cut: Option<f32>,
    /// A blended material: drawn see-through.
    pub blended: bool,
    /// Drawn from both sides.
    pub two_sided: bool,
    /// An `EmissiveOnly` material: drawn unlit at its own brightness.
    pub unlit: bool,
}

/// One slot's faces, ready to upload: every vertex of the model's meshes in
/// metres, wound the way its normals face, with the slot's own colour map.
#[derive(Debug, Clone)]
pub struct Piece {
    /// The slot this piece belongs to (`head`, `chest`, …).
    pub slot: String,
    /// Three floats a vertex, y up, in metres.
    pub positions: Vec<f32>,
    /// Three floats a vertex.
    pub normals: Vec<f32>,
    /// Two floats a vertex: the first texture coordinate set.
    pub uvs: Vec<f32>,
    /// Three indices a triangle, into the vertex lists above.
    pub indices: Vec<u32>,
    pub look: Look,
    /// Drawn a hair's breadth in front of whatever it lies on.
    pub overlay: bool,
}

/// A whole look, and the box it fills.
#[derive(Debug, Default)]
pub struct Scene {
    pub pieces: Vec<Piece>,
    pub min: [f32; 3],
    pub max: [f32; 3],
    /// Slots that could not be drawn, and why, so the window can say which.
    pub notes: Vec<String>,
}

impl Scene {
    /// The middle of the box, which is what the camera orbits.
    pub fn centre(&self) -> [f32; 3] {
        if self.pieces.is_empty() {
            return [0.0, 1.0, 0.0];
        }
        let mut out = [0.0; 3];
        for (axis, value) in out.iter_mut().enumerate() {
            *value = (self.min[axis] + self.max[axis]) * 0.5;
        }
        out
    }

    /// A radius that holds the whole look: the box's half diagonal, never
    /// zero, so a single flat piece still has a camera that can see it.
    pub fn radius(&self) -> f32 {
        if self.pieces.is_empty() {
            return 1.0;
        }
        let mut sum = 0.0;
        for axis in 0..3 {
            let half = (self.max[axis] - self.min[axis]) * 0.5;
            sum += half * half;
        }
        sum.sqrt().max(0.05)
    }

    pub fn is_empty(&self) -> bool {
        self.pieces.is_empty()
    }

    /// Takes a piece and widens the box around it.
    fn add(&mut self, piece: Piece) {
        if self.pieces.is_empty() {
            self.min = [f32::INFINITY; 3];
            self.max = [f32::NEG_INFINITY; 3];
        }
        for at in (0..piece.positions.len()).step_by(3) {
            for axis in 0..3 {
                let value = piece.positions[at + axis];
                self.min[axis] = self.min[axis].min(value);
                self.max[axis] = self.max[axis].max(value);
            }
        }
        self.pieces.push(piece);
    }
}

/// The look an appearance describes, from the indexes already read: one
/// [`Outfit`] naming each slot's mesh, material and attachments. A slot
/// with no index is kept in the outfit's `no_index` rather than guessed at.
pub fn outfit(appearance: &Appearance, indexes: &HashMap<String, Option<Index>>) -> Outfit {
    let found: Vec<Index> = appearance
        .slots
        .iter()
        .filter_map(|slot| indexes.get(&slot.slot).and_then(|index| index.clone()))
        .collect();
    fmt_swtor::appearance::outfit_from(appearance, &found)
}

/// Every piece of a look, read from the install. `library` keeps the
/// decoded materials and textures, so a look that is drawn again, or two
/// slots that share a material, decode each map once.
pub fn build(install: &Install, outfit: &Outfit, library: &mut Library) -> Scene {
    build_with_skin(install, outfit, library, None, &|_| None)
}

/// The same, with the skin a character's own colour slot names painted over
/// the parts the game paints it on.
pub fn build_with_skin(
    install: &Install,
    outfit: &Outfit,
    library: &mut Library,
    skin: Option<[u8; 3]>,
    dye_of: &dyn Fn(&str) -> Option<Dye>,
) -> Scene {
    let mut scene = Scene::default();
    if outfit.parts.is_empty() && !outfit.no_index.is_empty() {
        scene
            .notes
            .push(format!("no index for: {}", outfit.no_index.join(", ")));
    }
    for part in &outfit.parts {
        // A model can swap a material in for one of its own groups: a head
        // keeps its eyes that way, on the group the skin must not draw. An
        // override with index -1 means the model's `defaultMirror` group,
        // which is the eyeballs of every head that uses the short form, so
        // it answers for any group past the first.
        let overrides = &part.overrides;
        let default = part.material.as_deref();
        // The dye a record wears names two colours for this slot, and a
        // recolourable material takes them in place of its own palette.
        let dye = dye_of(&part.slot);
        let mut look_for = |group: Option<u32>| -> Look {
            match chosen_material(group, overrides, default) {
                Some(path) => look_of_dyed(install, library, path, dye),
                None => Look::default(),
            }
        };
        // `OPENHERO_PARTS=1` prints what each slot draws and with what, which
        // is the quickest way to see why a piece is missing from the window.
        let report = std::env::var_os("OPENHERO_PARTS").is_some();
        if report {
            eprintln!(
                "{}: mesh {}, material {}, {} swap(s)",
                part.slot,
                name_of(&part.mesh),
                default.unwrap_or("none"),
                overrides.len()
            );
        }
        let mut files: Vec<&String> = vec![&part.mesh];
        files.extend(part.attachments.iter());
        let mut drawn = 0;
        for path in files {
            let model = match read_model(install, path) {
                Ok(model) => model,
                Err(e) => {
                    scene.notes.push(format!("{}: {e}", part.slot));
                    continue;
                }
            };
            for piece in pieces_with(&model, &part.slot, &mut look_for) {
                if report {
                    eprintln!(
                        "  {}: {} faces, {} vertices, texture {}, cut {}, blended {}, two-sided {}, overlay {}",
                        piece.slot,
                        piece.indices.len() / 3,
                        piece.positions.len() / 3,
                        piece
                            .look
                            .texture
                            .as_ref()
                            .map(|texture| format!("{}x{}", texture.width, texture.height))
                            .unwrap_or_else(|| "none".into()),
                        piece
                            .look
                            .cut
                            .map_or("none".to_string(), |cut| format!("{cut:.2}")),
                        piece.look.blended,
                        piece.look.two_sided,
                        piece.overlay
                    );
                }
                let mut piece = piece;
                if let Some(colour) = skin
                    && SKIN_SLOTS.contains(&part.slot.as_str())
                {
                    piece.look.texture = piece
                        .look
                        .texture
                        .as_ref()
                        .map(|map| Arc::new(tinted(map, colour)));
                }
                scene.add(piece);
                drawn += 1;
            }
        }
        if drawn == 0 {
            scene.notes.push(format!(
                "{}: {} has no faces to draw",
                part.slot,
                name_of(&part.mesh)
            ));
        }
    }
    scene
}

/// The material one of a model's groups draws with: the override that names
/// it, else the short `-1` override for the model's second group, else the
/// part's own material. Every `.gr2` names its groups `default` and
/// `defaultMirror`, and `-1` is the second of those: a head keeps its
/// eyeballs there, and a creature its second skin.
pub(crate) fn chosen_material<'a>(
    group: Option<u32>,
    overrides: &'a [(i32, String)],
    default: Option<&'a str>,
) -> Option<&'a str> {
    group
        .and_then(|at| overrides.iter().find(|(index, _)| *index == at as i32))
        .or_else(|| {
            group
                .filter(|at| *at == 1)
                .and_then(|_| overrides.iter().find(|(index, _)| *index < 0))
        })
        .map(|(_, path)| path.as_str())
        .or(default)
}

/// A model from the install, by path.
pub fn read_model(install: &Install, path: &str) -> Result<gr2::Model, String> {
    let bytes = install
        .read(path)
        .ok_or_else(|| format!("{} is not in the install", name_of(path)))?
        .map_err(|e| e.to_string())?;
    gr2::read(&bytes).map_err(|e| e.to_string())
}

/// The slots the game paints with the character's own skin colour. A head's
/// colour map is painted in one neutral tone and the game puts the chosen
/// skin over it; so are the bare hands.
const SKIN_SLOTS: [&str; 2] = ["head", "hand"];

/// A colour map scaled so that its average becomes `colour`: the skin a
/// record's colour slot names, over the neutral map the art ships. Scaling
/// keeps the map's own work (shading, lips, eyes), which painting it flat
/// would throw away. [verify] the game shifts hue and saturation rather
/// than scaling, and how much of the map it counts as skin.
fn tinted(map: &Texture, colour: [u8; 3]) -> Texture {
    let texels = (map.width as usize) * (map.height as usize);
    let mut rgba = map.rgba.clone();
    if texels > 0 && map.rgba.len() >= texels * 4 {
        // The map's own average is the tone the file was painted in, so the
        // ratio to the chosen colour is the tint.
        let mut sum = [0u64; 3];
        for pixel in map.rgba.as_chunks::<4>().0.iter().take(texels) {
            for axis in 0..3 {
                sum[axis] += pixel[axis] as u64;
            }
        }
        let mut scale = [1.0f32; 3];
        for axis in 0..3 {
            let mean = (sum[axis] as f32 / texels as f32).max(1.0);
            scale[axis] = (colour[axis] as f32 / mean).clamp(0.2, 5.0);
        }
        for pixel in rgba.as_chunks_mut::<4>().0.iter_mut().take(texels) {
            for axis in 0..3 {
                pixel[axis] = ((pixel[axis] as f32 * scale[axis]).round()).clamp(0.0, 255.0) as u8;
            }
        }
    }
    Texture {
        width: map.width,
        height: map.height,
        rgba,
    }
}

/// The slots whose pieces lie on another piece's surface: a face, its hair
/// and its paints are drawn over the head rather than beside it. Drawn
/// exactly where they are, they share the head's depth and fight it, so
/// the renderer draws them a hair's breadth in front.
const OVERLAY_SLOTS: [&str; 5] = ["face", "facehair", "hair", "eyes", "facepaint"];

/// The largest side a look's maps are decoded at. The window shows one
/// figure a few hundred pixels tall, so a finer map than this is wasted
/// bytes and wasted time whenever a slot changes.
const PREVIEW_MAX_SIDE: u32 = 512;

/// How a slot's material draws, from the install. A material the install
/// does not have, or cannot read, leaves the slot its plain colour rather
/// than standing a texture in for it.
pub fn look_of(install: &Install, library: &mut Library, path: &str) -> Look {
    look_of_at(install, library, path, PREVIEW_MAX_SIDE)
}

/// The same, with a dye over the material: a garment worn in the colours a
/// record names rather than the ones its art ships with.
pub fn look_of_dyed(
    install: &Install,
    library: &mut Library,
    path: &str,
    dye: Option<Dye>,
) -> Look {
    match library.capped_maps_dyed(
        install,
        path,
        PREVIEW_MAX_SIDE,
        swtor_world::materials::Maps::All,
        dye,
    ) {
        Some(resolved) => look_from(&resolved),
        None => Look::default(),
    }
}

/// The same, reading only the diffuse map: what a small picture uses, and
/// much cheaper than a full material.
pub fn look_of_thumb(install: &Install, library: &mut Library, path: &str, cap: u32) -> Look {
    let Some(resolved) =
        library.capped_maps(install, path, cap, swtor_world::materials::Maps::Diffuse)
    else {
        return Look::default();
    };
    look_from(&resolved)
}

/// The same, with the colour map decoded no larger than `cap` texels a side.
/// The picker's pictures are 64 texels, so they read their maps far smaller
/// than the big view does; that is most of the difference in how long a
/// picture takes.
pub fn look_of_at(install: &Install, library: &mut Library, path: &str, cap: u32) -> Look {
    let Some(resolved) = library.capped(install, path, cap) else {
        return Look::default();
    };
    look_from(&resolved)
}

fn look_from(resolved: &Resolved) -> Look {
    Look {
        texture: resolved.diffuse.as_deref().map(texture),
        normal: resolved.normal.as_deref().map(texture),
        roughness: resolved.roughness.as_deref().map(texture),
        cut: match resolved.alpha {
            Alpha::Mask(cut) => Some(cut),
            _ => None,
        },
        blended: resolved.alpha == Alpha::Blend,
        two_sided: resolved.two_sided,
        unlit: resolved.unlit,
    }
}

fn texture(decoded: &Decoded) -> Arc<Texture> {
    Arc::new(Texture {
        width: decoded.width,
        height: decoded.height,
        rgba: decoded.rgba.clone(),
    })
}

/// A model's drawn meshes as pieces, all of them drawn with `look`: each
/// run of faces that share a material is one piece, turned the way its
/// normals face. The invisible collision shells are left out.
pub fn pieces_of(model: &gr2::Model, slot: &str, look: &Look) -> Vec<Piece> {
    pieces_with(model, slot, |_| look.clone())
}

/// The same, asking `look_for` for the material of each run of faces: a
/// model's groups do not all draw alike, and a head's eyes are one of the
/// groups its skin material must not draw.
pub fn pieces_with(
    model: &gr2::Model,
    slot: &str,
    mut look_for: impl FnMut(Option<u32>) -> Look,
) -> Vec<Piece> {
    let mut out = Vec::new();
    for mesh in &model.meshes {
        if !swtor_world::models::drawn(mesh) {
            continue;
        }
        for sub in mesh.submeshes() {
            if sub.indices.is_empty() {
                continue;
            }
            let look = look_for(sub.material);
            let counter_clockwise = swtor_world::models::winds(mesh, &sub.indices);
            if let Some(piece) = piece_of(mesh, &sub.indices, slot, &look, counter_clockwise) {
                out.push(piece);
            }
        }
    }
    out
}

/// One run of faces as a piece: the model's vertices in metres, and the
/// faces' indices in the order the renderer draws them.
fn piece_of(
    mesh: &gr2::Mesh,
    indices: &[u16],
    slot: &str,
    look: &Look,
    counter_clockwise: bool,
) -> Option<Piece> {
    let mut positions = Vec::with_capacity(mesh.vertices.len() * 3);
    let mut normals = Vec::with_capacity(mesh.vertices.len() * 3);
    let mut uvs = Vec::with_capacity(mesh.vertices.len() * 2);
    for vertex in &mesh.vertices {
        for axis in 0..3 {
            positions.push(vertex.position[axis] * GR2_TO_METRES);
            normals.push(vertex.normal[axis]);
        }
        uvs.push(vertex.uv[0][0]);
        uvs.push(vertex.uv[0][1]);
    }
    let mut faces = Vec::with_capacity(indices.len());
    for triangle in indices.as_chunks::<3>().0 {
        let [a, b, c] = if counter_clockwise {
            [triangle[0], triangle[1], triangle[2]]
        } else {
            [triangle[0], triangle[2], triangle[1]]
        };
        faces.push(u32::from(a));
        faces.push(u32::from(b));
        faces.push(u32::from(c));
    }
    if faces.is_empty() {
        return None;
    }
    Some(Piece {
        slot: slot.to_string(),
        positions,
        normals,
        uvs,
        indices: faces,
        look: look.clone(),
        overlay: OVERLAY_SLOTS.contains(&slot),
    })
}

/// A file name without its folder, for a line the player reads.
pub fn name_of(path: &str) -> String {
    path.rsplit('/').next().unwrap_or(path).to_string()
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_skin_tint_paints_the_maps_average_the_chosen_colour() {
        use super::*;
        // A head's map, painted in one neutral tone with a dark detail on
        // it: the tint moves the tone and keeps the detail's contrast.
        let map = Texture {
            width: 2,
            height: 1,
            rgba: vec![200, 160, 140, 255, 100, 80, 70, 255],
        };
        let tinted = tinted(&map, [136, 115, 108]);
        // The average was (150, 120, 105), so the scale is about 0.9 and
        // the dark texel keeps its place below the light one.
        assert_eq!(tinted.rgba[..4], [181, 153, 144, 255]);
        assert_eq!(tinted.rgba[4..], [91, 77, 72, 255]);
        assert_eq!((tinted.width, tinted.height), (2, 1));
    }

    #[test]
    fn a_map_with_no_texels_is_left_as_it_is() {
        use super::*;
        let map = Texture {
            width: 0,
            height: 0,
            rgba: vec![],
        };
        assert_eq!(tinted(&map, [136, 115, 108]).rgba, Vec::<u8>::new());
    }

    use super::*;
    use fmt_swtor::gr2::{Mesh, Vertex};

    fn quad(vertex_size: u16) -> Mesh {
        let vertex = |x: f32, y: f32| Vertex {
            position: [x, y, 0.0],
            uv: [[x, y], [0.0; 2], [0.0; 2]],
            normal: [0.0, 0.0, 1.0],
            ..Default::default()
        };
        Mesh {
            name: "quad".into(),
            vertex_size,
            vertices: vec![
                vertex(0.0, 0.0),
                vertex(1.0, 0.0),
                vertex(1.0, 1.0),
                vertex(0.0, 1.0),
            ],
            indices: vec![
                0, 1, 2, // the first triangle
                0, 2, 3, // the second
            ],
            pieces: vec![],
            bones: vec![],
        }
    }

    #[test]
    fn a_quad_becomes_one_piece_in_metres() {
        // Counter-clockwise, as its +z normals say it faces.
        let mesh = quad(32);
        let piece =
            piece_of(&mesh, &mesh.indices, "chest", &Look::default(), true).expect("a quad draws");
        assert_eq!(piece.indices, [0, 1, 2, 0, 2, 3]);
        // A gr2 unit is a tenth of a metre.
        assert_eq!(&piece.positions[..6], &[0.0, 0.0, 0.0, 10.0, 0.0, 0.0]);
        assert_eq!(piece.uvs[..4], [0.0, 0.0, 1.0, 0.0]);
        assert_eq!(piece.positions.len(), 12);
        assert_eq!(piece.normals.len(), 12);
        assert_eq!(piece.uvs.len(), 8);
    }

    #[test]
    fn a_short_override_answers_for_the_mirror_group() {
        let overrides = vec![(-1, "eye.mat".to_string())];
        // The skin keeps its own material; the eyeballs take the short form.
        assert_eq!(
            chosen_material(Some(0), &overrides, Some("skin.mat")),
            Some("skin.mat")
        );
        assert_eq!(
            chosen_material(Some(1), &overrides, Some("skin.mat")),
            Some("eye.mat")
        );
        // A model with more groups keeps its own material on those.
        assert_eq!(
            chosen_material(Some(2), &overrides, Some("skin.mat")),
            Some("skin.mat")
        );
        // A named override still wins over the short form.
        let both = vec![
            (-1, "eye.mat".to_string()),
            (1, "eye_named.mat".to_string()),
        ];
        assert_eq!(
            chosen_material(Some(1), &both, Some("skin.mat")),
            Some("eye_named.mat")
        );
        // Without any override the part's own material is drawn.
        assert_eq!(
            chosen_material(Some(1), &[], Some("skin.mat")),
            Some("skin.mat")
        );
    }

    #[test]
    fn a_face_and_its_hair_are_overlays_and_armour_is_not() {
        let mesh = quad(32);
        let face = piece_of(&mesh, &mesh.indices, "face", &Look::default(), true).unwrap();
        let hair = piece_of(&mesh, &mesh.indices, "hair", &Look::default(), true).unwrap();
        let chest = piece_of(&mesh, &mesh.indices, "chest", &Look::default(), true).unwrap();
        assert!(face.overlay);
        assert!(hair.overlay);
        assert!(!chest.overlay);
    }

    #[test]
    fn a_quad_that_winds_backwards_is_turned_round() {
        let mesh = quad(32);
        let piece =
            piece_of(&mesh, &mesh.indices, "chest", &Look::default(), false).expect("a quad draws");
        assert_eq!(piece.indices, [0, 2, 1, 0, 3, 2]);
    }

    #[test]
    fn the_scene_box_holds_every_piece() {
        let mesh = quad(32);
        let piece = piece_of(&mesh, &mesh.indices, "chest", &Look::default(), true).unwrap();
        let mut scene = Scene::default();
        assert!(scene.is_empty());
        scene.add(piece);
        assert!(!scene.is_empty());
        assert_eq!(scene.min, [0.0, 0.0, 0.0]);
        assert_eq!(scene.max, [10.0, 10.0, 0.0]);
        assert_eq!(scene.centre(), [5.0, 5.0, 0.0]);
        assert!((scene.radius() - 50.0_f32.sqrt()).abs() < 1e-4);
    }

    #[test]
    fn an_empty_scene_still_has_a_place_to_look_at() {
        let scene = Scene::default();
        assert_eq!(scene.centre(), [0.0, 1.0, 0.0]);
        assert_eq!(scene.radius(), 1.0);
    }

    #[test]
    fn a_file_name_loses_its_folder() {
        assert_eq!(name_of("/art/dynamic/head/model/x.gr2"), "x.gr2");
        assert_eq!(name_of("x.gr2"), "x.gr2");
    }
}
