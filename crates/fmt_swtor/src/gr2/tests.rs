//! Made-up files only: a builder writes the layout `read` expects.

use super::*;

/// Appends bytes, padding to 16 when asked, and remembers string offsets.
struct W(Vec<u8>);

impl W {
    fn at(&self) -> u32 {
        self.0.len() as u32
    }
    fn u16(&mut self, v: u16) {
        self.0.extend(v.to_le_bytes());
    }
    fn u32(&mut self, v: u32) {
        self.0.extend(v.to_le_bytes());
    }
    fn f32(&mut self, v: f32) {
        self.0.extend(v.to_le_bytes());
    }
    fn pad(&mut self) {
        while !self.0.len().is_multiple_of(16) {
            self.0.push(0);
        }
    }
    fn put_u32(&mut self, at: usize, v: u32) {
        self.0[at..at + 4].copy_from_slice(&v.to_le_bytes());
    }
    fn string(&mut self, s: &str) -> u32 {
        let at = self.at();
        self.0.extend(s.as_bytes());
        self.0.push(0);
        at
    }
}

/// 1.0 and 0.5 as half floats.
const HALF_ONE: u16 = 0x3C00;
const HALF_HALF: u16 = 0x3800;

fn header(w: &mut W, kind: u32, meshes: u16, materials: u16, bones: u16, attach: u16) {
    w.0.extend(b"GAWB");
    w.u32(4);
    w.u32(3);
    w.u32(0); // no BNRY section
    w.u32(0);
    w.u32(kind);
    for n in [meshes, materials, bones, attach] {
        w.u16(n);
    }
    w.0.extend([0u8; 16]);
    for v in [-1.0, -1.0, -1.0, 1.0, 1.0, 1.0, 1.0, 1.0] {
        w.f32(v);
    }
    for _ in 0..5 {
        w.u32(0); // offsets, patched below
    }
    w.pad();
}

fn skinned_triangle() -> Vec<u8> {
    let mut w = W(vec![]);
    header(&mut w, 0, 1, 1, 0, 1);
    let mesh = w.at() as usize;
    w.put_u32(0x54, mesh as u32);
    w.0.extend([0u8; 40]);
    w.pad();
    // Vertices: 32 bytes each.
    let verts = w.at();
    for (i, p) in [[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]]
        .iter()
        .enumerate()
    {
        for c in p {
            w.f32(*c);
        }
        w.0.extend([255, 0, 0, 0]); // all weight on the first bone
        w.0.extend([i as u8 % 2, 0, 0, 0]);
        w.0.extend([127, 127, 255, 255]); // normal ~ +z
        w.0.extend([255, 127, 127, 255]); // tangent ~ +x
        w.u16(HALF_HALF);
        w.u16(HALF_ONE);
    }
    w.pad();
    let indices = w.at();
    for i in [0u16, 1, 2] {
        w.u16(i);
    }
    w.pad();
    let pieces = w.at();
    w.u32(0); // first face
    w.u32(1); // faces
    w.u32(0); // material 0
    w.u32(0);
    for v in [0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 0.0, 1.0] {
        w.f32(v);
    }
    let bone_list = w.at();
    let bone_names = [w.at() + 2 * 28, 0];
    let _ = bone_names;
    // Two bone-list rows; names written after.
    let rows = w.at() as usize;
    w.0.extend([0u8; 2 * 28]);
    w.pad();
    let materials = w.at();
    w.u32(0); // patched
    w.pad();
    let attach = w.at();
    w.0.extend([0u8; 72]);
    w.pad();
    // Strings.
    let mesh_name = w.string("triangle");
    let root = w.string("Bip01");
    let hand = w.string("Bip01_RHand");
    let mat = w.string("test_material");
    let blaster = w.string("blaster");
    w.put_u32(rows, root);
    w.put_u32(rows + 28, hand);
    w.put_u32(materials as usize, mat);
    w.put_u32(0x58, materials);
    w.put_u32(attach as usize, blaster);
    w.put_u32(attach as usize + 4, hand);
    for k in 0..16 {
        let v: f32 = if k % 5 == 0 { 1.0 } else { 0.0 };
        w.0[attach as usize + 8 + k * 4..attach as usize + 12 + k * 4]
            .copy_from_slice(&v.to_le_bytes());
    }
    w.put_u32(0x60, attach);
    // The mesh record.
    let m = mesh;
    w.put_u32(m, mesh_name);
    w.0[m + 8..m + 10].copy_from_slice(&1u16.to_le_bytes()); // pieces
    w.0[m + 10..m + 12].copy_from_slice(&2u16.to_le_bytes()); // used bones
    w.0[m + 14..m + 16].copy_from_slice(&32u16.to_le_bytes()); // vertex size
    w.put_u32(m + 16, 3);
    w.put_u32(m + 20, 3);
    w.put_u32(m + 24, verts);
    w.put_u32(m + 28, pieces);
    w.put_u32(m + 32, indices);
    w.put_u32(m + 36, bone_list);
    w.0
}

