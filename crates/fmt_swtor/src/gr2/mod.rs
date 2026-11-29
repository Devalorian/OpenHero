//! `.gr2` models and skeletons, SWTOR's own geometry container (magic
//! `GAWB`: "BioWare Austin Geometry", version 4.3; not the Granny SDK's
//! format of the same extension). Written from the SWTOR Slicers wiki's
//! "GR2 File Structure" notes, in our own words.
//!
//! All offsets are from the start of the file; strings are zero-terminated.
//!
//! ```text
//! 0x00 "GAWB" | u32 4 | u32 3 | u32 offset of the BNRY (collision) section
//! 0x10 u32 cached offset count | u32 kind (0 model, 1 model with cloth, 2 skeleton)
//!      u16 meshes | u16 materials | u16 bones | u16 attachments | 16 zero bytes
//! 0x30 bounding box (2 x 4 floats)
//! 0x50 u32 offsets: cached offsets | meshes | material names | bones | attachments
//! ```
//!
//! - **Mesh** (40 bytes): name, a float, u16 pieces, u16 used bones, u16
//!   flags, u16 vertex size, u32 vertices, u32 indices, then offsets of its
//!   vertices, pieces, indices and bone list.
//! - **Piece** (48 bytes): first face, face count, material index (-1 for
//!   none), an index, bounding box.
//! - **Vertex**: position (3 floats), then by size: 24 adds 8 bytes of
//!   packed normal/tangent and a half-float UV; 32 adds four bone weights,
//!   four bone indices, normal and tangent (4 bytes each), a UV; 36 and 40
//!   add a second and third UV.
//! - **Indices**: u16, three to a triangle.
//! - **Skeleton bone** (136 bytes): name, parent index (-1 for the root),
//!   two 4x4 matrices, row-major, for row vectors (translation in the last
//!   row): the bone relative to its parent, then the inverse bind matrix.
//!   The bone's world transform is its matrix times its parent's world,
//!   down from the root, and the stored inverse is the inverse of (world x
//!   a half turn about y): `diag(-1, 1, -1)`. Checked on every bone of 24
//!   real skeletons (128 bones) to within 0.001.
//! - **Attachment**: object name, bone name, a 4x4 matrix.
//! - **Mesh bone list**: name and 6 floats per bone the mesh uses.
//!
//! [verify] on real files: how the packed normals and tangents decode (read
//! here as bytes mapped to -1..1), and the bone list's floats.

use std::fmt;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    BadMagic,
    Version(u32, u32),
    Short { at: usize },
    VertexSize(u16),
    Name { at: usize },
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{self:?}")
    }
}

