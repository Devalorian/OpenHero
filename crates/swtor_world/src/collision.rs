//! Walking an area: what its placed models are solid with, a capsule that
//! climbs their steps and slides along their walls, and the camera's boom.
//!
//! Everything here is plain maths over triangles, in the space areas place
//! their models in: metres, x right, y up, -z forward (how the area data
//! reads; the viewer's axes are the same). No window is needed, so it is
//! tested on synthetic triangles. Whether it *feels* like SWTOR's own
//! movement is the owner's to judge.
//!
//! The numbers are a SWTOR character's, roughly: 0.35 m round, 1.8 m tall,
//! steps up to 0.45 m, stands on anything up to 45 degrees, gravity
//! 20 m/s². [verify] each against the game.
//!
//! Collision is read from the models an area places: every mesh with
//! triangles, the same geometry the viewer draws. SWTOR's own files may also
//! carry dedicated collision proxies; that the drawn geometry is enough to
//! walk on is [verify] on the ship.

use std::collections::HashMap;
use std::rc::Rc;

use fmt_swtor::gr2;
use fmt_swtor::math::{Quat, V3};

use crate::areas::Placed;
use crate::spawners::{GR2_TO_METRES, placement_turn};

/// A triangle in metres.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Triangle {
    pub a: V3,
    pub b: V3,
    pub c: V3,
}

impl Triangle {
    pub fn new(a: V3, b: V3, c: V3) -> Self {
        Triangle { a, b, c }
    }

    /// The way it faces, or zero when it has no area.
    pub fn normal(&self) -> V3 {
        (self.b - self.a)
            .cross(self.c - self.a)
            .normalized()
            .unwrap_or(V3::ZERO)
    }

    /// The nearest point of the triangle to `p`.
    pub fn closest(&self, p: V3) -> V3 {
        closest_on_triangle(p, self.a, self.b, self.c)
    }

    /// The surface over or under `p`: its height, and how far `p` is from it
    /// in the horizontal plane. `None` when the triangle is edge-on.
    pub fn over(&self, p: V3) -> Option<(f32, f32)> {
        let flat = |v: V3| V3::new(v.x, 0.0, v.z);
        let (a, b, c) = (flat(self.a), flat(self.b), flat(self.c));
        let q = closest_on_triangle(flat(p), a, b, c);
        let [wa, wb, wc] = barycentric(q, a, b, c)?;
        let y = wa * self.a.y + wb * self.b.y + wc * self.c.y;
        Some((y, ((q.x - p.x).powi(2) + (q.z - p.z).powi(2)).sqrt()))
    }

    /// Scaled, turned, then moved, as a placement puts a model.
    pub fn placed(&self, at: V3, turn: Quat, scale: V3) -> Triangle {
        let place = |v: V3| at + turn.rotate(scale_componentwise(v, scale));
        Triangle::new(place(self.a), place(self.b), place(self.c))
    }
}

/// `v` with each axis multiplied by the matching `scale` axis.
fn scale_componentwise(v: V3, scale: V3) -> V3 {
    V3::new(v.x * scale.x, v.y * scale.y, v.z * scale.z)
}

/// A triangle with what the queries reject it by: its bounds and its facing.
#[derive(Debug, Clone, Copy)]
struct Solid {
    tri: Triangle,
    min: V3,
    max: V3,
    normal: V3,
}

impl Solid {
    fn new(tri: Triangle) -> Option<Solid> {
        let normal = tri.normal();
        if normal == V3::ZERO {
            return None;
        }
        Some(Solid {
            tri,
            min: least(tri.a, least(tri.b, tri.c)),
            max: greatest(tri.a, greatest(tri.b, tri.c)),
            normal,
        })
    }

    /// Whether a sphere of radius `r` at `p` is anywhere near the bounds.
    fn near(&self, p: V3, r: f32) -> bool {
        p.x >= self.min.x - r
            && p.x <= self.max.x + r
            && p.y >= self.min.y - r
            && p.y <= self.max.y + r
            && p.z >= self.min.z - r
            && p.z <= self.max.z + r
    }

    /// How much like ground it is: 1 flat, 0 a wall.
    fn upright(&self) -> f32 {
        self.normal.y.abs()
    }

    /// Low enough to step onto rather than be stopped by.
    fn steppable(&self, feet: f32, step: f32) -> bool {
        self.max.y <= feet + step
    }
}

fn least(a: V3, b: V3) -> V3 {
    V3::new(a.x.min(b.x), a.y.min(b.y), a.z.min(b.z))
}

fn greatest(a: V3, b: V3) -> V3 {
    V3::new(a.x.max(b.x), a.y.max(b.y), a.z.max(b.z))
}

/// The side of one cell of [`Collision`]'s fine triangle grid, in metres.
const CELL: f32 = 2.0;

/// The side of one cell of [`Collision`]'s coarse placed-model grid, in metres.
const INSTANCE_CELL: f32 = 16.0;

/// One placed model's transform and world AABB on the ground plane, referencing
/// its shared local-space triangle list in `Collision::models`. Its world
/// triangles are only expanded on demand when a query enters its bounding box.
#[derive(Clone, Debug)]
struct PlacedCollider {
    min_x: f32,
    max_x: f32,
    min_z: f32,
    max_z: f32,
    model_idx: u32,
    origin: V3,
    turn: Quat,
    scale: V3,
}

impl PlacedCollider {
    fn overlaps_xz(&self, low: (f32, f32), high: (f32, f32)) -> bool {
        self.max_x >= low.0 && self.min_x <= high.0 && self.max_z >= low.1 && self.min_z <= high.1
    }
}

fn instance_cell_of(x: f32, z: f32) -> (i32, i32) {
    (
        (x / INSTANCE_CELL).floor() as i32,
        (z / INSTANCE_CELL).floor() as i32,
    )
}

fn local_bounds(triangles: &[Triangle]) -> Option<(V3, V3)> {
    let first = triangles.first()?;
    let mut lo = least(first.a, least(first.b, first.c));
    let mut hi = greatest(first.a, greatest(first.b, first.c));
    for t in &triangles[1..] {
        lo = least(lo, least(t.a, least(t.b, t.c)));
        hi = greatest(hi, greatest(t.a, greatest(t.b, t.c)));
    }
    Some((lo, hi))
}

fn world_aabb_xz(lo: V3, hi: V3, origin: V3, turn: Quat, scale: V3) -> (f32, f32, f32, f32) {
    let xs = [lo.x, hi.x];
    let ys = [lo.y, hi.y];
    let zs = [lo.z, hi.z];
    let (mut min_x, mut max_x) = (f32::INFINITY, f32::NEG_INFINITY);
    let (mut min_z, mut max_z) = (f32::INFINITY, f32::NEG_INFINITY);
    for x in xs {
        for y in ys {
            for z in zs {
                let p = origin + turn.rotate(V3::new(x * scale.x, y * scale.y, z * scale.z));
                min_x = min_x.min(p.x);
                max_x = max_x.max(p.x);
                min_z = min_z.min(p.z);
                max_z = max_z.max(p.z);
            }
        }
    }
    (min_x, max_x, min_z, max_z)
}

/// One terrain heightmap tile stored as a compact 64x64 height grid for O(1)
/// ground and camera queries without inserting millions of terrain triangles
/// into the prop collision hash map.
#[derive(Clone, Debug)]
struct HeightTile {
    min_x: f32,
    max_x: f32,
    min_z: f32,
    max_z: f32,
    origin: V3,
    turn: Quat,
    inv_turn: Quat,
    scale: V3,
    /// The grid point that sits on the tile's position
    /// (`terrain::grid_centre`): tiles are centred on their instance.
    centre: (f32, f32),
    /// Row-major `j * 64 + i` heights in game units (`f32::NAN` when absent).
    heights: Vec<f32>,
}