/// A `.gr2` whose one material name is readable and whose mesh table
/// points past the end of the file: enough for the names, not for a model.
fn material_names_file(material: &str) -> Vec<u8> {
    let mut f = vec![0u8; 0x70];
    f[0..4].copy_from_slice(b"GAWB");
    f[4..8].copy_from_slice(&4u32.to_le_bytes());
    f[8..12].copy_from_slice(&3u32.to_le_bytes());
    f[0x18..0x1a].copy_from_slice(&1u16.to_le_bytes()); // one mesh
    f[0x1a..0x1c].copy_from_slice(&1u16.to_le_bytes()); // one material
    f[0x54..0x58].copy_from_slice(&0x4000_0000u32.to_le_bytes()); // past the end
    let table = f.len() as u32;
    f[0x58..0x5c].copy_from_slice(&table.to_le_bytes());
    f.extend((table + 4).to_le_bytes());
    f.extend(material.as_bytes());
    f.push(0);
    f
}

#[test]
fn material_names_read_without_the_meshes() {
    let file = material_names_file(r"\art\room_a");
    assert_eq!(materials(&file).unwrap(), [r"\art\room_a"]);
    assert!(
        read(&file).is_err(),
        "the mesh table is past the end, so the model does not read"
    );
    assert!(materials(b"nope").is_err(), "a file that is not a model");
}

#[test]
fn reads_a_skinned_mesh() {
    let model = read(&skinned_triangle()).unwrap();
    assert_eq!(model.kind, Kind::Model);
    assert_eq!(model.materials, ["test_material"]);
    let m = &model.meshes[0];
    assert_eq!(m.name, "triangle");
    assert_eq!(m.indices, [0, 1, 2]);
    assert_eq!(m.vertices.len(), 3);
    assert_eq!(m.vertices[1].position, [1.0, 0.0, 0.0]);
    assert_eq!(m.vertices[1].bones[0], 1);
    assert_eq!(m.vertices[0].weights[0], 1.0);
    assert_eq!(m.vertices[0].uv[0], [0.5, 1.0]);
    assert!(m.vertices[0].normal[2] > 0.99);
    assert_eq!(m.pieces[0].material, Some(0));
    assert_eq!(m.bones, ["Bip01", "Bip01_RHand"]);
    assert_eq!(model.attachments[0].bone, "Bip01_RHand");
    assert_eq!(model.attachments[0].matrix[0], 1.0);
    assert!(model.problems().is_empty(), "{:?}", model.problems());
}

#[test]
fn problems_catch_a_misread() {
    let mut model = read(&skinned_triangle()).unwrap();
    model.meshes[0].indices[2] = 9;
    model.meshes[0].vertices[0].position = [50.0, 0.0, 0.0];
    let p = model.problems();
    assert!(p.iter().any(|x| x.contains("index 9")));
    assert!(p.iter().any(|x| x.contains("outside")));
}

#[test]
fn reads_a_skeleton() {
    let s = read(&skeleton_file()).unwrap();
    assert!(s.skeleton_mismatch() < 1e-5, "{}", s.skeleton_mismatch());
    assert_eq!(s.world_transforms()[1][3][1], 2.0);
    assert_eq!(s.kind, Kind::Skeleton);
    assert_eq!(s.skeleton[0].parent, None);
    assert_eq!(s.skeleton[1].parent, Some(0));
    assert_eq!(s.skeleton[1].name, "Bip01_Spine");
}

/// Two bones: the root at the origin and a spine 2 units up.
fn skeleton_file() -> Vec<u8> {
    let mut w = W(vec![]);
    header(&mut w, 2, 0, 0, 2, 0);
    let bones = w.at() as usize;
    w.put_u32(0x5C, bones as u32);
    w.0.extend([0u8; 2 * 136]);
    // Root at the origin; spine 2 units up. Inverse binds as the game
    // stores them: inverse(world x half turn about y).
    let ident: Mat4 = [
        [1.0, 0.0, 0.0, 0.0],
        [0.0, 1.0, 0.0, 0.0],
        [0.0, 0.0, 1.0, 0.0],
        [0.0, 0.0, 0.0, 1.0],
    ];
    let mut up = ident;
    up[3][1] = 2.0;
    let put = |w: &mut W, at: usize, m: &Mat4| {
        for (k, v) in m.iter().flatten().enumerate() {
            w.0[at + k * 4..at + k * 4 + 4].copy_from_slice(&v.to_le_bytes());
        }
    };
    put(&mut w, bones + 8, &ident);
    put(
        &mut w,
        bones + 72,
        &inverse(&mul(&ident, &HALF_TURN_Y)).unwrap(),
    );
    put(&mut w, bones + 136 + 8, &up);
    put(
        &mut w,
        bones + 136 + 72,
        &inverse(&mul(&up, &HALF_TURN_Y)).unwrap(),
    );
    let root = w.string("Bip01");
    let spine = w.string("Bip01_Spine");
    w.put_u32(bones, root);
    w.put_u32(bones + 4, u32::MAX); // -1
    w.put_u32(bones + 136, spine);
    w.put_u32(bones + 140, 0);
    w.0
}

