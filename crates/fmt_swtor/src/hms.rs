//! Terrain tiles (`.hms` instances): a height grid and its triangles.
//!
//! A room places a terrain tile as an instance whose asset is
//! `\engine\heightmap.hms`. The tile itself is the instance's blob property
//! [`HEIGHT_BLOB`]: a u32 length and a compressed stream, either zlib or
//! zstd. In Tython 278 of 310 tiles are zlib and 32 are zstd, so the codec
//! is told by the stream's own magic, not by the asset.
//!
//! The stream's front is a table this reader does not decode. The tile's
//! mesh sits at its end, with this layout:
//!
//! ```text
//! u32 samples | u32 indices | u32 unknown | f32 lowest height
//! sample, 16 bytes: u16 i, u16 j, tangent[4], normal[4], f32 height
//! u16 ?
//! u16 indices[indices]
//! ```
//!
//! Right before that header are u32 strip boundaries, read in file order.
//! They run from zero up to the index count, and each pair is one layer's
//! range, for four levels of detail. The first `(bounds - 1) / 4` ranges are
//! the closest level's layers, one per texture layer. The u32 immediately
//! before the header is the index count a second time, which is how the
//! offset is confirmed: all 309 decodable Tython tiles agree.
//!
//! Samples lie on a 64 by 64 grid with 0.2 units between neighbours. Tython
//! places its tile origins 12.6 units apart, which is 63 steps of 0.2, so
//! the grid and the placement agree. Heights use the 10 m unit models use.
//!
//! The eight bytes between a sample's grid position and its height are the
//! vertex's frame: a tangent and a normal. Each is three signed bytes with
//! 127.5 as zero and scaled to unit length, and the fourth byte is always
//! 127, which is zero. Level ground gives a tangent of `(1, 0, 0)` and a
//! normal of `(0, 0, 1)`. The two are perpendicular to within rounding, and
//! every normal points up. The normal is smoother than the heights: where a
//! flat plateau's stored heights wobble by a few centimetres per step, the
//! frame still reads level. The frame is shading data, so the triangles
//! decide where the surface is and the frame cannot check a height.
//!
//! Heights are stored directly and need no repair. An earlier reader
//! replaced samples more than half a unit from their neighbours' median, on
//! the guess that those records were damaged. The measurements say
//! otherwise. Most samples it flagged sit inside their neighbours' height
//! range, so they are steps and not damage. The rest are steep edges that
//! the tile's own triangles connect to their neighbours, so they are
//! cliffs. A grid point appears twice only at a seam, and the copy no
//! triangle draws carries a different height, so every drawn grid point has
//! exactly one sample.

use std::collections::BTreeSet;

/// The instance property a terrain tile's compressed blob is stored in.
pub const HEIGHT_BLOB: u32 = 0xa3ab26ae;

/// Units between neighbouring samples on a tile's grid.
pub const SAMPLE_SPACING: f32 = 0.2;

/// A tile's grid is 64 by 64 samples, with some absent where the terrain
/// does not cover them.
pub const GRID_SIDE: u16 = 64;

/// The most a tile may decompress to, so a damaged length cannot exhaust
/// memory. Real tiles are about 0.5 MB.
pub const MAX_DECOMPRESSED: usize = 64 * 1024 * 1024;

/// The zstd frame magic, which tells the two codecs apart.
const ZSTD_MAGIC: [u8; 4] = [0x28, 0xB5, 0x2F, 0xFD];

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// The stream is neither zlib nor zstd, or is damaged.
    Inflate(String),
    /// No offset in the stream has a header and tables that fit the end.
    NoHeader,
    /// A table runs past the stream.
    Short { at: usize },
    /// The header's counts cannot describe the stream.
    Counts { samples: u32, indices: u32 },
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::Inflate(e) => write!(f, "compressed stream: {e}"),
            Error::NoHeader => write!(f, "no tile header fits the end of the stream"),
            Error::Short { at } => write!(f, "stream ends before offset {at}"),
            Error::Counts { samples, indices } => {
                write!(
                    f,
                    "impossible tile counts: {samples} samples, {indices} indices"
                )
            }
        }
    }
}

impl std::error::Error for Error {}

