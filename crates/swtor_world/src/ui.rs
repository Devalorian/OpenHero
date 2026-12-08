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
///
/// The installs disagree about the spelling. An older one kept the art in
/// `main_gfx_1.tor` under `swtor/retailclient`, and the current one keeps it
/// in `swtor_main_gfx_assets_1.tor` under `Assets`, so the test is for the
/// archive's family rather than for the start of its name: the words
/// `main_gfx` between underscores, with any platform or language prefix
/// (`swtor_`, `swtor_en-us_`) before them.
pub fn is_ui_archive(path: &std::path::Path) -> bool {
    let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
        return false;
    };
    let name = name.to_ascii_lowercase();
    let stem = name.strip_suffix(".tor").unwrap_or(&name);
    // `main_gfx` is a word of its own, so `swtor_main_gfx_assets_1` answers
    // and `swtor_main_art_area_all_misc_1` does not.
    stem.split('_')
        .collect::<Vec<_>>()
        .windows(2)
        .any(|pair| pair == ["main", "gfx"])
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
    build(pictures, tile, columns, false)
}

/// The same grid with each cell's index drawn in its corner, in hex. The
/// index counts the pictures in the order the sheet was given them, so a
/// person naming the art reads the number off the picture and looks the
/// hash up in `tor ui`'s own numbered listing. Without it the only way to
/// tell two similar frames apart is to count columns and rows.
pub fn sheet_of_numbered(pictures: &[Option<&Decoded>], tile: u32, columns: u32) -> Sheet {
    build(pictures, tile, columns, true)
}

fn build(pictures: &[Option<&Decoded>], tile: u32, columns: u32, numbered: bool) -> Sheet {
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
        fill_rect(&mut sheet, left, top, cell, cell, frame);
        if let Some(picture) = picture {
            draw(&mut sheet, left + 1, top + 1, tile, picture);
        }
        if numbered {
            label(
                &mut sheet,
                left + 1,
                top + 1,
                index as usize,
                label_scale(tile),
            );
        }
    }
    sheet
}