#[test]
fn rejects_other_files() {
    assert_eq!(read(b"RIFF....").unwrap_err(), Error::BadMagic);
    let mut w = W(vec![]);
    header(&mut w, 0, 0, 0, 0, 0);
    w.put_u32(8, 4);
    assert_eq!(read(&w.0).unwrap_err(), Error::Version(4, 4));
}

#[test]
fn half_floats() {
    assert_eq!(half(0x3C00), 1.0);
    assert_eq!(half(0xC000), -2.0);
    assert_eq!(half(0x3555), 0.333_251_95);
}

#[test]
fn posing_with_rest_keys_gives_the_rest_pose_and_turns_carry_down() {
    use crate::math::{Quat, V3};
    let model = read(&skeleton_file()).unwrap();
    let rest_key = |name: &str| {
        let b = model.skeleton.iter().find(|b| b.name == name)?;
        let m = b.local;
        let col = |i: usize| V3::new(m[i][0], m[i][1], m[i][2]);
        Some((
            Quat::from_columns(col(0), col(1), col(2)),
            V3::new(m[3][0], m[3][1], m[3][2]),
        ))
    };
    let rest = model.world_transforms();
    let posed = model.posed(&rest_key);
    for (a, b) in rest.iter().flatten().zip(posed.iter().flatten()) {
        for (x, y) in a.iter().zip(b) {
            assert!((x - y).abs() < 1e-5);
        }
    }
    // Turning the root a quarter about z carries the spine from up to -x.
    let turned = model.posed(&|name: &str| {
        (name == "Bip01").then(|| (Quat::from_axis_degrees(V3::Z, 90.0), V3::ZERO))
    });
    let at = turned[1][3];
    assert!((at[0] + 2.0).abs() < 1e-5 && at[1].abs() < 1e-5, "{at:?}");
}

/// A mesh of three faces, with one vertex per index so a face's indices
/// read back as its own numbers.
fn three_faces(pieces: Vec<Piece>) -> Mesh {
    Mesh {
        name: "floor".into(),
        vertex_size: 24,
        vertices: (0..9)
            .map(|i| Vertex {
                position: [i as f32, 0.0, 0.0],
                ..Default::default()
            })
            .collect(),
        indices: (0..9).collect(),
        pieces,
        bones: vec![],
    }
}

fn piece(first_face: u32, faces: u32, material: Option<u32>) -> Piece {
    Piece {
        first_face,
        faces,
        material,
        bounds: Default::default(),
    }
}

#[test]
fn submeshes_group_faces_by_their_pieces_material() {
    let mesh = three_faces(vec![piece(0, 2, Some(0)), piece(2, 1, Some(1))]);
    let submeshes = mesh.submeshes();
    assert_eq!(submeshes.len(), 2);
    assert_eq!(submeshes[0].material, Some(0));
    assert_eq!(submeshes[0].indices, vec![0, 1, 2, 3, 4, 5]);
    assert_eq!(submeshes[1].material, Some(1));
    assert_eq!(submeshes[1].indices, vec![6, 7, 8]);

    // Neighbouring pieces of one material are one group.
    let joined = three_faces(vec![piece(0, 1, Some(2)), piece(1, 2, Some(2))]);
    let submeshes = joined.submeshes();
    assert_eq!(submeshes.len(), 1);
    assert_eq!(submeshes[0].indices.len(), 9);

    // A mesh with no pieces is one group with no material.
    let bare = three_faces(vec![]).submeshes();
    assert_eq!(bare.len(), 1);
    assert_eq!(bare[0].material, None);
    assert_eq!(bare[0].indices.len(), 9);
}

#[test]
fn submeshes_keep_every_face_once_when_pieces_are_wrong() {
    // The piece starts at face 1 and claims five faces of a three-face mesh.
    let mesh = three_faces(vec![piece(1, 5, Some(0))]);
    let submeshes = mesh.submeshes();
    assert_eq!(submeshes.len(), 2);
    assert_eq!(submeshes[0].material, None, "face 0 lies outside it");
    assert_eq!(submeshes[0].indices, vec![0, 1, 2]);
    assert_eq!(submeshes[1].material, Some(0));
    assert_eq!(submeshes[1].indices, vec![3, 4, 5, 6, 7, 8]);

    // Nothing to draw gives no groups.
    assert!(three_faces(vec![]).with_no_faces().submeshes().is_empty());
}

impl Mesh {
    /// The mesh with its faces removed, for checking the empty case.
    fn with_no_faces(mut self) -> Mesh {
        self.indices.clear();
        self
    }
}