/// One grid point: where it sits, how high it is, and how its surface is
/// turned, in the game's units.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Sample {
    pub i: u16,
    pub j: u16,
    /// In the same 10 m units as a model's positions.
    pub height: f32,
    /// The surface's tangent, in the tile's own space. Level ground gives
    /// `[1, 0, 0]`, along the grid's `i` axis.
    pub tangent: [f32; 3],
    /// The surface's normal, in the tile's own space. Level ground gives
    /// `[0, 0, 1]`, straight up.
    pub normal: [f32; 3],
}

/// A vertex frame from its eight packed bytes: three signed bytes per vector
/// with 127.5 as zero, scaled to unit length. A zero vector stays zero.
fn frame(bytes: &[u8; 8]) -> ([f32; 3], [f32; 3]) {
    let vector = |b: &[u8]| {
        let mut v = [0.0f32; 3];
        for (k, out) in v.iter_mut().enumerate() {
            *out = (f32::from(b[k]) - 127.5) / 127.5;
        }
        let length = v.iter().map(|x| x * x).sum::<f32>().sqrt();
        if length > 0.0 {
            for x in &mut v {
                *x /= length;
            }
        }
        v
    };
    (vector(&bytes[..3]), vector(&bytes[4..7]))
}

impl Sample {
    /// The sample in the tile's own space: its grid position at
    /// [`SAMPLE_SPACING`] and its height, in the game's units.
    pub fn local(self) -> [f32; 3] {
        [
            f32::from(self.i) * SAMPLE_SPACING,
            self.height,
            f32::from(self.j) * SAMPLE_SPACING,
        ]
    }
}

/// A decoded tile: its height samples, the closest level of detail's
/// triangles, optional coarser LOD triangles (levels 1..3), and what the
/// header said.
#[derive(Debug, Clone, PartialEq)]
pub struct Tile {
    pub samples: Vec<Sample>,
    /// Triangles into `samples` for the closest level of detail (LOD 0).
    pub triangles: Vec<[u16; 3]>,
    /// Triangles for coarser levels of detail (LOD 1, 2, 3) when present in
    /// the tile's strip boundaries.
    pub lod_triangles: Vec<Vec<[u16; 3]>>,
    /// Texture layers the closest level of detail draws.
    pub layers: usize,
    /// The header's f32, the lowest height it claims.
    pub lowest: f32,
    /// The header's third u32, whose meaning is not known.
    pub unknown: u32,
}

impl Tile {
    /// The height range over the samples, in game units.
    pub fn height_range(&self) -> Option<(f32, f32)> {
        let mut heights = self
            .samples
            .iter()
            .map(|s| s.height)
            .filter(|h| h.is_finite());
        let first = heights.next()?;
        Some(heights.fold((first, first), |(low, high), h| (low.min(h), high.max(h))))
    }
}

/// Decodes one tile from the bytes of its blob property.
pub fn read(blob: &[u8]) -> Result<Tile, Error> {
    let stream = inflate(blob)?;
    let header = header(&stream)?;
    let sample_count = header.samples as usize;
    let index_count = header.indices as usize;

    let samples_at = header.at + 16;
    let mut samples = Vec::with_capacity(sample_count.min(stream.len() / 16));
    for k in 0..sample_count {
        let at = samples_at + k * 16;
        let sample = stream.get(at..at + 16).ok_or(Error::Short { at })?;
        let packed: [u8; 8] = sample[4..12].try_into().expect("eight bytes");
        let (tangent, normal) = frame(&packed);
        samples.push(Sample {
            i: u16::from_le_bytes([sample[0], sample[1]]),
            j: u16::from_le_bytes([sample[2], sample[3]]),
            height: f32::from_le_bytes([sample[12], sample[13], sample[14], sample[15]]),
            tangent,
            normal,
        });
    }

    // One u16 the reader does not use sits between the samples and indices.
    let indices_at = samples_at + sample_count * 16 + 2;
    let available = stream.len().saturating_sub(indices_at) / 2;
    let mut indices = Vec::with_capacity(index_count.min(available));
    for k in 0..index_count.min(available) {
        let at = indices_at + k * 2;
        indices.push(u16::from_le_bytes([stream[at], stream[at + 1]]));
    }

    let bounds = strip_bounds(&stream, header.at, index_count);
    let layers = ((bounds.len().saturating_sub(1)) / 4).max(1);
    let extract_lod = |lod: usize| -> Vec<[u16; 3]> {
        let mut seen = BTreeSet::new();
        let mut tris = Vec::new();
        for pair in bounds.windows(2).skip(lod * layers).take(layers) {
            let (start, end) = (pair[0], pair[1].min(indices.len()));
            let mut k = start;
            while k + 2 < end {
                let triangle = [indices[k], indices[k + 1], indices[k + 2]];
                if triangle.iter().all(|&v| usize::from(v) < samples.len()) {
                    let mut key = triangle;
                    key.sort_unstable();
                    if seen.insert(key) {
                        tris.push(triangle);
                    }
                }
                k += 3;
            }
        }
        tris
    };
    let triangles = extract_lod(0);
    let mut lod_triangles = Vec::new();
    for lod in 1..4 {
        let tris = extract_lod(lod);
        if !tris.is_empty() {
            lod_triangles.push(tris);
        }
    }

    Ok(Tile {
        samples,
        triangles,
        lod_triangles,
        layers,
        lowest: header.lowest,
        unknown: header.unknown,
    })
}

