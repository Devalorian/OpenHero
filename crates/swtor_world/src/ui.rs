//! The interface's own art, read from the install.
//!
//! SWTOR draws its windows with Scaleform, and the art behind them ships in
//! the `main_gfx` archives as two kinds of file. On the 2026 install
//! `main_gfx_1.tor` holds 580 entries: 130 DDS pictures, 2048 or 1024 texels
//! a side and all DXT5, and 448 Scaleform movies (`CFX` version 10, zlib).
//! The pictures are the art itself, and one of them is the game's own window
//! frame with its title bar, plate edge, scroll track and button wells. The
//! movies are what place the art: which picture a widget draws, and where on
//! it to cut. A contact sheet of the 130 shows target rings, cast bars,
//! action slots, cooldown sweeps, experience bars, lock and unlock icons and
//! the map, so the interface can be built from the game's own drawing rather
//! than shapes.
//!
//! The entries carry no names, only the hash of the path the game gave them,
//! and no dictionary on this machine covers them. A texture is therefore
//! addressed by its hash, which is content and survives a patch that moves
//! it, and named by a table in `data/ui/` once a person has looked at the
//! contact sheet and said which is which. This module builds that sheet.
//!
//! Nothing here decodes a texture twice: a sheet takes each picture once,
//! shrunk to its cell, and the reader's own halving rule does the work.

use fmt_swtor::dds::{self, Decoded};
use tor_vfs::Install;

/// The archive family the interface art ships in.
pub const ARCHIVE: &str = "main_gfx";

/// One file the interface archives hold: a picture, or the movie that
/// places one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Texture {
    /// The hash of the path the game gave the file: how a run names it.
    pub hash: u64,
    /// The archive's own file name, for a report.
    pub archive: String,
    /// The entry's stored size in bytes.
    pub stored: u64,
    /// The picture's width in texels, or zero when the entry is not a DDS.
    pub width: u32,
    pub height: u32,
    /// The format in words (`DXT5`, `R8G8B8A8`), or why it is not a DDS.
    pub format: String,
}

impl Texture {
    /// Whether the entry is a DDS the reader can be asked to decode.
    pub fn is_picture(&self) -> bool {
        self.width > 0 && self.height > 0
    }
}

/// Whether an archive holds the interface's art. `main_gfx_1.tor` and any
/// numbered sibling do; the area, art and animation archives do not.
pub fn is_ui_archive(path: &std::path::Path) -> bool {
    path.file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| name.to_ascii_lowercase().starts_with(ARCHIVE))
}

/// A header is 128 bytes, and the format's FourCC sits inside it. Reading
/// this much of an entry is enough to size and name a picture without
/// paying for its pixels.
const HEADER: usize = 128;

/// What an entry's first bytes say it is. The archive holds two kinds: the
/// pictures, as DDS, and the Scaleform movies that place them, whose
/// signature is `CFX` or `GFX` (and `FWS`, `CWS` or `ZWS` for a plain SWF).
/// Naming the second kind matters: they are the files that know which
/// picture belongs to which widget and where on it to cut.
fn describe(header: &[u8]) -> String {
    let magic = header.get(..4).unwrap_or_default();
    let starts = |starts: &[u8]| header.starts_with(starts);
    match magic {
        b"DDS " => dds::format(header).unwrap_or_else(|e| format!("a DDS file that {e}")),
        _ if starts(b"CFX") || starts(b"GFX") => "Scaleform movie".into(),
        _ if starts(b"FWS") || starts(b"CWS") || starts(b"ZWS") => "SWF movie".into(),
        _ => {
            let text: String = magic
                .iter()
                .map(|b| {
                    if b.is_ascii_graphic() {
                        char::from(*b)
                    } else {
                        '.'
                    }
                })
                .collect();
            format!("neither a DDS nor a movie ({text:?})")
        }
    }
}

/// Every picture the interface archives hold, ordered by hash so a report
/// and a sheet agree across runs. Each header is read and nothing else, so
/// a whole install's interface art costs a few hundred small reads.
pub fn textures(install: &Install) -> Vec<Texture> {
    let mut found: Vec<Texture> = install
        .iter()
        .filter(|(_, located)| is_ui_archive(install.archive_path(located.archive)))
        .map(|(hash, located)| {
            let archive = install
                .archive_path(located.archive)
                .file_name()
                .map_or_else(String::new, |name| name.to_string_lossy().into_owned());
            let mut texture = Texture {
                hash: *hash,
                archive,
                stored: u64::from(located.entry.size),
                width: 0,
                height: 0,
                format: "unreadable".into(),
            };
            let header = install.read_hash_prefix(*hash, HEADER);
            match header {
                Some(Ok(bytes)) => {
                    texture.format = describe(&bytes);
                    if let Ok((width, height)) = dds::size(&bytes) {
                        texture.width = width;
                        texture.height = height;
                    }
                }
                Some(Err(e)) => texture.format = format!("unreadable ({e})"),
                None => texture.format = "missing from the install".into(),
            }
            texture
        })
        .collect();
    found.sort_by_key(|texture| texture.hash);
    found
}

