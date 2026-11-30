//! `tor terrain <area id>`: an area's heightmap tiles, decoded and placed,
//! so terrain can be checked without opening the viewer.
//!
//! It reads the same walk a viewer would (`swtor_world::terrain::area_tiles`)
//! and reports what each tile holds: its grid, its triangles, its height
//! range and where it stands in metres. Heights are reported as the file
//! stores them; the decoder no longer smooths any of them.

use std::collections::BTreeMap;

use fmt_swtor::math::V3;
use swtor_world::spawners::GR2_TO_METRES;
use swtor_world::terrain::{PlacedTile, area_tiles};
use tor_vfs::Install;

use crate::json;

/// What to read.
pub struct Ask {
    pub id: String,
    pub json: bool,
    /// Print one line per tile, not only per room.
    pub tiles: bool,
}

struct Report {
    area: String,
    id: u64,
    tiles: Vec<PlacedTile>,
    problems: Vec<String>,
}

impl Report {
    fn samples(&self) -> usize {
        self.tiles.iter().map(|t| t.tile.samples.len()).sum()
    }

    fn triangles(&self) -> usize {
        self.tiles.iter().map(|t| t.tile.triangles.len()).sum()
    }

    /// The lowest and highest sample in metres.
    fn height_range(&self) -> Option<(f32, f32)> {
        self.tiles
            .iter()
            .filter_map(|t| {
                t.tile
                    .height_range()
                    .map(|(low, high)| (low * GR2_TO_METRES, high * GR2_TO_METRES))
            })
            .fold(None, |range: Option<(f32, f32)>, (low, high)| {
                Some(match range {
                    Some((a, b)) => (a.min(low), b.max(high)),
                    None => (low, high),
                })
            })
    }

    /// The box every placed sample fills, in metres.
    fn world_bounds(&self) -> Option<(V3, V3)> {
        self.tiles.iter().filter_map(PlacedTile::bounds).fold(
            None,
            |boxed: Option<(V3, V3)>, (low, high)| {
                Some(match boxed {
                    Some((a, b)) => (
                        V3::new(a.x.min(low.x), a.y.min(low.y), a.z.min(low.z)),
                        V3::new(b.x.max(high.x), b.y.max(high.y), b.z.max(high.z)),
                    ),
                    None => (low, high),
                })
            },
        )
    }

    fn rooms(&self) -> BTreeMap<&str, (usize, usize, usize)> {
        let mut out: BTreeMap<&str, (usize, usize, usize)> = BTreeMap::new();
        for tile in &self.tiles {
            let row = out.entry(tile.room.as_str()).or_default();
            row.0 += 1;
            row.1 += tile.tile.samples.len();
            row.2 += tile.tile.triangles.len();
        }
        out
    }

    fn layers(&self) -> (usize, usize) {
        let mut layers = self.tiles.iter().map(|t| t.tile.layers);
        let first = layers.next().unwrap_or(0);
        layers.fold((first, first), |(low, high), l| (low.min(l), high.max(l)))
    }