/// A header and the counts it declares.
struct Header {
    at: usize,
    samples: u32,
    indices: u32,
    unknown: u32,
    lowest: f32,
}

/// The last offset in `stream` whose counts place the sample and index
/// tables at the stream's own end. Scanning backwards, as the owner's
/// Python exporter does, keeps the front table out of the way.
fn header(stream: &[u8]) -> Result<Header, Error> {
    if stream.len() < 24 {
        return Err(Error::NoHeader);
    }
    for at in (1..=stream.len() - 24).rev() {
        let u32_at =
            |o: usize| u32::from_le_bytes([stream[o], stream[o + 1], stream[o + 2], stream[o + 3]]);
        let (samples, indices) = (u32_at(at), u32_at(at + 4));
        if samples == 0 || samples >= 65_536 || indices == 0 {
            continue;
        }
        // The u32 before the header repeats the index count; a candidate
        // that misses it is inside the tables, not at their start.
        if at < 8 || u32_at(at - 8) != indices {
            continue;
        }
        let end = at as i64 + 16 + i64::from(samples) * 16 + i64::from(indices) * 2;
        // Up to four bytes of padding may follow the index table.
        if (end - stream.len() as i64).abs() > 4 {
            continue;
        }
        let lowest = f32::from_le_bytes([
            stream[at + 12],
            stream[at + 13],
            stream[at + 14],
            stream[at + 15],
        ]);
        return Ok(Header {
            at,
            samples,
            indices,
            unknown: u32_at(at + 8),
            lowest,
        });
    }
    Err(Error::NoHeader)
}

/// The strip boundaries before the header: u32s up to the index count, from
/// zero up. The u32 right before the header is the index count itself and
/// is kept as one of them. A zero boundary starts the first range.
fn strip_bounds(stream: &[u8], header: usize, indices: usize) -> Vec<usize> {
    let mut values = Vec::new();
    let mut at = header as i64 - 8;
    while at >= 0 {
        let o = at as usize;
        let Some(bytes) = stream.get(o..o + 4) else {
            break;
        };
        let value = u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]) as usize;
        if value > indices {
            break;
        }
        values.push(value);
        at -= 4;
    }
    values.reverse();
    let from = values.iter().rposition(|v| *v == 0).unwrap_or(0);
    let mut bounds = values[from..].to_vec();
    bounds.sort_unstable();
    bounds.dedup();
    if bounds.len() < 2 {
        return vec![0, indices];
    }
    bounds
}