/// A picture of one texture, and the reason it is not there.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SheetReport {
    pub sheet: Sheet,
    /// How many cells hold a decoded picture.
    pub drawn: usize,
    /// The textures that could not be decoded, with the reader's reason.
    pub skipped: Vec<(u64, String)>,
}

/// Images of size `width` by `height`, four bytes a texel, row by row from
/// the top, as the DDS reader gives them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sheet {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// The space behind the pictures: a dark grey, so a picture's own dark
/// edges are told from nothing drawn at all.
pub const BACKGROUND: [u8; 4] = [22, 24, 28, 255];
/// The frame round a picture that was drawn.
pub const BORDER: [u8; 4] = [64, 64, 70, 255];
/// The frame round a picture that could not be drawn, so a gap is seen
/// rather than wondered at.
pub const MISSING: [u8; 4] = [120, 40, 40, 255];

/// Draw a grid of pictures: `tile` texels a side each, one texel of frame
/// around it, `columns` across. A picture keeps its shape inside its cell
/// and sits in the middle of it. A cell with no picture is left dark with a
/// red frame, so a texture the reader could not decode still takes its
/// place and cannot shift the rest.
pub fn sheet_of(pictures: &[Option<&Decoded>], tile: u32, columns: u32) -> Sheet {
    let tile = tile.max(1);
    let columns = columns.max(1);
    let cell = tile + 2;
    let rows = (pictures.len() as u32).div_ceil(columns).max(1);
    let width = columns * cell;
    let height = rows * cell;
    let mut sheet = Sheet {
        width,
        height,
        rgba: BACKGROUND.repeat((width as usize) * (height as usize)),
    };
    for (index, picture) in pictures.iter().enumerate() {
        let index = index as u32;
        let left = (index % columns) * cell;
        let top = (index / columns) * cell;
        let frame = if picture.is_some() { BORDER } else { MISSING };
        frame_rect(&mut sheet, left, top, cell, frame);
        if let Some(picture) = picture {
            draw(&mut sheet, left + 1, top + 1, tile, picture);
        }
    }
    sheet
}

/// The install-facing sheet: decode each texture and draw it, keeping the
/// textures the reader could not decode in the report rather than dropping
/// them from the grid.
pub fn sheet(install: &Install, textures: &[Texture], tile: u32, columns: u32) -> SheetReport {
    let mut decoded: Vec<Option<Decoded>> = Vec::with_capacity(textures.len());
    let mut skipped = Vec::new();
    for texture in textures {
        if !texture.is_picture() {
            decoded.push(None);
            skipped.push((texture.hash, texture.format.clone()));
            continue;
        }
        let reader = install
            .read_hash(texture.hash)
            .and_then(Result::ok)
            .ok_or_else(|| "missing from the install".to_string())
            .and_then(|bytes| dds::read(&bytes));
        match reader {
            Ok(picture) => decoded.push(Some(dds::capped(&picture, tile))),
            Err(reason) => {
                decoded.push(None);
                skipped.push((texture.hash, reason));
            }
        }
    }
    let borrowed: Vec<Option<&Decoded>> = decoded.iter().map(Option::as_ref).collect();
    SheetReport {
        sheet: sheet_of(&borrowed, tile, columns),
        drawn: decoded.iter().filter(|picture| picture.is_some()).count(),
        skipped,
    }
}

/// A PPM (`P6`) of the sheet, which every image viewer reads and which
/// needs no encoder. The viewer's screenshots use the same format.
pub fn ppm(sheet: &Sheet) -> Vec<u8> {
    let mut bytes = format!("P6\n{} {}\n255\n", sheet.width, sheet.height).into_bytes();
    bytes.reserve((sheet.width as usize) * (sheet.height as usize) * 3);
    for texel in sheet.rgba.as_chunks::<4>().0 {
        bytes.extend_from_slice(&texel[..3]);
    }
    bytes
}