impl HeightTile {
    fn from_placed(placed: &crate::terrain::PlacedTile) -> Option<Self> {
        let (low, high) = placed.bounds()?;
        let side = usize::from(fmt_swtor::hms::GRID_SIDE);
        let mut heights = vec![f32::NAN; side * side];
        if let Some(f) = &placed.tile.field {
            // The heightfield is the terrain (see `terrain::PlacedTile`), so
            // walking follows the surface that is drawn. A hole stays absent.
            for y in 0..f.depth.min(side) {
                for x in 0..f.width.min(side) {
                    // A point is ground when any cell it is a corner of is
                    // drawn; a cell is named by its low corner.
                    let solid = [(x, y), (x.wrapping_sub(1), y), (x, y.wrapping_sub(1)), (x.wrapping_sub(1), y.wrapping_sub(1))]
                        .iter()
                        .any(|&(cx, cy)| cx + 1 < f.width && cy + 1 < f.depth && f.is_solid(cx, cy));
                    if solid {
                        heights[y * side + x] = f.height(x, y);
                    }
                }
            }
        } else {
            for s in &placed.tile.samples {
                let (i, j) = (usize::from(s.i), usize::from(s.j));
                if i < side && j < side && s.height.is_finite() {
                    heights[j * side + i] = s.height;
                }
            }
        }
        Some(HeightTile {
            min_x: low.x,
            max_x: high.x,
            min_z: low.z,
            max_z: high.z,
            origin: V3::from_array(placed.position),
            turn: placed.turn,
            inv_turn: placed.turn.inverse(),
            scale: V3::from_array(placed.scale),
            centre: placed.grid_centre(),
            heights,
        })
    }

    /// Samples world height and surface uprightness (`normal.y.abs()`) under
    /// `(x, z)`, returning `None` outside this tile's populated cells.
    fn sample(&self, p: V3) -> Option<(f32, f32)> {
        if p.x < self.min_x || p.x > self.max_x || p.z < self.min_z || p.z > self.max_z {
            return None;
        }
        if self.scale.x.abs() < 1e-6 || self.scale.z.abs() < 1e-6 {
            return None;
        }
        let step_m = fmt_swtor::hms::SAMPLE_SPACING * GR2_TO_METRES;
        let rel = self.inv_turn.rotate(p - self.origin);
        let ux = rel.x / self.scale.x;
        let uz = rel.z / self.scale.z;
        let gi = ux / step_m + self.centre.0;
        let gj = uz / step_m + self.centre.1;
        let side = usize::from(fmt_swtor::hms::GRID_SIDE);
        let max_coord = (side - 1) as f32;
        if gi < 0.0 || gj < 0.0 || gi > max_coord || gj > max_coord {
            return None;
        }
        let i0 = (gi.floor() as usize).min(side - 2);
        let j0 = (gj.floor() as usize).min(side - 2);
        let fi = (gi - i0 as f32).clamp(0.0, 1.0);
        let fj = (gj - j0 as f32).clamp(0.0, 1.0);
        let h00 = self.heights[j0 * side + i0];
        let h10 = self.heights[j0 * side + (i0 + 1)];
        let h01 = self.heights[(j0 + 1) * side + i0];
        let h11 = self.heights[(j0 + 1) * side + (i0 + 1)];
        let (h, dh_di, dh_dj) = if fi + fj <= 1.0 {
            if !(h00.is_finite() && h10.is_finite() && h01.is_finite()) {
                return None;
            }
            let dh_i = h10 - h00;
            let dh_j = h01 - h00;
            (h00 + fi * dh_i + fj * dh_j, dh_i, dh_j)
        } else {
            if !(h11.is_finite() && h10.is_finite() && h01.is_finite()) {
                return None;
            }
            let dh_i = h11 - h01;
            let dh_j = h11 - h10;
            (
                h11 + (1.0 - fi) * (h01 - h11) + (1.0 - fj) * (h10 - h11),
                dh_i,
                dh_j,
            )
        };
        let local_m = V3::new(
            ux * self.scale.x,
            h * GR2_TO_METRES * self.scale.y,
            uz * self.scale.z,
        );
        let world = self.origin + self.turn.rotate(local_m);
        let dy_dx = (dh_di * GR2_TO_METRES * self.scale.y) / (step_m * self.scale.x);
        let dy_dz = (dh_dj * GR2_TO_METRES * self.scale.y) / (step_m * self.scale.z);
        let normal = self
            .turn
            .rotate(V3::new(-dy_dx, 1.0, -dy_dz))
            .normalized()
            .unwrap_or(V3::Y);
        Some((world.y, normal.y.abs()))
    }
}

/// Everything solid in an area: the triangles of every model placed in it,
/// plus any terrain heightmap tiles, in world metres.
///
/// A grid of 2 m cells across the ground plane (x and z) lists the triangles
/// whose bounds reach into each cell, so a query tests only the triangles
/// near it. The Jedi Knight's ship has 141,774 triangles. Testing all of them
/// for every query cost about 20 ms of processor time a frame, because the
/// camera's boom alone asks about 40 times a check.
/// Lazily expanded world triangles for one placed model instance, indexed by a
/// local 2-metre cell grid whenever the instance has more than 32 triangles so
/// huge room shells (tens of thousands of triangles) are queried in O(1) per
/// frame instead of linearly scanned.
#[derive(Debug)]
struct InstanceSolids {
    solids: Vec<Solid>,
    cells: HashMap<(i32, i32), Vec<u32>>,
}

impl InstanceSolids {
    fn build(tris: &[Triangle], origin: V3, turn: Quat, scale: V3) -> Self {
        let solids: Vec<Solid> = tris
            .iter()
            .filter_map(|t| Solid::new(t.placed(origin, turn, scale)))
            .collect();
        let mut cells: HashMap<(i32, i32), Vec<u32>> = HashMap::default();
        if solids.len() > 32 {
            for (i, s) in solids.iter().enumerate() {
                let (x0, z0) = cell_of(s.min.x, s.min.z);
                let (x1, z1) = cell_of(s.max.x, s.max.z);
                for x in x0..=x1 {
                    for z in z0..=z1 {
                        cells.entry((x, z)).or_default().push(i as u32);
                    }
                }
            }
        }
        InstanceSolids { solids, cells }
    }