/// The blob's compressed stream, zlib or zstd, as its own magic says.
fn inflate(raw: &[u8]) -> Result<Vec<u8>, Error> {
    if raw.starts_with(&ZSTD_MAGIC) {
        use std::io::Read;
        let mut decoder = ruzstd::decoding::StreamingDecoder::new(raw)
            .map_err(|e| Error::Inflate(format!("zstd: {e}")))?;
        let mut out = Vec::new();
        decoder
            .by_ref()
            .take(MAX_DECOMPRESSED as u64)
            .read_to_end(&mut out)
            .map_err(|e| Error::Inflate(format!("zstd: {e}")))?;
        return Ok(out);
    }
    miniz_oxide::inflate::decompress_to_vec_zlib_with_limit(raw, MAX_DECOMPRESSED)
        .map_err(|e| Error::Inflate(format!("{e:?}")))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A 3 by 3 grid, two triangles at the closest level, and the strip
    /// boundaries of four levels with one layer each.
    fn tile_stream(heights: [f32; 9]) -> Vec<u8> {
        let mut out = Vec::new();
        // Front table: not read.
        out.extend(7u32.to_le_bytes());
        out.extend(9u32.to_le_bytes());
        // Boundaries end with the index count (15) right before the header;
        // a u32 the reader does not use follows it.
        for value in [0u32, 6, 6, 9, 9, 12, 12, 15, 7] {
            out.extend(value.to_le_bytes());
        }
        out.extend(9u32.to_le_bytes()); // samples
        out.extend(15u32.to_le_bytes()); // indices
        out.extend(42u32.to_le_bytes()); // unknown
        out.extend((-2.0f32).to_le_bytes()); // lowest
        for (k, height) in heights.into_iter().enumerate() {
            out.extend((k as u16 % 3).to_le_bytes());
            out.extend((k as u16 / 3).to_le_bytes());
            // Level ground: the tangent points along i, the normal is up.
            out.extend([0xFF, 0x7F, 0x7F, 0x7F, 0x7F, 0x7F, 0xFE, 0x7F]);
            out.extend(height.to_le_bytes());
        }
        out.extend(0u16.to_le_bytes());
        // Five triangles; only the first two are in the first layer's range.
        for index in [0u16, 1, 4, 1, 2, 5, 3, 4, 7, 4, 5, 8, 6, 7, 8] {
            out.extend(index.to_le_bytes());
        }
        out
    }

    #[test]
    fn reads_a_tile() {
        let z = miniz_oxide::deflate::compress_to_vec_zlib(
            &tile_stream([0.0, 1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0]),
            6,
        );
        let tile = read(&z).unwrap();
        assert_eq!(tile.samples.len(), 9);
        let sample = tile.samples[4];
        assert_eq!((sample.i, sample.j, sample.height), (1, 1, 4.0));
        assert!(sample.tangent[0] > 0.99, "{:?}", sample.tangent);
        assert!(sample.normal[2] > 0.99, "{:?}", sample.normal);
        assert_eq!(tile.layers, 1);
        assert_eq!(tile.lowest, -2.0);
        assert_eq!(tile.unknown, 42);
        assert_eq!(tile.triangles, [[0, 1, 4], [1, 2, 5]]);
        assert_eq!(tile.height_range(), Some((0.0, 8.0)));
    }

    #[test]
    fn reads_a_zstd_tile() {
        let stream = tile_stream([0.0; 9]);
        let z = ruzstd::encoding::compress_to_vec(
            &stream[..],
            ruzstd::encoding::CompressionLevel::Fastest,
        );
        let tile = read(&z).unwrap();
        assert_eq!(tile.samples.len(), 9);
        assert_eq!(tile.triangles.len(), 2);
    }

    #[test]
    fn a_sample_is_placed_on_its_grid() {
        assert_eq!(
            Sample {
                i: 3,
                j: 5,
                height: 2.5,
                tangent: [1.0, 0.0, 0.0],
                normal: [0.0, 0.0, 1.0],
            }
            .local(),
            [0.6, 2.5, 1.0]
        );
    }

    #[test]
    fn a_frame_decodes_to_two_unit_vectors() {
        // Level ground: tangent along +i, normal up, and the two square.
        let (tangent, normal) = frame(&[0xFF, 0x7F, 0x7F, 0x00, 0x7F, 0x7F, 0xFE, 0x00]);
        assert!((tangent[0] - 1.0).abs() < 0.01, "{tangent:?}");
        assert!((normal[2] - 1.0).abs() < 0.01, "{normal:?}");
        let dot = tangent.iter().zip(normal).map(|(a, b)| a * b).sum::<f32>();
        assert!(dot.abs() < 0.01, "{dot}");
        let length = normal.iter().map(|x| x * x).sum::<f32>().sqrt();
        assert!((length - 1.0).abs() < 1e-6, "{length}");
        // All-zero bytes decode to a unit diagonal rather than dividing by
        // zero.
        let (low, _) = frame(&[0; 8]);
        let length = low.iter().map(|x| x * x).sum::<f32>().sqrt();
        assert!((length - 1.0).abs() < 1e-6, "{length}");
    }

    #[test]
    fn rejects_damage() {
        assert!(matches!(read(b"not compressed"), Err(Error::Inflate(_))));
        // A zlib stream with no header that fits is not a tile.
        let z = miniz_oxide::deflate::compress_to_vec_zlib(&[0u8; 40], 6);
        assert_eq!(read(&z), Err(Error::NoHeader));
    }
}