/// Fill a square of the sheet with one colour.
fn frame_rect(sheet: &mut Sheet, left: u32, top: u32, side: u32, colour: [u8; 4]) {
    for y in top..(top + side).min(sheet.height) {
        for x in left..(left + side).min(sheet.width) {
            put(sheet, x, y, colour);
        }
    }
}

fn put(sheet: &mut Sheet, x: u32, y: u32, colour: [u8; 4]) {
    let at = ((y * sheet.width + x) * 4) as usize;
    if let Some(texel) = sheet.rgba.get_mut(at..at + 4) {
        texel.copy_from_slice(&colour);
    }
}

/// The size a `width` by `height` picture takes inside a `box_side` square
/// with its shape kept, never smaller than one texel.
pub fn fit(width: u32, height: u32, box_side: u32) -> (u32, u32) {
    let width = width.max(1);
    let height = height.max(1);
    let box_side = box_side.max(1);
    let scale = (box_side as f32 / width as f32).min(box_side as f32 / height as f32);
    let scaled = |side: u32| ((side as f32 * scale).round() as u32).clamp(1, box_side);
    (scaled(width), scaled(height))
}

/// Draw a picture into a square, keeping its shape and centring it. The
/// sampling is nearest, which is right for an identification sheet: a
/// smooth scale would blur the edges that tell one frame from another.
fn draw(sheet: &mut Sheet, left: u32, top: u32, tile: u32, picture: &Decoded) {
    let (width, height) = fit(picture.width, picture.height, tile);
    let left = left + (tile - width) / 2;
    let top = top + (tile - height) / 2;
    for y in 0..height {
        for x in 0..width {
            let sx = (x * picture.width / width).min(picture.width - 1);
            let sy = (y * picture.height / height).min(picture.height - 1);
            let at = ((sy * picture.width + sx) * 4) as usize;
            let texel = &picture.rgba[at..at + 4];
            put(sheet, left + x, top + y, texel.try_into().unwrap());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn picture(width: u32, height: u32) -> Decoded {
        let mut rgba = Vec::with_capacity((width * height * 4) as usize);
        for i in 0..width * height {
            rgba.extend([(i % 256) as u8, 10, 20, 255]);
        }
        Decoded {
            width,
            height,
            rgba,
        }
    }

    #[test]
    fn a_gfx_archive_is_the_interface_art() {
        assert!(is_ui_archive(std::path::Path::new(
            "/game/Assets/main_gfx_1.tor"
        )));
        assert!(is_ui_archive(std::path::Path::new(
            "C:/game/swtor/retailclient/main_gfx_1.tor"
        )));
        assert!(!is_ui_archive(std::path::Path::new(
            "/game/Assets/swtor_main_art_area_all_misc_1.tor"
        )));
        assert!(!is_ui_archive(std::path::Path::new(
            "/game/Assets/swtor_main_anim_1.tor"
        )));
    }

    #[test]
    fn the_sheet_has_a_cell_for_every_picture() {
        let first = picture(8, 8);
        let second = picture(8, 4);
        let cells = [Some(&first), Some(&second), None];
        let sheet = sheet_of(&cells, 8, 2);
        assert_eq!(sheet.width, 2 * 10);
        assert_eq!(sheet.height, 2 * 10);
        assert_eq!(sheet.rgba.len(), (20 * 20 * 4) as usize);
        // The third cell is the missing one, so it is framed red: it sits
        // at the second row's first column, and the frame fills the cell.
        let missing = ((10 + 1) * 20 + 1) * 4;
        assert_eq!(&sheet.rgba[missing..missing + 4], &MISSING);
    }

    #[test]
    fn a_picture_keeps_its_shape_in_its_cell() {
        assert_eq!(fit(2048, 1024, 96), (96, 48));
        assert_eq!(fit(1024, 2048, 96), (48, 96));
        assert_eq!(fit(64, 64, 96), (96, 96));
        assert_eq!(fit(1, 4096, 96), (1, 96));
    }

    #[test]
    fn the_ppm_names_its_size_and_holds_three_bytes_a_texel() {
        let sheet = Sheet {
            width: 2,
            height: 1,
            rgba: vec![1, 2, 3, 255, 4, 5, 6, 128],
        };
        let ppm = ppm(&sheet);
        assert!(ppm.starts_with(b"P6\n2 1\n255\n"));
        assert_eq!(&ppm[ppm.len() - 6..], &[1, 2, 3, 4, 5, 6]);
    }
}