    fn collect_near(&self, low: (f32, f32), high: (f32, f32), out: &mut Vec<Solid>) {
        if self.cells.is_empty() {
            for s in &self.solids {
                if s.max.x >= low.0 && s.min.x <= high.0 && s.max.z >= low.1 && s.min.z <= high.1 {
                    out.push(*s);
                }
            }
            return;
        }
        let (x0, z0) = cell_of(low.0, low.1);
        let (x1, z1) = cell_of(high.0, high.1);
        let mut found: Vec<u32> = Vec::new();
        for x in x0..=x1 {
            for z in z0..=z1 {
                if let Some(list) = self.cells.get(&(x, z)) {
                    found.extend_from_slice(list);
                }
            }
        }
        found.sort_unstable();
        found.dedup();
        for i in found {
            let s = self.solids[i as usize];
            if s.max.x >= low.0 && s.min.x <= high.0 && s.max.z >= low.1 && s.min.z <= high.1 {
                out.push(s);
            }
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Collision {
    solids: Vec<Solid>,
    cells: HashMap<(i32, i32), Vec<u32>>,
    models: Vec<Vec<Triangle>>,
    instances: Vec<PlacedCollider>,
    instance_cells: HashMap<(i32, i32), Vec<u32>>,
    total_instance_tris: usize,
    /// Lazily expanded world triangles (with per-instance 2 m cell grids for
    /// large shells) keyed by `PlacedCollider` index.
    cached_instances:
        std::sync::Arc<std::sync::Mutex<HashMap<u32, std::sync::Arc<InstanceSolids>>>>,
    terrain: Vec<HeightTile>,
}

impl Collision {
    pub fn is_empty(&self) -> bool {
        self.solids.is_empty() && self.instances.is_empty() && self.terrain.is_empty()
    }

    pub fn len(&self) -> usize {
        self.solids.len() + self.total_instance_tris
    }

    pub fn terrain_tile_count(&self) -> usize {
        self.terrain.len()
    }

    /// Adds decoded `.hms` terrain tiles as O(1) heightfield colliders.
    pub fn add_terrain_tiles(&mut self, tiles: &[crate::terrain::PlacedTile]) {
        for tile in tiles {
            if let Some(ht) = HeightTile::from_placed(tile) {
                self.terrain.push(ht);
            }
        }
    }

    fn terrain_height_at(&self, p: V3) -> Option<(f32, f32)> {
        let mut best: Option<(f32, f32)> = None;
        for tile in &self.terrain {
            if let Some((y, upright)) = tile.sample(p)
                && best.is_none_or(|(by, _)| y > by)
            {
                best = Some((y, upright));
            }
        }
        best
    }

    pub fn from_triangles(triangles: impl IntoIterator<Item = Triangle>) -> Self {
        let mut out = Collision::default();
        out.add_triangles(triangles);
        out
    }

    pub fn add_triangles(&mut self, triangles: impl IntoIterator<Item = Triangle>) {
        for solid in triangles.into_iter().filter_map(Solid::new) {
            let index = self.solids.len() as u32;
            let (x0, z0) = cell_of(solid.min.x, solid.min.z);
            let (x1, z1) = cell_of(solid.max.x, solid.max.z);
            for x in x0..=x1 {
                for z in z0..=z1 {
                    self.cells.entry((x, z)).or_default().push(index);
                }
            }
            self.solids.push(solid);
        }
    }

    /// The triangles whose cells reach the box from `low` to `high` on the
    /// ground plane, each once, in the order they were added. That order
    /// keeps a query's answer the same as a test of every triangle.
    fn near_box(&self, low: (f32, f32), high: (f32, f32)) -> Vec<Solid> {
        let mut out: Vec<Solid> = Vec::new();
        if !self.solids.is_empty() {
            let (x0, z0) = cell_of(low.0, low.1);
            let (x1, z1) = cell_of(high.0, high.1);
            let mut found: Vec<u32> = Vec::new();
            for x in x0..=x1 {
                for z in z0..=z1 {
                    if let Some(list) = self.cells.get(&(x, z)) {
                        found.extend_from_slice(list);
                    }
                }
            }
            found.sort_unstable();
            found.dedup();
            out.extend(found.iter().map(|&i| self.solids[i as usize]));
        }
        if !self.instances.is_empty() {
            let (x0, z0) = instance_cell_of(low.0, low.1);
            let (x1, z1) = instance_cell_of(high.0, high.1);
            let mut inst_ids: Vec<u32> = Vec::new();
            for x in x0..=x1 {
                for z in z0..=z1 {
                    if let Some(list) = self.instance_cells.get(&(x, z)) {
                        inst_ids.extend_from_slice(list);
                    }
                }
            }
            inst_ids.sort_unstable();
            inst_ids.dedup();
            for id in inst_ids {
                let inst = &self.instances[id as usize];
                if !inst.overlaps_xz(low, high) {
                    continue;
                }
                let solids = self.instance_solids(id);
                solids.collect_near(low, high, &mut out);
            }
        }
        out
    }

    fn instance_solids(&self, id: u32) -> std::sync::Arc<InstanceSolids> {
        if let Some(hit) = self.cached_instances.lock().unwrap().get(&id).cloned() {
            return hit;
        }
        let inst = &self.instances[id as usize];
        let tris = &self.models[inst.model_idx as usize];
        let built = InstanceSolids::build(tris, inst.origin, inst.turn, inst.scale);
        let arc = std::sync::Arc::new(built);
        let mut cache = self.cached_instances.lock().unwrap();
        // Bound the lazy cache to keep memory modest during long exploration.
        if cache.len() >= 1024 {
            cache.clear();
        }
        cache.insert(id, arc.clone());
        arc
    }

    /// The triangles near a circle of `radius` round `p` on the ground plane.
    fn near(&self, p: V3, radius: f32) -> Vec<Solid> {
        self.near_box((p.x - radius, p.z - radius), (p.x + radius, p.z + radius))
    }

    /// Adds a model's own triangles as one placement puts them: scaled,
    /// turned, then moved.
    pub fn add_placed(&mut self, triangles: &[Triangle], at: V3, turn: Quat, scale: V3) {
        self.add_triangles(triangles.iter().map(|t| t.placed(at, turn, scale)));
    }

    /// An area's collision: every model it placed, read once however many
    /// times it is placed, each instance where the area puts it (see
    /// [`crate::areas::area_models`]). The viewer and `tor walk` both walk
    /// this, so they walk the same world.
    pub fn from_placed(placed: &[Placed]) -> Self {
        let refs: Vec<&Placed> = placed.iter().collect();
        Self::from_placed_refs(&refs)
    }

    /// Builds collision from placed model references without cloning `Placed`
    /// structs, extracting triangles from unique models in parallel.
    pub fn from_placed_refs(placed: &[&Placed]) -> Self {
        let mut unique: Vec<&gr2::Model> = Vec::new();
        let mut index_of: HashMap<*const gr2::Model, usize> = HashMap::default();
        for p in placed {
            let ptr = Rc::as_ptr(&p.model);
            index_of.entry(ptr).or_insert_with(|| {
                let idx = unique.len();
                unique.push(&*p.model);
                idx
            });
        }
        let n = unique.len();
        let workers = std::thread::available_parallelism()
            .map(|p| p.get())
            .unwrap_or(4)
            .min(n.max(1));
        let model_tris: Vec<Vec<Triangle>> = if workers <= 1 || n <= 4 {
            unique.iter().map(|m| from_model(m)).collect()
        } else {
            let next = std::sync::atomic::AtomicUsize::new(0);
            let mut slots: Vec<Option<Vec<Triangle>>> = vec![None; n];
            let per_worker = std::thread::scope(|scope| {
                let mut handles = Vec::with_capacity(workers);
                for _ in 0..workers {
                    handles.push(scope.spawn(|| {
                        let mut out = Vec::new();
                        loop {
                            let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                            if i >= n {
                                break;
                            }
                            out.push((i, from_model(unique[i])));
                        }
                        out
                    }));
                }
                handles
                    .into_iter()
                    .flat_map(|h| h.join().unwrap_or_default())
                    .collect::<Vec<_>>()
            });
            for (i, tris) in per_worker {
                slots[i] = Some(tris);
            }
            slots.into_iter().map(|t| t.expect("triangles")).collect()
        };
        let model_bounds: Vec<Option<(V3, V3)>> =
            model_tris.iter().map(|t| local_bounds(t)).collect();
        let mut instances = Vec::with_capacity(placed.len());
        let mut instance_cells: HashMap<(i32, i32), Vec<u32>> = HashMap::default();
        let mut total_instance_tris = 0usize;
        for p in placed {
            let model_idx = index_of[&Rc::as_ptr(&p.model)];
            let Some((lo, hi)) = model_bounds[model_idx] else {
                continue;
            };
            let origin = V3::from_array(p.position);
            let turn = placement_turn(p.rotation);
            let scale = V3::from_array(p.scale);
            let (min_x, max_x, min_z, max_z) = world_aabb_xz(lo, hi, origin, turn, scale);
            let id = instances.len() as u32;
            let (cx0, cz0) = instance_cell_of(min_x, min_z);
            let (cx1, cz1) = instance_cell_of(max_x, max_z);
            for cx in cx0..=cx1 {
                for cz in cz0..=cz1 {
                    instance_cells.entry((cx, cz)).or_default().push(id);
                }
            }
            total_instance_tris += model_tris[model_idx].len();
            instances.push(PlacedCollider {
                min_x,
                max_x,
                min_z,
                max_z,
                model_idx: model_idx as u32,
                origin,
                turn,
                scale,
            });
        }
        Collision {
            solids: Vec::new(),
            cells: HashMap::default(),
            models: model_tris,
            instances,
            instance_cells,
            total_instance_tris,
            cached_instances: Default::default(),
            terrain: Vec::new(),
        }
    }

    /// One tick for a standing capsule. `horizontal` is the step the body
    /// wanted in the plane, in metres; walls push it back, low ledges lift
    /// it, and gravity holds it to the floor (or drops it off an edge).
    pub fn step(&self, body: &Body, motion: &mut Motion, horizontal: V3, dt: f32) {
        let dt = dt.clamp(0.0, 0.1);
        motion.feet.x += horizontal.x;
        motion.feet.z += horizontal.z;
        if self.is_empty() {
            motion.grounded = false;
            return;
        }
        self.push_out(body, &mut motion.feet);
        let floor = self.floor_under(motion.feet, body);
        // Standing: stepping up, or following the floor down a step.
        if motion.grounded
            && let Some(y) = floor
            && motion.feet.y - y <= body.step + LIP
        {
            motion.feet.y = y;
            motion.velocity_y = 0.0;
            return;
        }
        // In the air (or off an edge): gravity, then whatever it lands on.
        motion.grounded = false;
        motion.velocity_y = (motion.velocity_y - body.gravity * dt).max(-TERMINAL);
        motion.feet.y += motion.velocity_y * dt;
        if let Some(y) = floor
            && motion.feet.y <= y + LIP
        {
            motion.feet.y = y;
            motion.velocity_y = 0.0;
            motion.grounded = true;
        }
    }

    /// Where a camera looking along `forward` can stand: the boom from
    /// `focus` backwards, pulled in to the first geometry in its way. With
    /// no room left it stands in the character's head instead.
    pub fn camera(&self, focus: V3, forward: V3, wanted: f32, radius: f32) -> Shot {
        let back = -forward;
        let stride = (radius * 0.5).max(0.05);
        let mut free = wanted;
        let end = focus + back * wanted;
        let nearby = self.near_box(
            (focus.x.min(end.x) - radius, focus.z.min(end.z) - radius),
            (focus.x.max(end.x) + radius, focus.z.max(end.z) + radius),
        );
        let mut t = 0.0;
        while t <= wanted {
            let probe = focus + back * t;
            let hit_terrain = self
                .terrain_height_at(probe)
                .is_some_and(|(y, _)| probe.y < y + radius);
            if hit_terrain || blocked(&nearby, probe, radius) {
                free = (t - stride).max(0.0);
                break;
            }
            t += stride;
        }
        if free < FIRST_PERSON {
            Shot {
                eye: focus,
                look: focus + forward,
                first_person: true,
            }
        } else {
            let eye = focus + back * free;
            Shot {
                eye,
                look: eye + forward,
                first_person: false,
            }
        }
    }

    /// Finds a walkable 3D path from `start` to `goal` over this area's
    /// collision geometry using A* over a `(1.5 m, 0.75 m, 1.5 m)` grid.
    ///
    /// Every candidate edge is validated with the same [`Self::step`] capsule
    /// sweep the player uses, so the returned waypoints stay grounded, climb
    /// stairs and ramps, route around walls, and never step off ledges.
    pub fn find_path(
        &self,
        body: &Body,
        start: V3,
        goal: V3,
        max_expansions: usize,
    ) -> Option<Vec<V3>> {
        use std::cmp::Ordering;
        use std::collections::BinaryHeap;

        if self.solids.is_empty() && self.instances.is_empty() {
            return Some(vec![goal]);
        }

        const STEP: f32 = 1.5;
        const Y_STEP: f32 = 0.75;
        const GOAL_XY: f32 = 2.2;
        const GOAL_Y: f32 = 1.8;

        #[derive(Clone, Copy, PartialEq)]
        struct Node {
            f: f32,
            g: f32,
            key: (i32, i32, i32),
            pos: V3,
        }
        impl Eq for Node {}
        impl Ord for Node {
            fn cmp(&self, other: &Self) -> Ordering {
                other
                    .f
                    .total_cmp(&self.f)
                    .then_with(|| other.g.total_cmp(&self.g))
            }
        }
        impl PartialOrd for Node {
            fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
                Some(self.cmp(other))
            }
        }

        let key_of = |p: V3| -> (i32, i32, i32) {
            (
                (p.x / STEP).round() as i32,
                (p.y / Y_STEP).round() as i32,
                (p.z / STEP).round() as i32,
            )
        };
        let heuristic = |p: V3| -> f32 {
            let dx = goal.x - p.x;
            let dy = goal.y - p.y;
            let dz = goal.z - p.z;
            (dx * dx + dy * dy + dz * dz).sqrt() * 1.15
        };

        let start_y = self.floor_under(start, body).unwrap_or(start.y);
        let start_pos = V3::new(start.x, start_y, start.z);
        let start_key = key_of(start_pos);

        let mut open = BinaryHeap::new();
        let mut best_g: HashMap<(i32, i32, i32), f32> = HashMap::new();
        let mut parent: HashMap<(i32, i32, i32), (i32, i32, i32)> = HashMap::new();
        let mut pos_of: HashMap<(i32, i32, i32), V3> = HashMap::new();

        best_g.insert(start_key, 0.0);
        pos_of.insert(start_key, start_pos);
        open.push(Node {
            f: heuristic(start_pos),
            g: 0.0,
            key: start_key,
            pos: start_pos,
        });

        let dirs: [(i32, i32); 8] = [
            (1, 0),
            (-1, 0),
            (0, 1),
            (0, -1),
            (1, 1),
            (1, -1),
            (-1, 1),
            (-1, -1),
        ];

        let mut expansions = 0usize;
        let mut reached: Option<(i32, i32, i32)> = None;

        while let Some(cur) = open.pop() {
            if cur.g > *best_g.get(&cur.key).unwrap_or(&f32::INFINITY) + 1e-4 {
                continue;
            }
            let hxy = ((goal.x - cur.pos.x).powi(2) + (goal.z - cur.pos.z).powi(2)).sqrt();
            if hxy <= GOAL_XY && (goal.y - cur.pos.y).abs() <= GOAL_Y {
                reached = Some(cur.key);
                break;
            }
            expansions += 1;
            if expansions > max_expansions {
                break;
            }

            for (dx, dz) in dirs {
                let target_x = (cur.key.0 + dx) as f32 * STEP;
                let target_z = (cur.key.2 + dz) as f32 * STEP;
                let step_vec = V3::new(target_x - cur.pos.x, 0.0, target_z - cur.pos.z);
                let mut probe = Motion {
                    feet: cur.pos,
                    velocity_y: 0.0,
                    grounded: true,
                };
                let sub = 8;
                let micro = V3::new(step_vec.x / sub as f32, 0.0, step_vec.z / sub as f32);
                let mut stayed_grounded = true;
                for _ in 0..sub {
                    self.step(body, &mut probe, micro, 0.05);
                    if !probe.grounded {
                        stayed_grounded = false;
                        break;
                    }
                }
                if !stayed_grounded {
                    continue;
                }
                let err_xy =
                    ((probe.feet.x - target_x).powi(2) + (probe.feet.z - target_z).powi(2)).sqrt();
                if err_xy > 0.55 || (probe.feet.y - cur.pos.y).abs() > 1.3 {
                    continue;
                }
                let next_key = key_of(probe.feet);
                if next_key == cur.key {
                    continue;
                }
                let cost = (probe.feet - cur.pos).length();
                let next_g = cur.g + cost;
                if next_g + 1e-4 < *best_g.get(&next_key).unwrap_or(&f32::INFINITY) {
                    best_g.insert(next_key, next_g);
                    parent.insert(next_key, cur.key);
                    pos_of.insert(next_key, probe.feet);
                    open.push(Node {
                        f: next_g + heuristic(probe.feet),
                        g: next_g,
                        key: next_key,
                        pos: probe.feet,
                    });
                }
            }
        }

        let end_key = reached?;
        let mut raw = Vec::new();
        let mut k = end_key;
        while k != start_key {
            if let Some(&p) = pos_of.get(&k) {
                raw.push(p);
            }
            k = *parent.get(&k)?;
        }
        raw.reverse();
        if raw
            .last()
            .is_none_or(|last| ((last.x - goal.x).powi(2) + (last.z - goal.z).powi(2)).sqrt() > 0.5)
        {
            raw.push(goal);
        }

        // Simplify collinear horizontal waypoints on the same deck.
        let mut smooth: Vec<V3> = Vec::with_capacity(raw.len());
        for pt in raw {
            if smooth.len() >= 2 {
                let a = smooth[smooth.len() - 2];
                let b = smooth[smooth.len() - 1];
                let d1 = V3::new(b.x - a.x, 0.0, b.z - a.z);
                let d2 = V3::new(pt.x - b.x, 0.0, pt.z - b.z);
                let l1 = d1.length();
                let l2 = d2.length();
                if l1 > 1e-3 && l2 > 1e-3 {
                    let dot = (d1.x * d2.x + d1.z * d2.z) / (l1 * l2);
                    if dot > 0.995 && (b.y - a.y).abs() < 0.2 && (pt.y - b.y).abs() < 0.2 {
                        smooth.pop();
                    }
                }
            }
            smooth.push(pt);
        }
        Some(smooth)
    }

    /// Where a spawn point's feet should stand. A spawn point need not sit
    /// exactly on the ground, and the step's floor search only looks a step
    /// above the feet, so one a little under a floor would drop through the
    /// world. (The 4.5 m drop first seen at `story_flashpoint_tython`'s
    /// arrival was terrain placed from its tile corner; centred, the arrival
    /// stands 1.6 m above the ground.) A point with a floor
    /// at or a little below it stays where it is (most areas, and every
    /// interior checked). Otherwise the feet go up onto the nearest floor
    /// above, up to [`SPAWN_SEARCH_UP`]; with none there either, the point is
    /// left alone.
    pub fn spawn_feet(&self, body: &Body, at: V3) -> V3 {
        if self
            .floor_under(at, body)
            .is_some_and(|y| y >= at.y - SPAWN_FLOOR_BELOW)
        {
            return at;
        }
        let steps = (SPAWN_SEARCH_UP / SPAWN_SEARCH_STEP).ceil() as usize;
        for k in 1..=steps {
            let probe = V3::new(at.x, at.y + k as f32 * SPAWN_SEARCH_STEP, at.z);
            if let Some(y) = self.floor_under(probe, body)
                && y > at.y
            {
                return V3::new(at.x, y, at.z);
            }
        }
        at
    }

    /// The highest floor under the capsule's footprint, as high as the feet
    /// could step onto it.
    fn floor_under(&self, feet: V3, body: &Body) -> Option<f32> {
        let mut best: Option<f32> = None;
        for solid in self.near(feet, body.radius) {
            if solid.upright() < body.stand {
                continue;
            }
            let Some((y, across)) = solid.tri.over(feet) else {
                continue;
            };
            if across > body.radius || y > feet.y + body.step + LIP {
                continue;
            }
            if best.is_none_or(|b| y > b) {
                best = Some(y);
            }
        }
        if let Some((y, upright)) = self.terrain_height_at(feet)
            && upright >= body.stand
            && y <= feet.y + body.step + LIP
            && best.is_none_or(|b| y > b)
        {
            best = Some(y);
        }
        best
    }

    /// Pushes the capsule out of every wall it overlaps, sideways: walls
    /// that are ground underfoot, or low enough to step onto, are left to
    /// [`Self::step`]'s floor.
    fn push_out(&self, body: &Body, feet: &mut V3) {
        let radius = body.radius.max(0.01);
        let axis = (body.height - 2.0 * radius).max(0.0);
        let spheres = ((axis / radius).ceil() as usize).max(1) + 1;
        for _ in 0..PUSHES {
            let mut moved = false;
            let low = feet.y + radius;
            // A push moves the feet at most a radius, so the triangles near
            // the start of this pass cover every place it can reach.
            for solid in self.near(*feet, radius * 2.0) {
                if solid.upright() >= body.stand || solid.steppable(feet.y, body.step) {
                    continue;
                }
                // The sphere that is in deepest decides how far out to go.
                let mut deepest: Option<(f32, V3)> = None;
                for i in 0..spheres {
                    let y = low + axis * i as f32 / (spheres - 1) as f32;
                    let centre = V3::new(feet.x, y, feet.z);
                    if !solid.near(centre, radius) {
                        continue;
                    }
                    let away = centre - solid.tri.closest(centre);
                    let d = away.length();
                    if d >= radius || deepest.is_some_and(|(best, _)| d >= best) {
                        continue;
                    }
                    let push = if d > 1e-4 {
                        away * ((radius - d) / d)
                    } else {
                        solid.normal * radius
                    };
                    deepest = Some((d, push));
                }
                let Some((_, mut push)) = deepest else {
                    continue;
                };
                // Only sideways: the floor decides the height.
                push.y = 0.0;
                if push.length() < 1e-6 {
                    continue;
                }
                feet.x += push.x;
                feet.z += push.z;
                moved = true;
            }
            if !moved {
                return;
            }
        }
    }
}

/// The grid cell a point on the ground plane falls in.
fn cell_of(x: f32, z: f32) -> (i32, i32) {
    ((x / CELL).floor() as i32, (z / CELL).floor() as i32)
}

/// Whether a sphere of `radius` at `p` touches any of `solids`.
fn blocked(solids: &[Solid], p: V3, radius: f32) -> bool {
    solids
        .iter()
        .any(|s| s.near(p, radius) && (s.tri.closest(p) - p).length() < radius)
}

/// A capsule: how wide, how tall, what it can step over and stand on.
#[derive(Debug, Clone, Copy)]
pub struct Body {
    pub radius: f32,
    /// Feet to the crown.
    pub height: f32,
    /// The highest ledge to step onto, and how far down the feet follow the
    /// floor.
    pub step: f32,
    /// The steepest standable surface, as the cosine of its angle from level
    /// (0.7 is about 45 degrees).
    pub stand: f32,
    pub gravity: f32,
    /// Upward speed a jump leaves the feet with.
    pub jump: f32,
}

impl Default for Body {
    fn default() -> Self {
        Body {
            radius: 0.35,
            height: 1.8,
            step: 0.45,
            stand: 0.7,
            gravity: 20.0,
            jump: 5.0,
        }
    }
}

/// Where a capsule is and how it is moving.
#[derive(Debug, Clone, Copy, Default)]
pub struct Motion {
    /// The bottom of the capsule.
    pub feet: V3,
    /// Upward speed, in metres a second; negative falling.
    pub velocity_y: f32,
    pub grounded: bool,
}

/// Where the camera ended up, and whether it is first person.
#[derive(Debug, Clone, Copy)]
pub struct Shot {
    pub eye: V3,
    pub look: V3,
    pub first_person: bool,
}

/// How close the camera has to be before it moves into the character's head.
pub const FIRST_PERSON: f32 = 0.7;

/// Clearance under the feet still counted as standing on the floor.
const LIP: f32 = 0.01;
/// A spawn point with a floor this far below it, or less, stands as it is.
const SPAWN_FLOOR_BELOW: f32 = 3.0;
/// How far above a spawn point with no floor under it the nearest floor is
/// looked for, and in what steps.
const SPAWN_SEARCH_UP: f32 = 10.0;
const SPAWN_SEARCH_STEP: f32 = 0.25;

/// The fastest the capsule falls, so a long drop can't pass through a floor.
const TERMINAL: f32 = 40.0;

/// How many times walls are pushed out of in one tick.
const PUSHES: usize = 4;

/// A model's own collision geometry in metres, in its own space: every mesh
/// with triangles, whether or not it has normals (positions are all this
/// needs).
pub fn from_model(model: &gr2::Model) -> Vec<Triangle> {
    let mut out = Vec::new();
    for mesh in &model.meshes {
        if mesh.indices.is_empty() || mesh.vertices.is_empty() {
            continue;
        }
        let vertex = |i: u16| {
            mesh.vertices
                .get(i as usize)
                .map(|v| V3::from_array(v.position) * GR2_TO_METRES)
        };
        for face in mesh.indices.as_chunks::<3>().0 {
            let (Some(a), Some(b), Some(c)) = (vertex(face[0]), vertex(face[1]), vertex(face[2]))
            else {
                continue;
            };
            out.push(Triangle::new(a, b, c));
        }
    }
    out
}

/// The nearest point to `p` on the triangle `a b c`.
fn closest_on_triangle(p: V3, a: V3, b: V3, c: V3) -> V3 {
    let ab = b - a;
    let ac = c - a;
    let ap = p - a;
    let d1 = ab.dot(ap);
    let d2 = ac.dot(ap);
    if d1 <= 0.0 && d2 <= 0.0 {
        return a;
    }
    let bp = p - b;
    let d3 = ab.dot(bp);
    let d4 = ac.dot(bp);
    if d3 >= 0.0 && d4 <= d3 {
        return b;
    }
    let vc = d1 * d4 - d3 * d2;
    if vc <= 0.0 && d1 >= 0.0 && d3 <= 0.0 {
        return a + ab * (d1 / (d1 - d3));
    }
    let cp = p - c;
    let d5 = ab.dot(cp);
    let d6 = ac.dot(cp);
    if d6 >= 0.0 && d5 <= d6 {
        return c;
    }
    let vb = d5 * d2 - d1 * d6;
    if vb <= 0.0 && d2 >= 0.0 && d6 <= 0.0 {
        return a + ac * (d2 / (d2 - d6));
    }
    let va = d3 * d6 - d5 * d4;
    if va <= 0.0 && (d4 - d3) >= 0.0 && (d5 - d6) >= 0.0 {
        return b + (c - b) * ((d4 - d3) / ((d4 - d3) + (d5 - d6)));
    }
    let denom = 1.0 / (va + vb + vc);
    a + ab * (vb * denom) + ac * (vc * denom)
}

/// A point's three weights in the triangle `a b c`, or `None` for a triangle
/// with no area.
fn barycentric(p: V3, a: V3, b: V3, c: V3) -> Option<[f32; 3]> {
    let (v0, v1, v2) = (b - a, c - a, p - a);
    let d00 = v0.dot(v0);
    let d01 = v0.dot(v1);
    let d11 = v1.dot(v1);
    let d20 = v2.dot(v0);
    let d21 = v2.dot(v1);
    let denom = d00 * d11 - d01 * d01;
    if denom.abs() < 1e-9 {
        return None;
    }
    let v = (d11 * d20 - d01 * d21) / denom;
    let w = (d00 * d21 - d01 * d20) / denom;
    Some([1.0 - v - w, v, w])
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A floor of two triangles at `y`, `half` metres each way.
    fn floor(y: f32, half: f32) -> Vec<Triangle> {
        let v = |x: f32, z: f32| V3::new(x, y, z);
        vec![
            Triangle::new(v(-half, -half), v(-half, half), v(half, half)),
            Triangle::new(v(-half, -half), v(half, half), v(half, -half)),
        ]
    }

    /// A wall across x at `z`, from `bottom` to `top`.
    fn wall(z: f32, bottom: f32, top: f32, half: f32) -> Vec<Triangle> {
        let v = |x: f32, y: f32| V3::new(x, y, z);
        vec![
            Triangle::new(v(-half, bottom), v(half, bottom), v(half, top)),
            Triangle::new(v(-half, bottom), v(half, top), v(-half, top)),
        ]
    }

    /// A raised block: its top at `top`, its near face at `front` and its
    /// far side at `back` (both in z).
    fn block(top: f32, front: f32, back: f32, half: f32) -> Vec<Triangle> {
        let v = |x: f32, y: f32, z: f32| V3::new(x, y, z);
        vec![
            Triangle::new(
                v(-half, top, back),
                v(-half, top, front),
                v(half, top, front),
            ),
            Triangle::new(v(-half, top, back), v(half, top, front), v(half, top, back)),
            Triangle::new(
                v(-half, 0.0, front),
                v(half, 0.0, front),
                v(half, top, front),
            ),
            Triangle::new(
                v(-half, 0.0, front),
                v(half, top, front),
                v(-half, top, front),
            ),
        ]
    }

    /// A ramp rising towards -z, `rise` metres up for every metre forward.
    fn ramp(rise: f32, back: f32, half: f32) -> Vec<Triangle> {
        let v = |x: f32, z: f32| V3::new(x, -z * rise, z);
        vec![
            Triangle::new(v(-half, 0.0), v(-half, back), v(half, back)),
            Triangle::new(v(-half, 0.0), v(half, back), v(half, 0.0)),
        ]
    }

    fn walk(world: &Collision, motion: &mut Motion, step: V3, ticks: usize) {
        for _ in 0..ticks {
            world.step(&Body::default(), motion, step, 0.025);
        }
    }

    /// A 2 m square floor in a model's own units (1/10 m each).
    fn floor_model() -> gr2::Model {
        let corner = |x: f32, z: f32| gr2::Vertex {
            position: [x, 0.0, z],
            ..Default::default()
        };
        gr2::Model {
            kind: gr2::Kind::Model,
            bounds: Default::default(),
            meshes: vec![gr2::Mesh {
                name: "floor".into(),
                vertex_size: 0,
                vertices: vec![
                    corner(-0.1, -0.1),
                    corner(0.1, -0.1),
                    corner(0.1, 0.1),
                    corner(-0.1, 0.1),
                ],
                indices: vec![0, 1, 2, 0, 2, 3],
                pieces: vec![],
                bones: vec![],
            }],
            materials: vec![],
            skeleton: vec![],
            attachments: vec![],
        }
    }

    #[test]
    fn an_areas_models_are_read_once_and_placed_where_the_area_puts_them() {
        let model = Rc::new(floor_model());
        let placed = |x: f32| Placed {
            room: "main".into(),
            path: "floor.gr2".into(),
            position: [x, 5.0, 0.0],
            scale: [1.0, 1.0, 1.0],
            rotation: [0.0, 0.0, 0.0],
            model: model.clone(),
        };
        // One model, placed twice: two floors, not one read twice.
        let collision = Collision::from_placed(&[placed(0.0), placed(20.0)]);
        assert_eq!(collision.len(), 4);
        for x in [0.0_f32, 20.0] {
            let mut motion = Motion {
                feet: V3::new(x, 9.0, 0.0),
                ..Default::default()
            };
            for _ in 0..120 {
                collision.step(&Body::default(), &mut motion, V3::ZERO, 0.025);
            }
            assert!(motion.grounded, "landed at x={x}: {motion:?}");
            assert!(
                (motion.feet.y - 5.0).abs() < 0.01,
                "on its own floor at x={x}: {motion:?}"
            );
        }
    }

    #[test]
    fn the_grid_finds_ground_in_far_cells_and_under_wide_triangles() {
        // A wide floor reaches many cells, and a small one sits 101 m away,
        // across the line between negative and positive cells.
        let mut triangles = floor(0.0, 40.0);
        triangles.extend(floor(3.0, 1.0).into_iter().map(|t| {
            let shift = |p: V3| V3::new(p.x - 101.0, p.y, p.z + 55.0);
            Triangle::new(shift(t.a), shift(t.b), shift(t.c))
        }));
        let world = Collision::from_triangles(triangles);
        for (x, z, ground) in [
            (0.0, 0.0, 0.0),
            (19.0, -19.0, 0.0),
            (-19.5, 19.5, 0.0),
            (-101.0, 55.0, 3.0),
        ] {
            let mut m = Motion {
                feet: V3::new(x, ground + 2.0, z),
                ..Motion::default()
            };
            walk(&world, &mut m, V3::ZERO, 200);
            assert!(m.grounded, "landed at ({x}, {z}): {m:?}");
            assert!((m.feet.y - ground).abs() < 1e-3, "at ({x}, {z}): {m:?}");
        }
    }

    #[test]
    fn the_cameras_boom_meets_a_wall_several_cells_away() {
        let mut triangles = floor(0.0, 20.0);
        triangles.extend(wall(7.0, 0.0, 4.0, 4.0));
        let world = Collision::from_triangles(triangles);
        let focus = V3::new(0.0, 1.6, 0.0);
        // Looking along -z, the boom runs back along +z and meets the wall
        // at z = 7, three cells from the focus.
        let shot = world.camera(focus, V3::new(0.0, 0.0, -1.0), 10.0, 0.2);
        assert!(!shot.first_person);
        assert!(shot.eye.z > 6.0 && shot.eye.z < 7.0, "{shot:?}");
    }

    #[test]
    fn a_capsule_falls_and_lands() {
        let world = Collision::from_triangles(floor(0.0, 8.0));
        let mut m = Motion {
            feet: V3::new(0.0, 3.0, 0.0),
            ..Motion::default()
        };
        walk(&world, &mut m, V3::ZERO, 200);
        assert!(m.grounded, "landed: {m:?}");
        assert!(m.feet.y.abs() < 1e-3, "on the floor: {m:?}");
    }

    #[test]
    fn a_wall_stops_you_and_you_slide_along_it() {
        let mut triangles = floor(0.0, 8.0);
        triangles.extend(wall(-1.0, 0.0, 2.0, 4.0));
        let world = Collision::from_triangles(triangles);
        let mut m = Motion::default();
        // Straight at it: the capsule's own radius keeps it off the wall.
        walk(&world, &mut m, V3::new(0.0, 0.0, -0.1), 60);
        assert!(
            (m.feet.z + 0.65).abs() < 0.02,
            "stopped a radius short: {m:?}"
        );
        assert!(m.feet.x.abs() < 1e-3);
        // At an angle: held back by the wall, free to slide along it.
        let mut m = Motion::default();
        walk(&world, &mut m, V3::new(0.05, 0.0, -0.1), 60);
        assert!(m.feet.z > -0.7, "still off the wall: {m:?}");
        assert!(m.feet.x > 1.5, "slid along it: {m:?}");
    }

    #[test]
    fn a_low_step_is_walked_onto() {
        let mut triangles = floor(0.0, 8.0);
        triangles.extend(block(0.3, -0.5, -3.0, 4.0));
        let world = Collision::from_triangles(triangles);
        let mut m = Motion::default();
        // Two metres: onto the step and along it, not yet off its far side.
        walk(&world, &mut m, V3::new(0.0, 0.0, -0.1), 20);
        assert!(m.grounded, "{m:?}");
        assert!((m.feet.y - 0.3).abs() < 0.02, "on the step: {m:?}");
        assert!(m.feet.z < -1.0, "walking on past it: {m:?}");
        // And down off its far side, rather than floating.
        walk(&world, &mut m, V3::new(0.0, 0.0, -0.1), 20);
        assert!(m.feet.z < -3.0, "past it: {m:?}");
        assert!(m.feet.y.abs() < 0.02, "back on the floor: {m:?}");
    }

    #[test]
    fn a_tall_ledge_stops_you() {
        let mut triangles = floor(0.0, 8.0);
        triangles.extend(block(1.2, -0.5, -3.0, 4.0));
        let world = Collision::from_triangles(triangles);
        let mut m = Motion::default();
        walk(&world, &mut m, V3::new(0.0, 0.0, -0.1), 60);
        assert!(m.feet.y.abs() < 0.02, "still on the floor: {m:?}");
        assert!((m.feet.z + 0.15).abs() < 0.05, "held off its face: {m:?}");
    }

    #[test]
    fn a_gentle_slope_is_walked_up_and_a_steep_one_is_not_stood_on() {
        // About 30 degrees: stood on, and the feet follow it up.
        let world = Collision::from_triangles(ramp(0.577, -4.0, 4.0));
        let mut m = Motion::default();
        walk(&world, &mut m, V3::new(0.0, 0.0, -0.1), 10);
        assert!(m.grounded, "{m:?}");
        assert!((m.feet.y - 0.577).abs() < 0.1, "up the slope: {m:?}");

        // About 60 degrees: too steep to stand on, so the capsule falls.
        let world = Collision::from_triangles(ramp(1.732, -4.0, 4.0));
        let mut m = Motion {
            feet: V3::new(0.0, 1.0, 0.0),
            ..Motion::default()
        };
        walk(&world, &mut m, V3::ZERO, 40);
        assert!(!m.grounded, "{m:?}");
        assert!(m.feet.y < -1.0, "slid off it: {m:?}");
    }

    #[test]
    fn a_spawn_under_the_ground_stands_on_it_and_one_on_a_floor_stays() {
        let body = Body::default();
        let world = Collision::from_triangles(floor(0.0, 8.0));
        // 4 m under the floor (as story_flashpoint_tython's arrival is under
        // its terrain): up onto it.
        let up = world.spawn_feet(&body, V3::new(1.0, -4.0, 1.0));
        assert!((up.y - 0.0).abs() < 1e-4 && up.x == 1.0 && up.z == 1.0, "{up:?}");
        // Already standing, or a little above the floor: unchanged.
        for y in [0.0, 0.2, 2.5] {
            let at = V3::new(1.0, y, 1.0);
            assert_eq!(world.spawn_feet(&body, at), at);
        }
        // An upper floor 5 m over a floor that is under the feet is not
        // taken: the point already has ground.
        let mut two = floor(0.0, 8.0);
        two.extend(floor(5.0, 8.0));
        let world = Collision::from_triangles(two);
        let at = V3::new(1.0, 0.1, 1.0);
        assert_eq!(world.spawn_feet(&body, at), at);
        // Nothing anywhere: left alone.
        let empty = Collision::default();
        let at = V3::new(0.0, -50.0, 0.0);
        assert_eq!(empty.spawn_feet(&body, at), at);
    }

    #[test]
    fn a_jump_leaves_the_floor_and_comes_back() {
        let world = Collision::from_triangles(floor(0.0, 8.0));
        let body = Body::default();
        let mut m = Motion::default();
        world.step(&body, &mut m, V3::ZERO, 0.025);
        assert!(m.grounded);
        m.velocity_y = body.jump;
        m.grounded = false;
        let mut top = 0.0f32;
        for _ in 0..80 {
            world.step(&body, &mut m, V3::ZERO, 0.025);
            top = top.max(m.feet.y);
        }
        assert!(top > 0.4, "left the floor: {top}");
        assert!(m.grounded, "came back: {m:?}");
    }

    #[test]
    fn the_camera_pulls_in_to_the_first_wall_behind_the_character() {
        let world = Collision::from_triangles(wall(1.0, 0.0, 4.0, 4.0));
        let focus = V3::new(0.0, 1.6, 0.0);
        let forward = V3::new(0.0, 0.0, -1.0);
        let shot = world.camera(focus, forward, 6.5, 0.25);
        assert!(!shot.first_person);
        assert!(
            (shot.eye.z - 0.75).abs() < 0.15,
            "held a radius off the wall: {shot:?}"
        );
        assert!((shot.look - shot.eye - forward).length() < 1e-5);
        // Open ground: the whole boom.
        let open = Collision::default().camera(focus, forward, 6.5, 0.25);
        assert!((open.eye.z - 6.5).abs() < 1e-5, "{open:?}");
    }

    #[test]
    fn the_camera_stands_in_the_head_when_the_boom_has_no_room() {
        let world = Collision::from_triangles(wall(0.4, 0.0, 4.0, 4.0));
        let focus = V3::new(0.0, 1.6, 0.0);
        let forward = V3::new(0.0, 0.0, -1.0);
        let shot = world.camera(focus, forward, 6.5, 0.25);
        assert!(shot.first_person, "{shot:?}");
        assert!((shot.eye - focus).length() < 1e-5);
    }

    #[test]
    fn a_placement_scales_turns_and_moves_a_models_triangles() {
        use fmt_swtor::gr2::{Kind, Mesh as GMesh, Model, Vertex};
        let v = |x: f32, z: f32| Vertex {
            position: [x, 0.0, z],
            ..Default::default()
        };
        let mesh = GMesh {
            name: "floor".into(),
            vertex_size: 12,
            vertices: vec![v(0.0, 0.0), v(1.0, 0.0), v(0.0, -1.0)],
            indices: vec![0, 1, 2],
            pieces: vec![],
            bones: vec![],
        };
        let model = Model {
            kind: Kind::Model,
            bounds: Default::default(),
            meshes: vec![mesh],
            materials: vec![],
            skeleton: vec![],
            attachments: vec![],
        };
        let triangles = from_model(&model);
        assert_eq!(triangles.len(), 1);
        // A .gr2 unit is 10 m.
        assert!((triangles[0].b - V3::new(10.0, 0.0, 0.0)).length() < 1e-4);

        let mut world = Collision::default();
        world.add_placed(
            &triangles,
            V3::new(0.0, 5.0, 0.0),
            Quat::from_axis_degrees(V3::Y, 90.0),
            V3::new(0.5, 0.5, 0.5),
        );
        let t = world.solids[0].tri;
        // A quarter turn about y: +x comes to -z, and -z to -x.
        assert!((t.a - V3::new(0.0, 5.0, 0.0)).length() < 1e-4, "{t:?}");
        assert!((t.b - V3::new(0.0, 5.0, -5.0)).length() < 1e-4, "{t:?}");
        assert!((t.c - V3::new(-5.0, 5.0, 0.0)).length() < 1e-4, "{t:?}");
    }

    #[test]
    fn geometry_with_no_area_is_not_walked_on() {
        let line = Triangle::new(V3::ZERO, V3::new(1.0, 0.0, 0.0), V3::new(2.0, 0.0, 0.0));
        assert_eq!(Collision::from_triangles([line]).len(), 0);
    }

    #[test]
    fn a_mesh_with_positions_only_is_collision_geometry() {
        use fmt_swtor::gr2::{Kind, Mesh as GMesh, Model, Vertex};
        let v = |x: f32, y: f32| Vertex {
            position: [x, y, 0.0],
            ..Default::default()
        };
        let model = Model {
            kind: Kind::Model,
            bounds: Default::default(),
            meshes: vec![
                GMesh {
                    name: "proxy".into(),
                    vertex_size: 12,
                    vertices: vec![v(0.0, 0.0), v(1.0, 0.0), v(0.0, 1.0)],
                    indices: vec![0, 1, 2],
                    pieces: vec![],
                    bones: vec![],
                },
                GMesh {
                    name: "empty".into(),
                    vertex_size: 12,
                    vertices: vec![],
                    indices: vec![],
                    pieces: vec![],
                    bones: vec![],
                },
            ],
            materials: vec![],
            skeleton: vec![],
            attachments: vec![],
        };
        assert_eq!(from_model(&model).len(), 1, "the mesh with no triangles");
    }

    #[test]
    fn find_path_routes_around_a_wall() {
        let mut world = Collision::default();
        // Flat floor from x=-10..10, z=-10..10 at y=0.
        world.add_triangles([
            Triangle::new(
                V3::new(-10.0, 0.0, -10.0),
                V3::new(10.0, 0.0, -10.0),
                V3::new(10.0, 0.0, 10.0),
            ),
            Triangle::new(
                V3::new(-10.0, 0.0, -10.0),
                V3::new(10.0, 0.0, 10.0),
                V3::new(-10.0, 0.0, 10.0),
            ),
            // Solid wall at z=0 blocking x=-10..3, leaving a doorway at x>3.
            Triangle::new(
                V3::new(-10.0, 0.0, 0.0),
                V3::new(3.0, 0.0, 0.0),
                V3::new(3.0, 3.0, 0.0),
            ),
            Triangle::new(
                V3::new(-10.0, 0.0, 0.0),
                V3::new(3.0, 3.0, 0.0),
                V3::new(-10.0, 3.0, 0.0),
            ),
        ]);
        let body = Body::default();
        let path = world
            .find_path(&body, V3::new(-2.0, 0.0, -4.0), V3::new(-2.0, 0.0, 4.0), 1000)
            .expect("path around wall");
        assert!(
            path.iter().any(|p| p.x > 3.0),
            "path must route through the opening at x > 3: {path:?}"
        );
    }

    #[test]
    fn find_path_climbs_ramp_to_upper_deck() {
        let mut world = Collision::default();
        // Lower deck: x=-4..4, z=-6..0 at y=0.
        world.add_triangles([
            Triangle::new(
                V3::new(-4.0, 0.0, -6.0),
                V3::new(4.0, 0.0, -6.0),
                V3::new(4.0, 0.0, 0.0),
            ),
            Triangle::new(
                V3::new(-4.0, 0.0, -6.0),
                V3::new(4.0, 0.0, 0.0),
                V3::new(-4.0, 0.0, 0.0),
            ),
            // Ramp: x=-2..2, z=0..6 rising from y=0 to y=3.
            Triangle::new(
                V3::new(-2.0, 0.0, 0.0),
                V3::new(2.0, 0.0, 0.0),
                V3::new(2.0, 3.0, 6.0),
            ),
            Triangle::new(
                V3::new(-2.0, 0.0, 0.0),
                V3::new(2.0, 3.0, 6.0),
                V3::new(-2.0, 3.0, 6.0),
            ),
            // Upper deck: x=-4..4, z=6..12 at y=3.
            Triangle::new(
                V3::new(-4.0, 3.0, 6.0),
                V3::new(4.0, 3.0, 6.0),
                V3::new(4.0, 3.0, 12.0),
            ),
            Triangle::new(
                V3::new(-4.0, 3.0, 6.0),
                V3::new(4.0, 3.0, 12.0),
                V3::new(-4.0, 3.0, 12.0),
            ),
        ]);
        let body = Body::default();
        let path = world
            .find_path(&body, V3::new(0.0, 0.0, -4.0), V3::new(0.0, 3.0, 10.0), 1000)
            .expect("path up ramp");
        assert!(path.last().unwrap().y >= 2.5, "should reach upper deck: {path:?}");
    }

    #[test]
    fn capsule_lands_and_walks_on_heightfield_terrain_tile() {
        use fmt_swtor::hms::{Sample, Tile};
        let mut samples = Vec::new();
        // Flat 4x4 grid at height 0.5 game units (5.0 metres).
        for j in 0..4u16 {
            for i in 0..4u16 {
                samples.push(Sample {
                    i,
                    j,
                    height: 0.5,
                    tangent: [1.0, 0.0, 0.0],
                    normal: [0.0, 0.0, 1.0],
                });
            }
        }
        let placed = crate::terrain::PlacedTile {
            room: "outdoor".into(),
            instance: 1,
            asset: r"\engine\heightmap.hms".into(),
            position: [0.0, 0.0, 0.0],
            turn: Quat::IDENTITY,
            scale: [1.0, 1.0, 1.0],
            tile: Tile {
                samples,
                triangles: vec![],
                lod_triangles: vec![],
                layers: 1,
                lowest: 0.5,
                unknown: 0,
                field: None,
            },
        };
        let mut world = Collision::default();
        world.add_terrain_tiles(&[placed]);
        assert!(!world.is_empty());
        assert_eq!(world.terrain_tile_count(), 1);
        let mut m = Motion {
            // The grid centres on point (2, 2): it covers -4..2 m in x and z.
            feet: V3::new(-1.0, 8.0, -1.0),
            ..Motion::default()
        };
        walk(&world, &mut m, V3::ZERO, 120);
        assert!(m.grounded, "landed on terrain: {m:?}");
        assert!((m.feet.y - 5.0).abs() < 0.02, "at terrain height: {m:?}");
    }
}