/// The install-facing sheet: decode each texture and draw it, keeping the
/// textures the reader could not decode in the report rather than dropping
/// them from the grid.
pub fn sheet(
    install: &Install,
    textures: &[Texture],
    tile: u32,
    columns: u32,
    numbered: bool,
) -> SheetReport {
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
        sheet: build(&borrowed, tile, columns, numbered),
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

/// Fill a rectangle of the sheet with one colour, clipped to its edges.
fn fill_rect(sheet: &mut Sheet, left: u32, top: u32, width: u32, height: u32, colour: [u8; 4]) {
    for y in top..(top + height).min(sheet.height) {
        for x in left..(left + width).min(sheet.width) {
            put(sheet, x, y, colour);
        }
    }
}

/// Two hex digits in a 3 by 5 pixel font, at a scale that grows with the
/// cell. Only the characters an index needs are in it, so a sheet has no
/// font file and no dependency to draw a number.
const GLYPHS: [[u8; 5]; 16] = [
    [0b111, 0b101, 0b101, 0b101, 0b111], // 0
    [0b010, 0b110, 0b010, 0b010, 0b111], // 1
    [0b111, 0b001, 0b111, 0b100, 0b111], // 2
    [0b111, 0b001, 0b111, 0b001, 0b111], // 3
    [0b101, 0b101, 0b111, 0b001, 0b001], // 4
    [0b111, 0b100, 0b111, 0b001, 0b111], // 5
    [0b111, 0b100, 0b111, 0b101, 0b111], // 6
    [0b111, 0b001, 0b001, 0b001, 0b001], // 7
    [0b111, 0b101, 0b111, 0b101, 0b111], // 8
    [0b111, 0b101, 0b111, 0b001, 0b111], // 9
    [0b111, 0b101, 0b111, 0b101, 0b101], // a
    [0b110, 0b101, 0b110, 0b101, 0b110], // b
    [0b111, 0b100, 0b100, 0b100, 0b111], // c
    [0b110, 0b101, 0b101, 0b101, 0b110], // d
    [0b111, 0b100, 0b111, 0b100, 0b111], // e
    [0b111, 0b100, 0b111, 0b100, 0b100], // f
];

/// The backing behind a label, dark enough to read white on and dark
/// enough not to be mistaken for art.
const LABEL_BACKING: [u8; 4] = [6, 6, 8, 255];
/// The label's own colour.
const LABEL_INK: [u8; 4] = [240, 240, 240, 255];

/// How much a label is enlarged for a cell of this size: legible at the
/// 96 texel sheet a whole archive needs and larger on a close look.
fn label_scale(tile: u32) -> u32 {
    (tile / 48).max(1)
}

/// Draw `index` as two hex digits in the corner of a cell, backed by a dark
/// rectangle so the number reads over any art.
fn label(sheet: &mut Sheet, left: u32, top: u32, index: usize, scale: u32) {
    let text = format!("{index:02x}");
    let scale = scale.max(1);
    let width = text.len() as u32 * 4 * scale;
    let height = 5 * scale;
    fill_rect(sheet, left, top, width + 2, height + 2, LABEL_BACKING);
    for (i, digit) in text.chars().enumerate() {
        let Some(value) = digit.to_digit(16) else {
            continue;
        };
        let glyph = &GLYPHS[value as usize];
        for (row, bits) in glyph.iter().enumerate() {
            for column in 0..3u32 {
                if bits & (1 << (2 - column)) == 0 {
                    continue;
                }
                let x = left + 1 + (i as u32) * 4 * scale + column * scale;
                let y = top + 1 + (row as u32) * scale;
                fill_rect(sheet, x, y, scale, scale, LABEL_INK);
            }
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

/// A picture with the name a person gave it, from `data/ui/pictures.txt`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Named {
    pub name: String,
    pub hash: u64,
}

/// Where the table lives, under the repository's `data/`.
pub const TABLE: &str = "data/ui/pictures.txt";

/// Read the name table: `name hash` a line, `#` starting a comment, and a
/// name of letters, digits, `.`, `_` or `-`. A name used twice, two names
/// for one picture, a hash that is not sixteen hex digits or a stray word
/// is reported with its line number, never skipped: a table that loses a
/// line without saying so would put the wrong picture behind a widget.
pub fn read_names(text: &str) -> Result<Vec<Named>, String> {
    let mut named: Vec<Named> = Vec::new();
    for (number, line) in text.lines().enumerate() {
        let line = line.split('#').next().unwrap_or_default().trim();
        if line.is_empty() {
            continue;
        }
        let line_number = number + 1;
        let mut words = line.split_whitespace();
        let name = words.next().unwrap_or_default();
        let Some(hash) = words.next() else {
            return Err(format!("line {line_number}: `{name}` has no hash"));
        };
        if words.next().is_some() {
            return Err(format!(
                "line {line_number}: `{name}` has more than a name and a hash"
            ));
        }
        if !name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
        {
            return Err(format!(
                "line {line_number}: `{name}` holds a character a name should not"
            ));
        }
        if hash.len() != 16 || !hash.chars().all(|c| c.is_ascii_hexdigit()) {
            return Err(format!("line {line_number}: `{hash}` is not 16 hex digits"));
        }
        let hash = u64::from_str_radix(hash, 16).unwrap_or_default();
        if named.iter().any(|other| other.name == name) {
            return Err(format!("line {line_number}: `{name}` is named twice"));
        }
        if let Some(other) = named.iter().find(|other| other.hash == hash) {
            return Err(format!(
                "line {line_number}: `{name}` is the same picture as `{}`",
                other.name
            ));
        }
        named.push(Named {
            name: name.to_string(),
            hash,
        });
    }
    Ok(named)
}

/// The name a table gives a picture, if it has one.
pub fn name_of(names: &[Named], hash: u64) -> Option<&str> {
    names
        .iter()
        .find(|named| named.hash == hash)
        .map(|named| named.name.as_str())
}

/// Where the game keeps the GUI profile: one node for every HUD element,
/// with the anchor, the offset, the scale, the alpha and whether it is
/// shown. A HUD element's place comes from here rather than from a number
/// typed into the viewer, so a player's own layout is the layout drawn.
pub const PROFILE: &str = "/resources/gfx/profiles/default.xml";

/// One HUD element as the profile places it. `alignment` is the game's own
/// anchor code, where 8 is the bottom centre of the screen.
#[derive(Debug, Clone, PartialEq)]
pub struct Element {
    pub name: String,
    pub alignment: u32,
    pub x: f32,
    pub y: f32,
    /// The element's own size, where the profile gives one; 0 where it does not.
    /// A chat panel and the mission tracker carry it, a unit frame does not.
    pub width: f32,
    pub height: f32,
    pub scale: f32,
    pub alpha: f32,
    pub enabled: bool,
    /// Every other number the element carries, in the order the file gives
    /// them. A unit frame's own geometry lives here: the operations frame
    /// keeps its columns, its groups and its health size this way.
    pub numbers: Vec<(String, f32)>,
}

impl Element {
    /// Where the anchor code puts the element's own reference corner on a
    /// screen of this size. The offsets are measured from that corner: a
    /// left-hand code counts x rightwards from the left edge, a right-hand
    /// code counts it leftwards, a top code counts y down from the top edge,
    /// and a bottom code counts it up from the bottom edge, which is why those
    /// y values are negative. The two codes on the side edges count y from the
    /// middle of the screen.
    ///
    /// The codes are the game's own `ALIGN_*` names, read from the constant
    /// pool of `ui_hud` in the order they are declared there: 1 top left,
    /// 2 bottom left, 3 left, 4 top right, 5 bottom right, 6 right, 7 top
    /// centre, 8 bottom centre and 9 centre. No element in this install uses
    /// 9, so it reads as the centre, and so does 0, which means the element
    /// keeps its own default.
    pub fn place(&self, screen: (f32, f32)) -> (f32, f32) {
        let (width, height) = screen;
        let (x, y) = match self.alignment {
            1 => (0.0, 0.0),
            2 => (0.0, height),
            3 => (0.0, height / 2.0),
            4 => (width, 0.0),
            5 => (width, height),
            6 => (width, height / 2.0),
            7 => (width / 2.0, 0.0),
            8 => (width / 2.0, height),
            _ => (width / 2.0, height / 2.0),
        };
        (x + self.x, y + self.y)
    }

    /// The anchor code said as words, for a report a person reads.
    pub fn anchor_name(&self) -> &'static str {
        match self.alignment {
            1 => "top left",
            2 => "bottom left",
            3 => "left",
            4 => "top right",
            5 => "bottom right",
            6 => "right",
            7 => "top centre",
            8 => "bottom centre",
            9 => "centre",
            _ => "default",
        }
    }

    fn blank(name: String) -> Self {
        Self {
            name,
            alignment: 0,
            x: 0.0,
            y: 0.0,
            width: 0.0,
            height: 0.0,
            scale: 1.0,
            alpha: 100.0,
            enabled: true,
            numbers: Vec::new(),
        }
    }
}

/// Read the GUI profile. Each element is a tag of its own with fields under
/// it, and the fields this reader takes are the six that place an element on
/// the screen. The rest, which decide buffs, sorting and flipping, are left
/// alone for the HUD to ask for when it needs them.
pub fn read_profile(text: &str) -> Result<Vec<Element>, String> {
    let mut elements: Vec<Element> = Vec::new();
    let mut open: Option<Element> = None;
    for (number, line) in text.lines().enumerate() {
        let line = line.trim();
        let line_number = number + 1;
        if line.is_empty() || line.starts_with("<?") {
            continue;
        }
        if let Some(name) = line.strip_prefix("</") {
            let name = name.trim_end_matches('>');
            // `</GUIProfile>` closes the file's own root, which is not an
            // element; anything else closing with nothing open is a fault.
            if name == "GUIProfile" && open.is_none() {
                continue;
            }
            let Some(element) = open.take() else {
                return Err(format!(
                    "line {line_number}: `{name}` closes an element that was not open"
                ));
            };
            if element.name != name {
                return Err(format!(
                    "line {line_number}: `{name}` closes `{}`",
                    element.name
                ));
            }
            elements.push(element);
            continue;
        }
        if !line.contains(' ') {
            // A bare tag: the element's own name.
            if let Some(element) = open.take() {
                return Err(format!(
                    "line {line_number}: `{}` starts inside `{}`",
                    line, element.name
                ));
            }
            open = Some(Element::blank(line.trim_matches(['<', '>']).to_string()));
            continue;
        }
        // The root tag, `<GUIProfile Version="5">`, and nothing else, comes
        // before the first element.
        let Some(element) = open.as_mut() else {
            continue;
        };
        let key = line
            .trim_start_matches('<')
            .split([' ', '/'])
            .next()
            .unwrap_or_default();
        // A tag with no Value is a flag the element sets, and nothing to read.
        let Some(value) = line
            .split_once("Value=\"")
            .and_then(|(_, rest)| rest.split_once('"'))
            .map(|(value, _)| value)
        else {
            continue;
        };
        // A field this reader places the element with, or any other number the
        // element keeps for itself. A word where a number belongs is an error
        // only for the six, because a colour or a name is a word by design.
        let placed = matches!(
            key,
            "anchorXOffset"
                | "anchorOffsetX"
                | "anchorYOffset"
                | "anchorOffsetY"
                | "anchorAlignment"
                | "width"
                | "height"
                | "Width"
                | "Height"
                | "scale"
                | "alpha"
                | "enabled"
        );
        let Ok(value) = value.parse::<f32>() else {
            if placed {
                return Err(format!(
                    "line {line_number}: `{key}` is `{value}`, not a number"
                ));
            }
            continue;
        };
        // The profile spells the offsets two ways: a unit frame says
        // `anchorXOffset`, a chat panel says `anchorOffsetX`.
        match key {
            "anchorXOffset" | "anchorOffsetX" => element.x = value,
            "anchorYOffset" | "anchorOffsetY" => element.y = value,
            "anchorAlignment" => element.alignment = value as u32,
            "width" | "Width" => element.width = value,
            "height" | "Height" => element.height = value,
            "scale" => element.scale = value,
            "alpha" => element.alpha = value,
            "enabled" => element.enabled = value != 0.0,
            _ => element.numbers.push((key.to_string(), value)),
        }
    }
    if let Some(element) = open {
        return Err(format!("`{}` is never closed", element.name));
    }
    if elements.is_empty() {
        return Err("the profile has no elements".to_string());
    }
    Ok(elements)
}

/// Read the install's own GUI profile.
pub fn profile(install: &Install) -> Result<Vec<Element>, String> {
    let bytes = install
        .read(PROFILE)
        .ok_or_else(|| format!("{PROFILE}: not in any archive"))?
        .map_err(|e| format!("{PROFILE}: {e}"))?;
    read_profile(&String::from_utf8_lossy(&bytes))
}

/// What a table makes of an install: the names that are pictures, the ones
/// no picture answers to, and how many pictures still have no name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NameReport {
    pub matched: usize,
    /// Named hashes the interface archives do not hold. A patch that drops
    /// art, or a hash typed wrong, shows here rather than as an empty cell.
    pub not_in_the_archive: Vec<Named>,
    /// Pictures with no name yet, so the table's own progress is a number.
    pub unnamed: usize,
}

/// Check a table against the install's pictures.
pub fn check_names(install: &Install, names: &[Named]) -> NameReport {
    let pictures = textures(install);
    let held: Vec<u64> = pictures
        .iter()
        .filter(|texture| texture.is_picture())
        .map(|texture| texture.hash)
        .collect();
    let named_hashes: Vec<u64> = names
        .iter()
        .map(|named| named.hash)
        .filter(|hash| held.contains(hash))
        .collect();
    NameReport {
        matched: named_hashes.len(),
        not_in_the_archive: names
            .iter()
            .filter(|named| !held.contains(&named.hash))
            .cloned()
            .collect(),
        unnamed: held
            .iter()
            .filter(|hash| !named_hashes.contains(hash))
            .count(),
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
    fn the_assets_install_names_its_gfx_archive_differently() {
        // The current install spells it `swtor_main_gfx_assets_1.tor`, the
        // one archive the game keeps its interface art in.
        assert!(is_ui_archive(std::path::Path::new(
            "/game/Assets/swtor_main_gfx_assets_1.tor"
        )));
        assert!(is_ui_archive(std::path::Path::new(
            "/game/Assets/swtor_en-us_main_gfx_1.tor"
        )));
        // The words alone are not enough: `main` and `gfx` must sit beside
        // each other, so a `main_` archive that holds something else is out.
        assert!(!is_ui_archive(std::path::Path::new(
            "/game/Assets/swtor_main_gfxness_1.tor"
        )));
        assert!(!is_ui_archive(std::path::Path::new(
            "/game/Assets/swtor_main_art_gfx_1.tor"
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

#[cfg(test)]
mod naming_tests {
    use super::*;

    #[test]
    fn a_name_table_reads_names_and_hashes() {
        let text =
            "# a comment\ntarget.ring 005afae1545a9467\n\ncast.bar\t015ab88193777a38  # trailing\n";
        let names = read_names(text).unwrap();
        assert_eq!(names.len(), 2);
        assert_eq!(names[0].name, "target.ring");
        assert_eq!(names[1].hash, 0x015a_b881_9377_7a38);
        assert_eq!(name_of(&names, 0x005a_fae1_545a_9467), Some("target.ring"));
        assert_eq!(name_of(&names, 1), None);
    }

    #[test]
    fn a_short_hash_is_reported_with_its_line() {
        let err = read_names("a 1234").unwrap_err();
        assert!(err.contains("line 1"), "{err}");
        assert!(err.contains("16 hex digits"), "{err}");
    }

    #[test]
    fn one_picture_cannot_have_two_names() {
        let err = read_names("a 0000000000000001\nb 0000000000000001").unwrap_err();
        assert!(err.contains("the same picture as `a`"), "{err}");
    }

    #[test]
    fn a_name_cannot_be_used_twice() {
        let err = read_names("a 0000000000000001\na 0000000000000002").unwrap_err();
        assert!(err.contains("named twice"), "{err}");
    }

    #[test]
    fn the_index_is_drawn_in_the_cells_corner() {
        let mut rgba = Vec::new();
        for _ in 0..64 {
            rgba.extend([200, 200, 200, 255]);
        }
        let picture = Decoded {
            width: 8,
            height: 8,
            rgba,
        };
        let plain = sheet_of(&[Some(&picture)], 48, 1);
        let numbered = sheet_of_numbered(&[Some(&picture)], 48, 1);
        let at = (plain.width as usize + 1) * 4;
        assert_eq!(&numbered.rgba[at..at + 4], &LABEL_BACKING);
        assert_ne!(&plain.rgba[at..at + 4], &LABEL_BACKING);
    }

    #[test]
    fn the_shipped_table_reads() {
        // The table starts with the one picture that has been looked at and
        // grows a name at a time, so this holds it to being readable rather
        // than to a count that would fail every time a line is added.
        let names = read_names(include_str!("../../../data/ui/pictures.txt"))
            .expect("the shipped table reads");
        assert!(!names.is_empty(), "the shipped table names nothing");
    }
}

#[cfg(test)]
mod profile_tests {
    use super::*;

    const SAMPLE: &str = "<GUIProfile Version=\"5\">\r\n\t<PlayerPortrait>\r\n\t\t<anchorXOffset Type=\"3\" Value=\"-245.000000\" />\r\n\t\t<anchorAlignment Type=\"3\" Value=\"8.000000\" />\r\n\t\t<anchorYOffset Type=\"3\" Value=\"-41.000000\" />\r\n\t\t<scale Type=\"3\" Value=\"1.000000\" />\r\n\t\t<enabled Type=\"2\" Value=\"0\" />\r\n\t\t<FlipHorizontal Type=\"2\" Value=\"1\" />\r\n\t</PlayerPortrait>\r\n\t<QuickBar1>\r\n\t\t<anchorXOffset Type=\"3\" Value=\"0.000000\" />\r\n\t</QuickBar1>\r\n</GUIProfile>\r\n";

    #[test]
    fn the_profile_gives_each_element_its_place() {
        let elements = read_profile(SAMPLE).expect("the sample reads");
        assert_eq!(elements.len(), 2);
        let player = &elements[0];
        assert_eq!(player.name, "PlayerPortrait");
        assert_eq!(player.alignment, 8);
        assert!((player.x + 245.0).abs() < 1e-6);
        assert!((player.y + 41.0).abs() < 1e-6);
        assert!((player.scale - 1.0).abs() < 1e-6);
        assert!(!player.enabled, "enabled 0 means the element is off");
        let bar = &elements[1];
        assert_eq!(bar.name, "QuickBar1");
        assert!(
            (bar.scale - 1.0).abs() < 1e-6,
            "a field left out keeps its default"
        );
        assert!((bar.alpha - 100.0).abs() < 1e-6);
        assert!(bar.enabled);
    }

    #[test]
    fn a_field_that_should_be_a_number_is_reported_with_its_line() {
        let text = "<P>\r\n\t<anchorAlignment Type=\"3\" Value=\"8.000000\" />\r\n\t<scale Type=\"3\" Value=\"big\" />\r\n</P>\r\n";
        let error = read_profile(text).expect_err("a word is not a number");
        assert!(error.starts_with("line 3:"), "{error}");
        assert!(error.contains("scale"), "{error}");
    }

    #[test]
    fn the_real_profile_names_the_player_frame() {
        let Some(root) = Install::find() else {
            return;
        };
        let Ok(install) = Install::open(&root) else {
            return;
        };
        let elements = profile(&install).expect("the install has a profile");
        let player = elements
            .iter()
            .find(|element| element.name == "PlayerPortrait")
            .expect("the profile places the player's frame");
        assert_eq!(player.alignment, 8);
    }

    #[test]
    fn a_panel_gives_its_offset_and_size_the_other_way_round() {
        let text = "<GUIProfile Version=\"5\">\r\n\t<ChatPanel_1>\r\n\t\t<anchorAlignment Type=\"3\" Value=\"1.000000\" />\r\n\t\t<anchorOffsetX Type=\"3\" Value=\"340.000000\" />\r\n\t\t<anchorOffsetY Type=\"3\" Value=\"12.000000\" />\r\n\t\t<width Type=\"3\" Value=\"400.000000\" />\r\n\t\t<height Type=\"3\" Value=\"200.000000\" />\r\n\t</ChatPanel_1>\r\n\t<MissionTracker>\r\n\t\t<anchorAlignment Type=\"3\" Value=\"4.000000\" />\r\n\t\t<Height Type=\"3\" Value=\"500.000000\" />\r\n\t</MissionTracker>\r\n</GUIProfile>\r\n";
        let elements = read_profile(text).expect("the sample reads");
        let chat = &elements[0];
        assert_eq!(
            chat.x, 340.0,
            "a chat panel spells its x offset the other way"
        );
        assert_eq!(chat.y, 12.0);
        assert_eq!(chat.width, 400.0);
        assert_eq!(chat.height, 200.0);
        let tracker = &elements[1];
        assert_eq!(tracker.height, 500.0, "the tracker gives only a height");
        assert_eq!(tracker.width, 0.0, "a size left out stays at nothing");
    }

    #[test]
    fn the_anchor_codes_place_the_bars_and_the_frames() {
        let screen = (1920.0, 1080.0);
        let at = |alignment: u32, x: f32, y: f32| {
            let mut element = Element::blank("probe".to_string());
            element.alignment = alignment;
            element.x = x;
            element.y = y;
            element.place(screen)
        };
        let close =
            |a: (f32, f32), b: (f32, f32)| (a.0 - b.0).abs() < 0.01 && (a.1 - b.1).abs() < 0.01;
        assert!(
            close(at(8, -245.0, -41.0), (715.0, 1039.0)),
            "the player's frame"
        );
        assert!(
            close(at(8, 245.0, -41.0), (1205.0, 1039.0)),
            "the target's frame"
        );
        assert!(close(at(4, -0.5, 0.0), (1919.5, 0.0)), "the minimap");
        assert!(
            close(at(5, -0.6, -0.6), (1919.4, 1079.4)),
            "the utility bar"
        );
        assert!(
            close(at(1, 20.0, 269.5), (20.0, 269.5)),
            "the social notifications"
        );
        assert!(
            close(at(3, 0.0, -40.3), (0.0, 499.7)),
            "the third party frame"
        );
        assert!(
            close(at(6, 27.0, 0.0), (1947.0, 540.0)),
            "right edge, middle"
        );
        assert!(close(at(7, 0.0, 44.0), (960.0, 44.0)), "the phase label");
        assert!(
            close(at(2, 108.0, -200.0), (108.0, 880.0)),
            "the fourth action bar"
        );
        assert!(
            close(at(3, 0.0, 95.4), (0.0, 635.4)),
            "the second party frame"
        );
        assert!(
            close(at(6, -1.1, 27.0), (1918.9, 567.0)),
            "the achievement tracker"
        );
    }
}