    fn lines(&self, per_tile: bool) -> Vec<String> {
        let mut out = Vec::new();
        out.push(format!(
            "{} ({}): {} tiles in {} rooms",
            self.area,
            self.id,
            self.tiles.len(),
            self.rooms().len()
        ));
        out.push(format!(
            "  {} samples, {} triangles at the closest detail, {} to {} layers",
            self.samples(),
            self.triangles(),
            self.layers().0,
            self.layers().1
        ));
        if let Some((low, high)) = self.height_range() {
            out.push(format!("  heights {low:.1} to {high:.1} m"));
        }
        if let Some((low, high)) = self.world_bounds() {
            out.push(format!(
                "  world box x {:.1} to {:.1}, y {:.1} to {:.1}, z {:.1} to {:.1} m",
                low.x, high.x, low.y, high.y, low.z, high.z
            ));
        }
        for (room, (tiles, samples, triangles)) in self.rooms() {
            out.push(format!(
                "  {room}: {tiles} tiles, {samples} samples, {triangles} triangles"
            ));
        }
        if per_tile {
            for tile in &self.tiles {
                let heights = tile
                    .tile
                    .height_range()
                    .map(|(low, high)| {
                        format!(
                            "{:.1} to {:.1} m",
                            low * GR2_TO_METRES,
                            high * GR2_TO_METRES
                        )
                    })
                    .unwrap_or_else(|| "no heights".into());
                out.push(format!(
                    "  {} / {} {}: {} samples, {} triangles, {} layers, {heights}, at {:.1},{:.1},{:.1}",
                    tile.room,
                    tile.instance,
                    tile.asset,
                    tile.tile.samples.len(),
                    tile.tile.triangles.len(),
                    tile.tile.layers,
                    tile.position[0],
                    tile.position[1],
                    tile.position[2]
                ));
            }
        }
        for problem in &self.problems {
            out.push(format!("  not read: {problem}"));
        }
        out
    }

    fn json(&self) -> String {
        let point = |p: V3| format!("[{:.3},{:.3},{:.3}]", p.x, p.y, p.z);
        let height = self
            .height_range()
            .map(|(low, high)| format!("[{low:.3},{high:.3}]"))
            .unwrap_or_else(|| "null".into());
        let world = self
            .world_bounds()
            .map(|(low, high)| format!("[{},{}]", point(low), point(high)))
            .unwrap_or_else(|| "null".into());
        let problems: Vec<String> = self.problems.iter().map(|p| json::str(p)).collect();
        let tiles: Vec<String> = self
            .tiles
            .iter()
            .map(|tile| {
                let heights = tile
                    .tile
                    .height_range()
                    .map(|(low, high)| {
                        format!(
                            "[{:.3},{:.3}]",
                            low * GR2_TO_METRES,
                            high * GR2_TO_METRES
                        )
                    })
                    .unwrap_or_else(|| "null".into());
                format!(
                    "{{\"room\":{},\"instance\":{},\"asset\":{},\"samples\":{},\"triangles\":{},\"layers\":{},\"height\":{heights},\"at\":[{:.3},{:.3},{:.3}],\"scale\":[{:.3},{:.3},{:.3}]}}",
                    json::str(&tile.room),
                    tile.instance,
                    json::str(&tile.asset),
                    tile.tile.samples.len(),
                    tile.tile.triangles.len(),
                    tile.tile.layers,
                    tile.position[0],
                    tile.position[1],
                    tile.position[2],
                    tile.scale[0],
                    tile.scale[1],
                    tile.scale[2]
                )
            })
            .collect();
        format!(
            "{{\"area\":{},\"id\":{},\"tiles\":{},\"rooms\":{},\"samples\":{},\"triangles\":{},\"height\":{height},\"world\":{world},\"problems\":[{}],\"tiles_detail\":[{}]}}",
            json::str(&self.area),
            self.id,
            self.tiles.len(),
            self.rooms().len(),
            self.samples(),
            self.triangles(),
            problems.join(","),
            tiles.join(",")
        )
    }
}

/// Read it, and print what the tiles hold.
pub fn show(install: &Install, ask: &Ask) {
    match run(install, ask) {
        Err(e) => {
            eprintln!("{e}");
            std::process::exit(1)
        }
        Ok(report) => {
            if ask.json {
                println!("{}", report.json());
            } else {
                for line in report.lines(ask.tiles) {
                    println!("{line}");
                }
            }
        }
    }
}

fn run(install: &Install, ask: &Ask) -> Result<Report, String> {
    let (area, tiles, problems) = area_tiles(install, &ask.id)?;
    if tiles.is_empty() {
        return Err(format!("{}: no terrain tiles", area.name));
    }
    Ok(Report {
        area: area.name.clone(),
        id: area.id,
        tiles,
        problems,
    })
}