impl std::error::Error for Error {}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Model,
    /// A model with cloth (a `.clo` file goes with it).
    Cloth,
    Skeleton,
    Other(u32),
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Bounds {
    pub min: [f32; 3],
    pub max: [f32; 3],
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Vertex {
    pub position: [f32; 3],
    /// Up to three UV sets; unused ones are zero.
    pub uv: [[f32; 2]; 3],
    /// -1..1; zero where the vertex size has none.
    pub normal: [f32; 3],
    pub tangent: [f32; 4],
    /// Indices into the mesh's bone list, and weights summing to ~1.
    pub bones: [u8; 4],
    pub weights: [f32; 4],
}

#[derive(Debug, Clone, PartialEq)]
pub struct Piece {
    pub first_face: u32,
    pub faces: u32,
    /// Into `Model::materials`.
    pub material: Option<u32>,
    pub bounds: Bounds,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Mesh {
    pub name: String,
    pub vertex_size: u16,
    pub vertices: Vec<Vertex>,
    /// Three to a triangle.
    pub indices: Vec<u16>,
    pub pieces: Vec<Piece>,
    /// Bones this mesh is skinned to, by name (`Vertex::bones` index these).
    pub bones: Vec<String>,
}

/// A mesh's faces that share one material, ready to be drawn on its own:
/// SWTOR splits a model's parts by material, so a floor plate and its lit
/// strip are two pieces of one mesh.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Submesh {
    /// Into `Model::materials`, where the face's piece names one.
    pub material: Option<u32>,
    /// Triangles: three vertex indices each.
    pub indices: Vec<u16>,
}

impl Mesh {
    /// The mesh's faces grouped by the material their piece names, in face
    /// order: consecutive faces of one material become one [`Submesh`]. A
    /// face no piece covers keeps no material, and pieces that are missing,
    /// short or overlapping still draw every face once, in order, so a bad
    /// file loses nothing and draws nothing twice.
    pub fn submeshes(&self) -> Vec<Submesh> {
        let faces = self.indices.len() / 3;
        if faces == 0 {
            return Vec::new();
        }
        let mut material: Vec<Option<u32>> = vec![None; faces];
        for piece in &self.pieces {
            let start = (piece.first_face as usize).min(faces);
            let end = start.saturating_add(piece.faces as usize).min(faces);
            for slot in &mut material[start..end] {
                *slot = piece.material;
            }
        }
        let mut out: Vec<Submesh> = Vec::new();
        for (face, at) in material.into_iter().enumerate() {
            let indices = &self.indices[face * 3..face * 3 + 3];
            match out.last_mut() {
                Some(last) if last.material == at => last.indices.extend_from_slice(indices),
                _ => out.push(Submesh {
                    material: at,
                    indices: indices.to_vec(),
                }),
            }
        }
        out
    }
}

/// A 4x4 matrix, row-major, for row vectors (`v * m`).
pub type Mat4 = [[f32; 4]; 4];

#[derive(Debug, Clone, PartialEq)]
pub struct Bone {
    pub name: String,
    pub parent: Option<u32>,
    /// The bone relative to its parent.
    pub local: Mat4,
    /// The inverse bind matrix, as stored (see the module notes).
    pub inverse_bind: Mat4,
}

/// The half turn about y that stored inverse bind matrices include.
pub const HALF_TURN_Y: Mat4 = [
    [-1.0, 0.0, 0.0, 0.0],
    [0.0, 1.0, 0.0, 0.0],
    [0.0, 0.0, -1.0, 0.0],
    [0.0, 0.0, 0.0, 1.0],
];

pub fn mul(a: &Mat4, b: &Mat4) -> Mat4 {
    let mut out = [[0.0; 4]; 4];
    for i in 0..4 {
        for j in 0..4 {
            out[i][j] = (0..4).map(|k| a[i][k] * b[k][j]).sum();
        }
    }
    out
}

/// A general 4x4 inverse (Gauss-Jordan with pivoting); `None` if singular.
pub fn inverse(m: &Mat4) -> Option<Mat4> {
    let mut a = [[0.0f32; 8]; 4];
    for i in 0..4 {
        a[i][..4].copy_from_slice(&m[i]);
        a[i][4 + i] = 1.0;
    }
    for c in 0..4 {
        let p = (c..4).max_by(|&x, &y| a[x][c].abs().total_cmp(&a[y][c].abs()))?;
        a.swap(c, p);
        let pv = a[c][c];
        if pv.abs() < 1e-12 {
            return None;
        }
        a[c].iter_mut().for_each(|x| *x /= pv);
        for r in 0..4 {
            if r != c {
                let f = a[r][c];
                let row = a[c];
                a[r].iter_mut().zip(row).for_each(|(x, y)| *x -= f * y);
            }
        }
    }
    let mut out = [[0.0; 4]; 4];
    for i in 0..4 {
        out[i].copy_from_slice(&a[i][4..]);
    }
    Some(out)
}

impl Model {
    /// Each bone's world transform: its matrix times its parent's world.
    /// Bones are listed parents first, as the files keep them.
    pub fn world_transforms(&self) -> Vec<Mat4> {
        let mut out: Vec<Mat4> = Vec::with_capacity(self.skeleton.len());
        for b in &self.skeleton {
            let w = match b.parent.and_then(|p| out.get(p as usize)) {
                Some(parent) => mul(&b.local, parent),
                None => b.local,
            };
            out.push(w);
        }
        out
    }

    /// Every bone's world transform with some bones posed: `key` gives a
    /// bone's local turn and offset from its parent (in the skeleton's own
    /// space and unit, as [`crate::jba::Jba::skeleton_pose_at`] gives
    /// them), and bones it has none for keep their rest pose.
    pub fn posed(
        &self,
        key: &dyn Fn(&str) -> Option<(crate::math::Quat, crate::math::V3)>,
    ) -> Vec<Mat4> {
        use crate::math::V3;
        let mut out: Vec<Mat4> = Vec::with_capacity(self.skeleton.len());
        for b in &self.skeleton {
            let local = match key(&b.name) {
                // For row vectors each row is the turned axis.
                Some((q, t)) => {
                    let row = |v: V3, w: f32| [v.x, v.y, v.z, w];
                    [
                        row(q.rotate(V3::X), 0.0),
                        row(q.rotate(V3::Y), 0.0),
                        row(q.rotate(V3::Z), 0.0),
                        row(t, 1.0),
                    ]
                }
                None => b.local,
            };
            let w = match b.parent.and_then(|p| out.get(p as usize)) {
                Some(parent) => mul(&local, parent),
                None => local,
            };
            out.push(w);
        }
        out
    }

    /// The largest difference between a stored inverse bind matrix and the
    /// one the bones' own matrices give: near zero for a well-read skeleton.
    pub fn skeleton_mismatch(&self) -> f32 {
        self.world_transforms()
            .iter()
            .zip(&self.skeleton)
            .filter_map(|(w, b)| {
                let expected = inverse(&mul(w, &HALF_TURN_Y))?;
                Some(
                    expected
                        .iter()
                        .flatten()
                        .zip(b.inverse_bind.iter().flatten())
                        .map(|(x, y)| (x - y).abs())
                        .fold(0.0, f32::max),
                )
            })
            .fold(0.0, f32::max)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Attachment {
    pub name: String,
    pub bone: String,
    pub matrix: [f32; 16],
}

#[derive(Debug, Clone, PartialEq)]
pub struct Model {
    pub kind: Kind,
    pub bounds: Bounds,
    pub meshes: Vec<Mesh>,
    /// Material names, as `.mat` files name them.
    pub materials: Vec<String>,
    /// Filled for a skeleton file.
    pub skeleton: Vec<Bone>,
    pub attachments: Vec<Attachment>,
}

struct R<'a>(&'a [u8]);

impl R<'_> {
    fn bytes(&self, at: usize, n: usize) -> Result<&[u8], Error> {
        self.0.get(at..at + n).ok_or(Error::Short { at })
    }
    fn u16(&self, at: usize) -> Result<u16, Error> {
        Ok(u16::from_le_bytes(self.bytes(at, 2)?.try_into().unwrap()))
    }
    fn u32(&self, at: usize) -> Result<u32, Error> {
        Ok(u32::from_le_bytes(self.bytes(at, 4)?.try_into().unwrap()))
    }
    fn i32(&self, at: usize) -> Result<i32, Error> {
        Ok(self.u32(at)? as i32)
    }
    fn f32(&self, at: usize) -> Result<f32, Error> {
        Ok(f32::from_bits(self.u32(at)?))
    }
    fn f16(&self, at: usize) -> Result<f32, Error> {
        Ok(half(self.u16(at)?))
    }
    fn string(&self, at: usize) -> Result<String, Error> {
        let rest = self.0.get(at..).ok_or(Error::Short { at })?;
        let end = rest
            .iter()
            .position(|b| *b == 0)
            .ok_or(Error::Name { at })?;
        String::from_utf8(rest[..end].to_vec()).map_err(|_| Error::Name { at })
    }
    fn bounds(&self, at: usize) -> Result<Bounds, Error> {
        let f = |i: usize| self.f32(at + i * 4);
        Ok(Bounds {
            min: [f(0)?, f(1)?, f(2)?],
            max: [f(4)?, f(5)?, f(6)?],
        })
    }
}

/// An IEEE half float.
pub fn half(h: u16) -> f32 {
    let sign = if h & 0x8000 != 0 { -1.0 } else { 1.0 };
    let exp = (h >> 10) & 0x1F;
    let frac = (h & 0x3FF) as f32;
    sign * match exp {
        0 => frac * 2f32.powi(-24),
        31 => {
            if frac == 0.0 {
                f32::INFINITY
            } else {
                f32::NAN
            }
        }
        e => (1.0 + frac / 1024.0) * 2f32.powi(e as i32 - 15),
    }
}

/// A packed byte, 0..255, as -1..1.
fn unorm_signed(b: u8) -> f32 {
    b as f32 / 127.5 - 1.0
}

impl Model {
    /// Checks that would catch a misread layout: indices that point past
    /// the vertices, vertices outside the model's own bounds, normals that
    /// aren't about unit length, pieces that don't add up to the mesh.
    /// Empty means it all hangs together.
    pub fn problems(&self) -> Vec<String> {
        let mut out = vec![];
        let slack = 0.01
            + (0..3)
                .map(|i| self.bounds.max[i] - self.bounds.min[i])
                .fold(0.0f32, f32::max)
                * 0.01;
        for m in &self.meshes {
            if let Some(i) = m.indices.iter().find(|i| **i as usize >= m.vertices.len()) {
                out.push(format!(
                    "{}: index {i} past {} vertices",
                    m.name,
                    m.vertices.len()
                ));
            }
            let outside = m
                .vertices
                .iter()
                .filter(|v| {
                    (0..3).any(|i| {
                        v.position[i] < self.bounds.min[i] - slack
                            || v.position[i] > self.bounds.max[i] + slack
                    })
                })
                .count();
            if outside > 0 {
                out.push(format!("{}: {outside} vertices outside the bounds", m.name));
            }
            if m.vertex_size >= 24 {
                let off = m
                    .vertices
                    .iter()
                    .filter(|v| {
                        let l = v.normal.iter().map(|x| x * x).sum::<f32>().sqrt();
                        !(0.9..=1.1).contains(&l)
                    })
                    .count();
                if off * 20 > m.vertices.len() {
                    out.push(format!(
                        "{}: {off} of {} normals not unit length",
                        m.name,
                        m.vertices.len()
                    ));
                }
            }
            let faces: u32 = m.pieces.iter().map(|p| p.faces).sum();
            if faces as usize != m.indices.len() / 3 {
                out.push(format!(
                    "{}: pieces hold {faces} faces, the mesh {}",
                    m.name,
                    m.indices.len() / 3
                ));
            }
            if let Some(p) = m.pieces.iter().find(|p| {
                p.material
                    .is_some_and(|i| i as usize >= self.materials.len())
            }) {
                out.push(format!(
                    "{}: piece material {:?} of {}",
                    m.name,
                    p.material,
                    self.materials.len()
                ));
            }
        }
        out
    }
}

/// The parts of a `.gr2`'s header both readers need.
struct Header {
    kind: Kind,
    meshes: usize,
    materials: usize,
    bones: usize,
    attachments: usize,
    bounds: Bounds,
    mesh_at: usize,
    material_at: usize,
    bones_at: usize,
    attach_at: usize,
}

fn header(r: &R) -> Result<Header, Error> {
    if r.bytes(0, 4)? != b"GAWB" {
        return Err(Error::BadMagic);
    }
    let (major, minor) = (r.u32(4)?, r.u32(8)?);
    if (major, minor) != (4, 3) {
        return Err(Error::Version(major, minor));
    }
    Ok(Header {
        kind: match r.u32(0x14)? {
            0 => Kind::Model,
            1 => Kind::Cloth,
            2 => Kind::Skeleton,
            n => Kind::Other(n),
        },
        meshes: r.u16(0x18)? as usize,
        materials: r.u16(0x1A)? as usize,
        bones: r.u16(0x1C)? as usize,
        attachments: r.u16(0x1E)? as usize,
        bounds: r.bounds(0x30)?,
        mesh_at: r.u32(0x54)? as usize,
        material_at: r.u32(0x58)? as usize,
        bones_at: r.u32(0x5C)? as usize,
        attach_at: r.u32(0x60)? as usize,
    })
}

/// The material names a `.gr2` gives its meshes, read on their own: the
/// count in the header and the name table it points at, and nothing else.
/// A sweep over every area the game names needs these names, and reading
/// [`read`]'s way to them would parse every vertex the areas place.
pub fn materials(file: &[u8]) -> Result<Vec<String>, Error> {
    let r = R(file);
    let header = header(&r)?;
    let mut names = Vec::with_capacity(header.materials.min(64));
    for i in 0..header.materials {
        if header.material_at == 0 {
            break;
        }
        names.push(r.string(r.u32(header.material_at + i * 4)? as usize)?);
    }
    Ok(names)
}

pub fn read(file: &[u8]) -> Result<Model, Error> {
    let r = R(file);
    let header = header(&r)?;
    let materials = materials(file)?;

    let mut skeleton = vec![];
    if header.bones_at != 0 {
        for i in 0..header.bones {
            let at = header.bones_at + i * 136;
            let parent = r.i32(at + 4)?;
            let matrix = |base: usize| -> Result<Mat4, Error> {
                let mut m = [[0f32; 4]; 4];
                for (k, v) in m.iter_mut().flatten().enumerate() {
                    *v = r.f32(base + k * 4)?;
                }
                Ok(m)
            };
            skeleton.push(Bone {
                name: r.string(r.u32(at)? as usize)?,
                parent: (parent >= 0).then_some(parent as u32),
                local: matrix(at + 8)?,
                inverse_bind: matrix(at + 72)?,
            });
        }
    }

    let mut attachments = vec![];
    if header.attach_at != 0 {
        for i in 0..header.attachments {
            let at = header.attach_at + i * 72;
            let mut matrix = [0f32; 16];
            for (k, v) in matrix.iter_mut().enumerate() {
                *v = r.f32(at + 8 + k * 4)?;
            }
            attachments.push(Attachment {
                name: r.string(r.u32(at)? as usize)?,
                bone: r.string(r.u32(at + 4)? as usize)?,
                matrix,
            });
        }
    }

    let mut meshes = Vec::with_capacity(header.meshes);
    if header.mesh_at != 0 {
        for m in 0..header.meshes {
            meshes.push(read_mesh(&r, header.mesh_at + m * 40)?);
        }
    }
    Ok(Model {
        kind: header.kind,
        bounds: header.bounds,
        meshes,
        materials,
        skeleton,
        attachments,
    })
}

fn read_mesh(r: &R, at: usize) -> Result<Mesh, Error> {
    let name = r.string(r.u32(at)? as usize)?;
    let n_pieces = r.u16(at + 8)? as usize;
    let n_used_bones = r.u16(at + 10)? as usize;
    let vertex_size = r.u16(at + 14)?;
    let n_vertices = r.u32(at + 16)? as usize;
    let n_indices = r.u32(at + 20)? as usize;
    let vertices_at = r.u32(at + 24)? as usize;
    let pieces_at = r.u32(at + 28)? as usize;
    let indices_at = r.u32(at + 32)? as usize;
    let bones_at = r.u32(at + 36)? as usize;
    if ![12, 24, 32, 36, 40].contains(&vertex_size) {
        return Err(Error::VertexSize(vertex_size));
    }
    let mut vertices = Vec::with_capacity(n_vertices);
    for i in 0..n_vertices {
        let v = vertices_at + i * vertex_size as usize;
        let mut out = Vertex {
            position: [r.f32(v)?, r.f32(v + 4)?, r.f32(v + 8)?],
            ..Default::default()
        };
        match vertex_size {
            24 => {
                let nt = r.bytes(v + 12, 8)?;
                out.normal = [
                    unorm_signed(nt[0]),
                    unorm_signed(nt[1]),
                    unorm_signed(nt[2]),
                ];
                out.tangent = [
                    unorm_signed(nt[4]),
                    unorm_signed(nt[5]),
                    unorm_signed(nt[6]),
                    unorm_signed(nt[7]),
                ];
                out.uv[0] = [r.f16(v + 20)?, r.f16(v + 22)?];
            }
            32 | 36 | 40 => {
                let w = r.bytes(v + 12, 4)?;
                out.weights = [w[0], w[1], w[2], w[3]].map(|x| x as f32 / 255.0);
                out.bones.copy_from_slice(r.bytes(v + 16, 4)?);
                let n = r.bytes(v + 20, 4)?;
                out.normal = [unorm_signed(n[0]), unorm_signed(n[1]), unorm_signed(n[2])];
                let t = r.bytes(v + 24, 4)?;
                out.tangent = [
                    unorm_signed(t[0]),
                    unorm_signed(t[1]),
                    unorm_signed(t[2]),
                    unorm_signed(t[3]),
                ];
                let sets = (vertex_size as usize - 28) / 4;
                for s in 0..sets {
                    out.uv[s] = [r.f16(v + 28 + s * 4)?, r.f16(v + 30 + s * 4)?];
                }
            }
            _ => {}
        }
        vertices.push(out);
    }
    let mut indices = Vec::with_capacity(n_indices);
    for i in 0..n_indices {
        indices.push(r.u16(indices_at + i * 2)?);
    }
    let mut pieces = Vec::with_capacity(n_pieces);
    for p in 0..n_pieces {
        let at = pieces_at + p * 48;
        let material = r.i32(at + 8)?;
        pieces.push(Piece {
            first_face: r.u32(at)?,
            faces: r.u32(at + 4)?,
            material: (material >= 0).then_some(material as u32),
            bounds: r.bounds(at + 16)?,
        });
    }
    let mut bones = Vec::with_capacity(n_used_bones);
    if bones_at != 0 {
        for b in 0..n_used_bones {
            bones.push(r.string(r.u32(bones_at + b * 28)? as usize)?);
        }
    }
    Ok(Mesh {
        name,
        vertex_size,
        vertices,
        indices,
        pieces,
        bones,
    })
}

#[cfg(test)]
mod tests;
