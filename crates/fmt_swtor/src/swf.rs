//! Scaleform movies written, not read: the interface's elements, assembled.
//!
//! `gfx` reads the game's own movies. This module is its other half, and it
//! exists for two jobs the game's files cannot do for us:
//!
//! - **a menu the game never had.** A movie is built from the pieces the
//!   interface already uses: a rectangle cut out of one of the 130
//!   `bwa_uitexture_<n>.dds` sheets ([`Movie::piece`]), a flat colour
//!   ([`Movie::solid`]), a text field in the game's own font
//!   ([`Movie::text`]), and sprites to group them ([`Movie::sprite`]).
//!   [`nine_slice`] stretches one cut into a frame without stretching its
//!   corners.
//! - **an element added to a movie that already exists.** [`insert`] splices
//!   a built block of tags into one of the game's movies at frame 1, so the
//!   game keeps its own windows and we add to them.
//!
//! What is written is the game's own container, `CFX`: the same tags, the
//! same picture requests (tag 1009), the same cuts (tag 1008) and the same
//! exported symbol names (tag 56) that `tor gfx --layout` prints. That is
//! deliberate. A movie built here then goes through `flash_hud`'s converter
//! exactly as the game's do, so its cuts become bitmaps by the one path that
//! is already tested against the install, and it can be spliced into a
//! converted movie or converted beside it.
//!
//! The tags are plain SWF, with Scaleform's three added. Every one this
//! writes is read back by `swf`, the crate Ruffle itself parses with, in this
//! module's tests; `gfx` reads the pictures, the cuts and the exported
//! symbols back too. Two numbers are the ones that bite: a shape's bitmap
//! fill maps a picture's texels to twips at a scale of 20 (one texel is one
//! pixel), and a placement's matrix is 16.16 for scale and twips for
//! translation.

use miniz_oxide::deflate::compress_to_vec_zlib;
use miniz_oxide::inflate::decompress_to_vec_zlib_with_limit;

use crate::gfx::{MAX_INFLATED, Rect};

/// The container version this writes. The install's movies are 8 to 11; 10
/// is what most of them are, and what a `DefineShape3` fill and a device-font
/// text field need.
pub const VERSION: u8 = 10;

/// One tag's code and body, with its header, as it sits in a movie body.
fn tag(code: u16, body: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(body.len() + 6);
    if body.len() < 0x3f {
        out.extend_from_slice(&((code << 6) | body.len() as u16).to_le_bytes());
    } else {
        out.extend_from_slice(&((code << 6) | 0x3f).to_le_bytes());
        out.extend_from_slice(&(body.len() as u32).to_le_bytes());
    }
    out.extend_from_slice(body);
    out
}

/// A tag from a movie body: its code, the body after the tag header, the
/// whole tag with the header, and where the next one starts.
type Walked<'a> = (u16, &'a [u8], &'a [u8], usize);

/// The next tag at `at`, or `None` when the bytes run out.
fn next_tag(body: &[u8], at: usize) -> Option<Walked<'_>> {
    let header = u16::from_le_bytes(body.get(at..at + 2)?.try_into().ok()?);
    let code = header >> 6;
    let mut length = usize::from(header & 0x3f);
    let mut start = at + 2;
    if length == 0x3f {
        length = u32::from_le_bytes(body.get(start..start + 4)?.try_into().ok()?) as usize;
        start += 4;
    }
    let end = start.checked_add(length).filter(|end| *end <= body.len())?;
    Some((code, &body[start..end], &body[at..end], end))
}

/// Every tag code whose body begins with a character id, so an injector can
/// hand out ids a movie does not already use. The list is deliberately wider
/// than what this module writes: a button, a font and a text field all claim
/// ids, and a collision would draw the wrong thing.
const ID_TAGS: [u16; 27] = [
    2, 6, 7, 10, 11, 14, 17, 20, 21, 22, 32, 33, 34, 35, 36, 37, 39, 40, 46, 48, 62, 75, 83, 84,
    88, 1008, 1009,
];

/// The highest character id a movie declares, or 0 when it declares none.
/// An injected block numbers its own characters from here.
pub fn highest_character(movie: &[u8]) -> Result<u16, String> {
    let body = inflate(movie)?;
    let mut at = header_end(&body)?;
    let mut highest = 0;
    while let Some((code, data, _, next)) = next_tag(&body, at) {
        at = next;
        if code == 0 {
            break;
        }
        if ID_TAGS.contains(&code)
            && let Some(bytes) = data.get(..2)
        {
            highest = highest.max(u16::from_le_bytes([bytes[0], bytes[1]]));
        }
    }
    Ok(highest)
}

/// A movie's inflated body, whether it was stored as `CFX` (zlib), `GFX`
/// (plain) or a plain `FWS`.
fn inflate(movie: &[u8]) -> Result<Vec<u8>, String> {
    let magic = movie.get(..3).ok_or("the movie is empty")?;
    let data = movie.get(8..).ok_or("the movie header is short")?;
    match magic {
        b"CFX" | b"CWS" => decompress_to_vec_zlib_with_limit(data, MAX_INFLATED)
            .map_err(|e| format!("the movie did not inflate: {e:?}")),
        b"GFX" | b"FWS" => Ok(data.to_vec()),
        _ => Err("not a Scaleform or Flash movie".into()),
    }
}

/// Where a movie body's tags begin: the stage rectangle is 5 bits a side,
/// then the frame rate and the frame count, two bytes each.
fn header_end(body: &[u8]) -> Result<usize, String> {
    let nbits = usize::from(*body.first().ok_or("the movie body is empty")? >> 3);
    let end = (5 + 4 * nbits).div_ceil(8) + 4;
    if body.len() < end {
        return Err("the movie header is short".into());
    }
    Ok(end)
}

/// The frame count a movie says it has.
pub fn frames(movie: &[u8]) -> Result<u16, String> {
    let body = inflate(movie)?;
    let at = header_end(&body)?;
    Ok(u16::from_le_bytes([body[at - 2], body[at - 1]]))
}

/// Splice `block` — a movie's tags with no header and no end tag, as
/// [`Movie::tags`] gives them — into `movie` before the frame that ends
/// `frame` (1 is the first). The movie's own tags are copied unchanged and in
/// order, so its windows keep what they had.
///
/// A movie with fewer frames than `frame` gets the block appended before its
/// end tag, with as many show-frame tags as the block needs to be reached, and
/// its frame count raised. A looping movie therefore shows the added frame;
/// a movie that stops on its last frame does not, which is why frame 1 is the
/// useful place to add to a window that already exists.
///
/// The block must already be numbered above [`highest_character`]: build it
/// with [`Movie::first_character`] and the number this module returns plus
/// one.
pub fn insert(movie: &[u8], block: &[u8], frame: u16) -> Result<Vec<u8>, String> {
    if block.is_empty() {
        return Err("the block is empty".into());
    }
    let body = inflate(movie)?;
    let start = header_end(&body)?;
    let wanted = frame.max(1);
    let mut out = Vec::with_capacity(body.len() + block.len() + 8);
    out.extend_from_slice(&body[..start]);
    let mut at = start;
    let mut seen = 0u16;
    let mut placed = false;
    let mut end = None;
    while let Some((code, _, whole, next)) = next_tag(&body, at) {
        if code == 0 {
            end = Some(at);
            break;
        }
        if code == 1 {
            seen += 1;
            if !placed && seen == wanted {
                out.extend_from_slice(block);
                placed = true;
            }
        }
        out.extend_from_slice(whole);
        at = next;
    }
    let end = end.ok_or("the movie has no end tag")?;
    if placed {
        out.extend_from_slice(&body[end..]);
    } else {
        out.extend_from_slice(block);
        for _ in seen..wanted {
            out.extend_from_slice(&tag(1, &[]));
        }
        out[start - 2..start].copy_from_slice(&wanted.to_le_bytes());
        out.extend_from_slice(&body[end..]);
    }
    let mut built = Vec::with_capacity(out.len() + 8);
    built.extend_from_slice(movie.get(..8).ok_or("the movie header is short")?);
    built.extend_from_slice(&compress_to_vec_zlib(&out, 6));
    Ok(built)
}

/// A bit writer, most significant bit first, the way SWF packs its fields.
#[derive(Default)]
struct Writer {
    bits: Vec<u8>,
}

impl Writer {
    fn new() -> Self {
        Self::default()
    }

    /// `count` bits of `value`, two's complement for a negative one.
    fn push(&mut self, value: i32, count: u32) {
        for i in (0..count).rev() {
            self.bits.push(((value >> i) & 1) as u8);
        }
    }

    fn bytes(&mut self, bytes: &[u8]) {
        self.align();
        for byte in bytes {
            for i in (0..8).rev() {
                self.bits.push((byte >> i) & 1);
            }
        }
    }

    fn align(&mut self) {
        while !self.bits.len().is_multiple_of(8) {
            self.bits.push(0);
        }
    }

    fn take(&mut self) -> Vec<u8> {
        self.align();
        let mut out = vec![0u8; self.bits.len() / 8];
        for (i, bit) in self.bits.iter().enumerate() {
            out[i / 8] |= bit << (7 - i % 8);
        }
        out
    }
}

/// The signed bits a value needs, at least two: a one-bit field cannot hold a
/// sign, and SWF's `NumBits` fields count from two.
fn bits_for(values: &[i32]) -> u32 {
    values.iter().fold(2, |needed, value| {
        (2..=31)
            .find(|bits| {
                let low = -(1i64 << (bits - 1));
                let high = (1i64 << (bits - 1)) - 1;
                i64::from(*value) >= low && i64::from(*value) <= high
            })
            .map_or(needed, |bits| needed.max(bits as u32))
    })
}

/// A rectangle: its sides' width in bits, then the four edges in twips.
/// SWF stores them Xmin, Xmax, Ymin, Ymax, in that order.
fn rect(w: &mut Writer, x0: i32, y0: i32, x1: i32, y1: i32) {
    let bits = bits_for(&[x0, y0, x1, y1]);
    w.push(bits as i32, 5);
    for value in [x0, x1, y0, y1] {
        w.push(value, bits);
    }
    w.align();
}

/// Twips from pixels, the unit every rectangle and translation is stored in.
fn twips(pixels: f32) -> i32 {
    (pixels * 20.0).round() as i32
}

/// An affine transform: scale, then translation, which is all a menu needs.
/// Rotation is left out on purpose: the interface never turns its widgets,
/// and a field this does not write is a field that cannot be wrong.
fn matrix(w: &mut Writer, place: &Place) {
    let a = (place.scale_x * 65536.0).round() as i32;
    let d = (place.scale_y * 65536.0).round() as i32;
    let scale_bits = bits_for(&[a, d]);
    w.push(1, 1); // has a scale
    w.push(scale_bits as i32, 5);
    w.push(a, scale_bits);
    w.push(d, scale_bits);
    w.push(0, 1); // no rotation
    let (x, y) = (twips(place.x), twips(place.y));
    let move_bits = bits_for(&[x, y]);
    w.push(move_bits as i32, 5);
    w.push(x, move_bits);
    w.push(y, move_bits);
    w.align();
}

/// A filled rectangle's shape records: one style change to fill 1 at the
/// origin, four straight edges, and the end.
fn rect_records(w: &mut Writer, width: i32, height: i32, fill_bits: u32) {
    // Style change: no new styles, no line style, fill 1 on, fill 0 off,
    // move to the origin. These are the five flags after the record's type
    // bit, most significant first.
    w.push(0, 1);
    w.push(0b0_0_1_0_1, 5);
    let move_bits = bits_for(&[0]);
    w.push(move_bits as i32, 5);
    w.push(0, move_bits);
    w.push(0, move_bits);
    w.push(1, fill_bits);
    // Four axis-aligned straight edges: right, down, left, up.
    for (dx, dy) in [(width, 0), (0, height), (-width, 0), (0, -height)] {
        let bits = bits_for(&[dx, dy]);
        w.push(1, 1); // an edge record
        w.push(1, 1); // straight
        w.push(bits as i32 - 2, 4);
        w.push(0, 1); // on an axis
        w.push(i32::from(dx == 0), 1); // vertical
        if dx == 0 {
            w.push(dy, bits);
        } else {
            w.push(dx, bits);
        }
    }
    // A type bit and five flags, all zero: the last record.
    w.push(0, 6);
    w.align();
}

/// A `DefineShape2` (`tag 22`) that draws one texture region at its natural
/// size: the fill's matrix maps the picture's texels at one texel a pixel.
fn shape_piece(id: u16, region: u16, width: u16, height: u16) -> Vec<u8> {
    let mut w = Writer::new();
    w.bytes(&id.to_le_bytes());
    let (w_twips, h_twips) = (i32::from(width) * 20, i32::from(height) * 20);
    rect(&mut w, 0, 0, w_twips, h_twips);
    w.push(1, 8); // one fill style
    w.push(0x41, 8); // a clipped bitmap
    w.bytes(&region.to_le_bytes());
    let scale = 20 * 65536;
    let bits = bits_for(&[scale]);
    w.push(1, 1); // has a scale
    w.push(bits as i32, 5);
    w.push(scale, bits);
    w.push(scale, bits);
    w.push(0, 1); // no rotation
    let zero = bits_for(&[0]);
    w.push(zero as i32, 5);
    w.push(0, zero);
    w.push(0, zero);
    w.align();
    w.push(0, 8); // no line styles
    w.push(0x10, 8); // one bit of fill, no line bits
    rect_records(&mut w, w_twips, h_twips, 1);
    w.take()
}

/// A `DefineShape3` (`tag 32`) filled with one straight colour, for a
/// backdrop, a divider or a highlight.
fn shape_solid(id: u16, width: f32, height: f32, colour: [u8; 4]) -> Vec<u8> {
    let mut w = Writer::new();
    w.bytes(&id.to_le_bytes());
    let (w_twips, h_twips) = (twips(width), twips(height));
    rect(&mut w, 0, 0, w_twips, h_twips);
    w.push(1, 8); // one fill style
    w.push(0x00, 8); // a solid colour
    w.bytes(&colour);
    w.push(0, 8); // no line styles
    w.push(0x10, 8); // one bit of fill, no line bits
    rect_records(&mut w, w_twips, h_twips, 1);
    w.take()
}

/// How a text field lines its text up. The numbers are SWF's own.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Align {
    #[default]
    Left,
    Right,
    Centre,
    Justified,
}

impl Align {
    fn code(self) -> u8 {
        match self {
            Align::Left => 0,
            Align::Right => 1,
            Align::Centre => 2,
            Align::Justified => 3,
        }
    }
}

/// One editable text field: the game's own font, a size in pixels, a colour
/// and, optionally, the variable name the host sets the text through.
///
/// SWTOR's movies carry no glyphs of their own; their text resolves through
/// `swtor_fonts.gfx`, which `flash_hud` registers as Ruffle's device fonts. A
/// field written here names its font the same way, so `SWTOREuro` and the
/// other fifteen come out of the game's own font library rather than being
/// embedded in the movie.
#[derive(Debug, Clone, PartialEq)]
pub struct Text {
    /// The family name as `swtor_fonts.gfx` spells it: `SWTOREuro`,
    /// `Trajan Pro 3`, `Franklin Gothic`, `Aurek-Besh`...
    pub font: String,
    /// The font's height in pixels.
    pub size: f32,
    /// Straight (not premultiplied) RGBA.
    pub colour: [u8; 4],
    pub align: Align,
    pub wrap: bool,
    pub multiline: bool,
    /// A border around the field, for a box the player types in.
    pub border: bool,
    /// Whether the player can select and change the text.
    pub editable: bool,
    /// The variable name the text binds to, such as `openhero_title`:
    /// `flash_hud::FlashHud::set` writes it from Rust.
    pub variable: Option<String>,
    /// The text the field starts with. SWTOR writes `loc:<id>:<table>` here
    /// and the host's translator replaces it, so a menu's words are the same
    /// interface strings the game's own windows use.
    pub value: String,
}

impl Default for Text {
    fn default() -> Self {
        Self {
            font: "SWTOREuro".into(),
            size: 14.0,
            colour: [230, 226, 214, 255],
            align: Align::Left,
            wrap: true,
            multiline: true,
            border: false,
            editable: false,
            variable: None,
            value: String::new(),
        }
    }
}

/// A text field for a label: the default font, one size, one colour.
pub fn label(size: f32, value: &str) -> Text {
    Text {
        size,
        value: value.to_string(),
        ..Text::default()
    }
}

/// SWF's `EditTextFlag` bits, as `swf` (and so Ruffle) reads them.
mod edit_text_flags {
    pub const HAS_TEXT_COLOR: u16 = 1 << 2;
    pub const READ_ONLY: u16 = 1 << 3;
    pub const MULTILINE: u16 = 1 << 5;
    pub const WORD_WRAP: u16 = 1 << 6;
    pub const HAS_TEXT: u16 = 1 << 7;
    pub const BORDER: u16 = 1 << 11;
    pub const HAS_LAYOUT: u16 = 1 << 13;
    pub const HAS_FONT_CLASS: u16 = 1 << 15;
}

/// A `DefineEditText` (`tag 37`). The layout block has five fields, not the
/// four the specification lists: Ruffle (and so this) writes a leading space
/// after the indent.
fn define_text(id: u16, size: (f32, f32), text: &Text) -> Vec<u8> {
    use edit_text_flags::*;
    let mut flags = HAS_FONT_CLASS | HAS_TEXT_COLOR | HAS_LAYOUT;
    if !text.editable {
        flags |= READ_ONLY;
    }
    if text.multiline {
        flags |= MULTILINE;
    }
    if text.wrap {
        flags |= WORD_WRAP;
    }
    if text.border {
        flags |= BORDER;
    }
    if !text.value.is_empty() {
        flags |= HAS_TEXT;
    }
    let mut w = Writer::new();
    w.bytes(&id.to_le_bytes());
    rect(&mut w, 0, 0, twips(size.0), twips(size.1));
    w.bytes(&flags.to_le_bytes());
    // HasFont is clear, so there is no font id: the name in FontClass is what
    // Flash looks up in its device font table.
    w.bytes(text.font.as_bytes());
    w.bytes(&[0]);
    w.bytes(&(twips(text.size) as u16).to_le_bytes());
    w.bytes(&text.colour);
    w.push(text.align.code() as i32, 8);
    w.bytes(&0u16.to_le_bytes()); // left margin
    w.bytes(&0u16.to_le_bytes()); // right margin
    w.bytes(&0i16.to_le_bytes()); // indent
    w.bytes(&0i16.to_le_bytes()); // leading
    w.bytes(text.variable.as_deref().unwrap_or_default().as_bytes());
    w.bytes(&[0]);
    if !text.value.is_empty() {
        w.bytes(text.value.as_bytes());
        w.bytes(&[0]);
    }
    w.take()
}

/// One element placed on a timeline: which character, at which depth, where,
/// how big, and optionally what ActionScript calls it and where it clips.
#[derive(Debug, Clone, PartialEq)]
pub struct Place {
    pub depth: u16,
    pub character: u16,
    pub x: f32,
    pub y: f32,
    pub scale_x: f32,
    pub scale_y: f32,
    /// The name ActionScript reaches it by, `_root.frame` and such.
    pub name: Option<String>,
    /// The depth this element masks everything below, for a scrolling list.
    pub clip: Option<u16>,
}

impl Place {
    /// A character at its own size, its top left corner at `x`, `y` pixels.
    pub fn new(depth: u16, character: u16, x: f32, y: f32) -> Self {
        Self {
            depth,
            character,
            x,
            y,
            scale_x: 1.0,
            scale_y: 1.0,
            name: None,
            clip: None,
        }
    }

    pub fn scaled(mut self, x: f32, y: f32) -> Self {
        self.scale_x = x;
        self.scale_y = y;
        self
    }

    pub fn named(mut self, name: &str) -> Self {
        self.name = Some(name.to_string());
        self
    }

    pub fn clipping(mut self, depth: u16) -> Self {
        self.clip = Some(depth);
        self
    }
}

/// `PlaceObject2` (`tag 26`) for one [`Place`].
fn place_tag(place: &Place) -> Vec<u8> {
    const HAS_CLIP: u8 = 0x80;
    const HAS_NAME: u8 = 0x20;
    const HAS_MATRIX: u8 = 0x04;
    const HAS_CHARACTER: u8 = 0x02;
    let mut flags = HAS_CHARACTER | HAS_MATRIX;
    if place.name.is_some() {
        flags |= HAS_NAME;
    }
    if place.clip.is_some() {
        flags |= HAS_CLIP;
    }
    let mut w = Writer::new();
    w.bytes(&[flags]);
    w.bytes(&place.depth.to_le_bytes());
    w.bytes(&place.character.to_le_bytes());
    matrix(&mut w, place);
    let mut body = w.take();
    if let Some(name) = &place.name {
        body.extend_from_slice(name.as_bytes());
        body.push(0);
    }
    if let Some(clip) = place.clip {
        body.extend_from_slice(&clip.to_le_bytes());
    }
    body
}

/// A movie being built: a stage, a dictionary of characters, and a timeline.
///
/// The order of the calls is the order of the tags, which is the order SWF
/// requires: a picture before the region cut from it, a region and its shape
/// before the sprite that holds it, a sprite before it is placed or exported.
///
/// ```ignore
/// let mut movie = Movie::new(320.0, 240.0, 30.0).named("openhero_menu");
/// let sheet = movie.picture("bwa_uitexture_41.dds", 1024, 512);
/// let corner = Rect { x: 491.0, y: 194.0, width: 28.0, height: 28.0 };
/// for place in nine_slice(&mut movie, sheet, corner, area, Inset::all(6.0), 1) {
///     movie.place(&place);
/// }
/// movie.show_frame();
/// ```
pub struct Movie {
    width: f32,
    height: f32,
    fps: f32,
    name: String,
    next: u16,
    tags: Vec<u8>,
    frames: u16,
}

impl Movie {
    /// A movie on a `width` by `height` pixel stage at `fps` frames a second.
    /// Its characters are numbered from 1.
    pub fn new(width: f32, height: f32, fps: f32) -> Self {
        Self {
            width,
            height,
            fps,
            name: String::new(),
            next: 1,
            tags: Vec::new(),
            frames: 0,
        }
    }

    /// Number this movie's characters from `first`, so a block injected into
    /// another movie cannot claim an id that movie already uses. Take the
    /// number from [`highest_character`] plus one.
    pub fn first_character(mut self, first: u16) -> Self {
        self.next = first.max(1);
        self
    }

    /// The movie's own name, as tag 1000 carries it (`ui_hud`,
    /// `bwaui_tooltip`), which is how a movie is recognised without a name
    /// dictionary. It is written with the movie, never in a block that is
    /// spliced into another movie.
    pub fn named(mut self, name: &str) -> Self {
        self.name = name.to_string();
        self
    }

    /// The next character id, claimed for whatever is built next.
    pub fn character(&mut self) -> u16 {
        let id = self.next;
        self.next = self.next.wrapping_add(1).max(1);
        id
    }

    /// Ask the player for one of the interface's pictures (tag 1009): the
    /// file name the movie writes, and the size it expects the picture to be.
    /// Nothing is cut from it until [`Movie::piece`].
    pub fn picture(&mut self, file: &str, width: u16, height: u16) -> u16 {
        let id = self.character();
        let mut body = Vec::new();
        body.extend_from_slice(&id.to_le_bytes());
        body.extend_from_slice(&[0x09, 0x00, 0x0e, 0x00]); // the format the install's movies use
        body.extend_from_slice(&width.to_le_bytes());
        body.extend_from_slice(&height.to_le_bytes());
        body.push(0); // no name from before packing
        body.push(file.len().min(255) as u8);
        body.extend_from_slice(&file.as_bytes()[..file.len().min(255)]);
        self.tags.extend(tag(1009, &body));
        id
    }

    /// Cut `source` out of `picture` and give it a shape that draws it at its
    /// natural size: one region (tag 1008) and one shape (tag 22). The id
    /// returned is the shape, which is what gets placed or exported.
    pub fn piece(&mut self, picture: u16, source: Rect) -> u16 {
        let source = source.rounded();
        let (width, height) = (
            source.width.max(1.0).round() as u16,
            source.height.max(1.0).round() as u16,
        );
        let region = self.character();
        let mut body = Vec::new();
        body.extend_from_slice(&region.to_le_bytes());
        body.extend_from_slice(&picture.to_le_bytes());
        for value in [
            source.x,
            source.y,
            source.x + source.width,
            source.y + source.height,
        ] {
            body.extend_from_slice(&(value.round().max(0.0) as u16).to_le_bytes());
        }
        self.tags.extend(tag(1008, &body));
        let shape = self.character();
        self.tags
            .extend(tag(22, &shape_piece(shape, region, width, height)));
        shape
    }

    /// A flat rectangle of one colour, `width` by `height` pixels.
    pub fn solid(&mut self, width: f32, height: f32, colour: [u8; 4]) -> u16 {
        let id = self.character();
        self.tags
            .extend(tag(32, &shape_solid(id, width, height, colour)));
        id
    }

    /// A text field `size` pixels across and down, for [`Movie::place`] to put
    /// where the menu wants it.
    pub fn text(&mut self, size: (f32, f32), text: &Text) -> u16 {
        let id = self.character();
        self.tags.extend(tag(37, &define_text(id, size, text)));
        id
    }

    /// A sprite (`tag 39`): elements held together, placed as one, its own
    /// timeline one frame long. The elements keep the depths they were given.
    pub fn sprite(&mut self, places: &[Place]) -> u16 {
        let id = self.character();
        let mut body = Vec::new();
        body.extend_from_slice(&id.to_le_bytes());
        body.extend_from_slice(&1u16.to_le_bytes());
        for place in places {
            body.extend(tag(26, &place_tag(place)));
        }
        body.extend(tag(1, &[]));
        body.extend(tag(0, &[]));
        self.tags.extend(tag(39, &body));
        id
    }

    /// Export a character by name (tag 56), so ActionScript can reach it:
    /// `attachMovie("openhero.row", ...)` and `_root.frame`.
    pub fn export(&mut self, name: &str, character: u16) {
        let mut body = 1u16.to_le_bytes().to_vec();
        body.extend_from_slice(&character.to_le_bytes());
        body.extend_from_slice(name.as_bytes());
        body.push(0);
        self.tags.extend(tag(56, &body));
    }

    /// Put an element on the movie's current frame.
    pub fn place(&mut self, place: &Place) {
        self.tags.extend(tag(26, &place_tag(place)));
    }

    /// End the current frame. A movie with none gets one when it is built.
    pub fn show_frame(&mut self) {
        self.frames += 1;
        self.tags.extend(tag(1, &[]));
    }

    /// The movie's tags: everything built, with no header, no end tag and no
    /// name. This is the block [`insert`] splices.
    pub fn tags(&self) -> Vec<u8> {
        self.tags.clone()
    }

    /// The movie's inflated body: the header, the name, the tags and the end
    /// tag.
    pub fn body(&self) -> Vec<u8> {
        let mut out = Writer::new();
        rect(&mut out, 0, 0, twips(self.width), twips(self.height));
        out.align();
        let fps = ((self.fps * 256.0).round().max(0.0) as u16).to_le_bytes();
        out.bytes(&fps);
        let frames = self.frames.max(1);
        out.bytes(&frames.to_le_bytes());
        let mut body = out.take();
        if !self.name.is_empty() {
            body.extend(tag(1000, &name_tag(&self.name)));
        }
        body.extend_from_slice(&self.tags);
        if self.frames == 0 {
            body.extend(tag(1, &[]));
        }
        body.extend(tag(0, &[]));
        body
    }

    /// The movie as the game stores one: a `CFX` container, ready for
    /// `flash_hud`'s converter or for [`insert`].
    pub fn build(&self) -> Vec<u8> {
        let body = self.body();
        let mut out = Vec::with_capacity(body.len() / 2 + 8);
        out.extend_from_slice(b"CFX");
        out.push(VERSION);
        out.extend_from_slice(&[0; 4]);
        out.extend_from_slice(&compress_to_vec_zlib(&body, 6));
        out
    }
}

/// Tag 1000's body: a fixed ten bytes, the name's length, the name, then two
/// zero bytes. The install's movies write it this way whatever the name's
/// length.
fn name_tag(name: &str) -> Vec<u8> {
    let mut body = vec![
        0x01,
        0x04,
        0,
        0,
        0,
        0,
        0x0e,
        0,
        0,
        name.len().min(255) as u8,
    ];
    body.extend_from_slice(&name.as_bytes()[..name.len().min(255)]);
    body.extend_from_slice(&[0, 0]);
    body
}

/// The border a nine-slice frame keeps at its own size, in cut pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Inset {
    pub left: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
}

impl Inset {
    pub fn all(edge: f32) -> Self {
        Self {
            left: edge,
            top: edge,
            right: edge,
            bottom: edge,
        }
    }
}

/// Stretch one cut into a frame without stretching its corners: the source
/// rectangle is cut into nine pieces, each its own shape, and each placed at
/// its own scale. The corners are drawn one texel to a pixel; the four edges
/// stretch along one axis and the middle along both.
///
/// The nine places take consecutive depths from `first_depth`, so a row's
/// highlight can sit under them at a lower depth.
pub fn nine_slice(
    movie: &mut Movie,
    picture: u16,
    source: Rect,
    target: Rect,
    inset: Inset,
    first_depth: u16,
) -> Vec<Place> {
    let left = inset.left.max(0.0).min(source.width / 2.0);
    let right = inset.right.max(0.0).min(source.width - left);
    let top = inset.top.max(0.0).min(source.height / 2.0);
    let bottom = inset.bottom.max(0.0).min(source.height - top);
    let columns = [left, (source.width - left - right).max(1.0), right];
    let rows = [top, (source.height - top - bottom).max(1.0), bottom];
    let widths = [left, (target.width - left - right).max(0.0), right];
    let heights = [top, (target.height - top - bottom).max(0.0), bottom];
    let mut places = Vec::with_capacity(9);
    let mut x_texels = source.x;
    for (column, column_width) in columns.iter().enumerate() {
        let mut y_texels = source.y;
        for (row, row_height) in rows.iter().enumerate() {
            let piece = movie.piece(
                picture,
                Rect {
                    x: x_texels,
                    y: y_texels,
                    width: *column_width,
                    height: *row_height,
                },
            );
            let x = target.x + widths[..column].iter().sum::<f32>();
            let y = target.y + heights[..row].iter().sum::<f32>();
            let mut place = Place::new(first_depth + (column * 3 + row) as u16, piece, x, y);
            place.scale_x = widths[column] / column_width;
            place.scale_y = heights[row] / row_height;
            places.push(place);
            y_texels += row_height;
        }
        x_texels += column_width;
    }
    places
}

#[cfg(test)]
mod tests {
    use super::*;
    use swf::read::Reader;

    fn area(x: f32, y: f32, width: f32, height: f32) -> Rect {
        Rect {
            x,
            y,
            width,
            height,
        }
    }

    /// A menu on a 320 by 240 stage with one cut, one flat colour and a
    /// label, placed and exported and shown on one frame.
    fn menu() -> Movie {
        let mut movie = Movie::new(320.0, 240.0, 30.0).named("openhero_menu");
        let sheet = movie.picture("bwa_uitexture_41.dds", 1024, 512);
        let corner = movie.piece(sheet, area(491.0, 194.0, 28.0, 28.0));
        let backdrop = movie.solid(320.0, 240.0, [12, 14, 18, 220]);
        let title = movie.text(
            (280.0, 24.0),
            &Text {
                value: "OpenHero".into(),
                variable: Some("openhero_title".into()),
                ..Text::default()
            },
        );
        movie.place(&Place::new(1, backdrop, 0.0, 0.0));
        movie.place(&Place::new(2, corner, 8.0, 8.0).named("frame"));
        movie.place(&Place::new(3, title, 20.0, 20.0));
        movie.export("openhero_menu", backdrop);
        movie.export("openhero.frame", corner);
        movie.show_frame();
        movie
    }

    /// Every tag a movie body holds, by code, its body, and its whole bytes.
    fn walk(body: &[u8]) -> Vec<(u16, Vec<u8>)> {
        let mut out = Vec::new();
        let mut at = header_end(body).unwrap();
        while let Some((code, data, _, next)) = next_tag(body, at) {
            at = next;
            out.push((code, data.to_vec()));
            if code == 0 {
                break;
            }
        }
        out
    }

    #[test]
    fn a_movie_reads_back_as_the_pictures_cuts_and_symbols_it_was_built_from() {
        let movie = menu();
        let read = crate::gfx::read(&movie.build()).expect("the movie reads");
        assert_eq!(read.name, "openhero_menu");
        assert_eq!((read.width, read.height), (320.0, 240.0));
        assert_eq!(read.fps, 30.0);
        assert_eq!(read.frames, 1);
        assert_eq!(
            read.images
                .iter()
                .map(|image| image.file.as_str())
                .collect::<Vec<_>>(),
            ["bwa_uitexture_41.dds"]
        );
        assert_eq!(
            read.regions[0].source,
            area(491.0, 194.0, 28.0, 28.0),
            "the cut is where in the sheet the movie asked for"
        );
        let cut = read.cuts.first().expect("the cut is drawn");
        assert_eq!(cut.source, area(491.0, 194.0, 28.0, 28.0));
        assert_eq!(cut.stage, area(8.0, 8.0, 28.0, 28.0));
        assert_eq!(read.symbol_of(&read.regions[0]), Some("openhero.frame"));
    }

    #[test]
    fn a_placed_piece_stretches_by_its_placement_not_its_shape() {
        let mut movie = Movie::new(100.0, 100.0, 24.0);
        let sheet = movie.picture("bwa_uitexture_41.dds", 1024, 512);
        let edge = movie.piece(sheet, area(100.0, 200.0, 4.0, 28.0));
        movie.place(&Place::new(1, edge, 10.0, 20.0).scaled(2.0, 1.0));
        movie.show_frame();
        let read = crate::gfx::read(&movie.build()).unwrap();
        assert_eq!(read.cuts[0].source, area(100.0, 200.0, 4.0, 28.0));
        assert_eq!(read.cuts[0].stage, area(10.0, 20.0, 8.0, 28.0));
    }

    #[test]
    fn a_nine_slice_draws_nine_pieces_that_fill_the_frame() {
        let mut movie = Movie::new(200.0, 200.0, 24.0);
        let sheet = movie.picture("bwa_uitexture_41.dds", 1024, 512);
        let places = nine_slice(
            &mut movie,
            sheet,
            area(100.0, 100.0, 30.0, 30.0),
            area(20.0, 20.0, 100.0, 60.0),
            Inset::all(10.0),
            1,
        );
        assert_eq!(places.len(), 9);
        for place in &places {
            movie.place(place);
        }
        movie.show_frame();
        let read = crate::gfx::read(&movie.build()).unwrap();
        assert_eq!(read.cuts.len(), 9, "{:?}", read.cuts);
        // The corners keep their size; the middle stretches.
        assert_eq!(read.cuts[0].stage, area(20.0, 20.0, 10.0, 10.0));
        assert_eq!(read.cuts[4].stage, area(30.0, 30.0, 80.0, 40.0));
        assert_eq!(read.cuts[8].stage, area(110.0, 70.0, 10.0, 10.0));
        // Every piece comes from the same sheet, and no two from the same
        // rectangle of it.
        assert!(read.cuts.iter().all(|cut| cut.image == read.images[0].id));
        for (i, cut) in read.cuts.iter().enumerate() {
            assert!(
                !read.cuts[..i]
                    .iter()
                    .any(|other| other.source == cut.source),
                "piece {i} repeats a cut"
            );
        }
    }

    #[test]
    fn a_text_field_is_the_games_own_font_at_the_size_asked_for() {
        let mut movie = Movie::new(200.0, 100.0, 24.0);
        let id = movie.text(
            (180.0, 20.0),
            &Text {
                size: 16.0,
                colour: [255, 0, 0, 255],
                align: Align::Centre,
                value: "loc:5:targetbar".into(),
                variable: Some("openhero_label".into()),
                ..Text::default()
            },
        );
        movie.place(&Place::new(1, id, 10.0, 10.0));
        movie.show_frame();
        let text = walk(&movie.body())
            .into_iter()
            .find(|(code, _)| *code == 37)
            .map(|(_, data)| data)
            .expect("the movie holds a text field");
        let whole = tag(37, &text);
        let parsed = Reader::new(&whole, VERSION)
            .read_tag()
            .expect("Ruffle's reader takes the tag");
        let swf::Tag::DefineEditText(field) = parsed else {
            panic!("tag 37 is DefineEditText, got {parsed:?}");
        };
        assert_eq!(field.id(), id);
        let encoding = swf::SwfStr::encoding_for_version(VERSION);
        assert_eq!(
            field.font_class().unwrap().to_string_lossy(encoding),
            "SWTOREuro"
        );
        assert_eq!(field.height().unwrap().to_pixels(), 16.0);
        let colour = field.color().unwrap();
        assert_eq!((colour.r, colour.g, colour.b, colour.a), (255, 0, 0, 255));
        assert_eq!(field.layout().unwrap().align, swf::TextAlign::Center);
        assert_eq!(
            field.variable_name().to_string_lossy(encoding),
            "openhero_label"
        );
        assert_eq!(
            field.initial_text().unwrap().to_string_lossy(encoding),
            "loc:5:targetbar"
        );
        assert!(field.flags().contains(swf::EditTextFlag::READ_ONLY));
        assert_eq!(field.bounds().width().to_pixels(), 180.0);
        assert_eq!(field.bounds().height().to_pixels(), 20.0);
    }

    #[test]
    fn a_solid_shape_is_four_straight_edges_that_close() {
        let mut movie = Movie::new(10.0, 10.0, 24.0);
        let id = movie.solid(6.0, 4.0, [1, 2, 3, 255]);
        movie.place(&Place::new(1, id, 0.0, 0.0));
        movie.show_frame();
        let shape = walk(&movie.body())
            .into_iter()
            .find(|(code, _)| *code == 32)
            .map(|(_, data)| data)
            .expect("the movie holds a shape");
        let whole = tag(32, &shape);
        let parsed = Reader::new(&whole, VERSION).read_tag().unwrap();
        let swf::Tag::DefineShape(shape) = parsed else {
            panic!("tag 32 is DefineShape, got {parsed:?}");
        };
        assert_eq!(shape.id, id);
        assert_eq!(shape.shape_bounds.width().to_pixels(), 6.0);
        assert_eq!(shape.shape_bounds.height().to_pixels(), 4.0);
        assert_eq!(
            shape.styles.fill_styles,
            [swf::FillStyle::Color(swf::Color {
                r: 1,
                g: 2,
                b: 3,
                a: 255
            })]
        );
        let edges: Vec<(f64, f64)> = shape
            .shape
            .iter()
            .filter_map(|record| match record {
                swf::ShapeRecord::StraightEdge { delta } => {
                    Some((delta.dx.to_pixels(), delta.dy.to_pixels()))
                }
                _ => None,
            })
            .collect();
        assert_eq!(
            edges,
            [(6.0, 0.0), (0.0, 4.0), (-6.0, 0.0), (0.0, -4.0)],
            "the edges run right, down, left and up, closing the shape"
        );
    }

    #[test]
    fn a_pieces_shape_fills_its_region_with_the_bitmap() {
        let mut movie = Movie::new(10.0, 10.0, 24.0);
        let sheet = movie.picture("bwa_uitexture_41.dds", 1024, 512);
        let shape_id = movie.piece(sheet, area(4.0, 8.0, 3.0, 2.0));
        movie.place(&Place::new(1, shape_id, 0.0, 0.0));
        movie.show_frame();
        let tags = walk(&movie.body());
        let region = tags
            .iter()
            .find(|(code, _)| *code == 1008)
            .map(|(_, data)| data)
            .expect("the movie declares a region");
        let region_id = shape_id - 1;
        assert_eq!(
            region,
            &[
                region_id.to_le_bytes(),
                sheet.to_le_bytes(),
                4u16.to_le_bytes(),
                8u16.to_le_bytes(),
                7u16.to_le_bytes(),
                10u16.to_le_bytes(),
            ]
            .concat()
        );
        let shape = tags
            .iter()
            .find(|(code, _)| *code == 22)
            .map(|(_, data)| data)
            .expect("the movie holds the shape");
        let whole = tag(22, shape);
        let parsed = Reader::new(&whole, VERSION).read_tag().unwrap();
        let swf::Tag::DefineShape(shape) = parsed else {
            panic!("tag 22 is DefineShape");
        };
        let swf::FillStyle::Bitmap { id, matrix, .. } = shape.styles.fill_styles[0] else {
            panic!("the fill is a bitmap");
        };
        assert_eq!(id, region_id);
        assert_eq!(matrix.a.to_f32(), 20.0, "one texel is one pixel");
        assert_eq!(matrix.d.to_f32(), 20.0);
    }

    #[test]
    fn an_injection_adds_its_tags_to_the_first_frame_and_keeps_the_hosts() {
        let mut host = Movie::new(320.0, 240.0, 24.0).named("bwaui_menubar");
        let sheet = host.picture("bwa_uitexture_41.dds", 1024, 512);
        let bar = host.piece(sheet, area(0.0, 0.0, 64.0, 16.0));
        host.place(&Place::new(1, bar, 0.0, 0.0));
        host.show_frame();
        let host = host.build();

        let base = highest_character(&host).unwrap() + 1;
        let mut block = Movie::new(320.0, 240.0, 24.0).first_character(base);
        let button = block.solid(40.0, 16.0, [90, 20, 20, 255]);
        block.place(&Place::new(9, button, 260.0, 0.0).named("openhero_button"));
        block.export("openhero.button", button);

        let injected = insert(&host, &block.tags(), 1).unwrap();
        let read = crate::gfx::read(&injected).unwrap();
        assert_eq!(read.name, "bwaui_menubar", "the block has no name tag");
        assert_eq!(read.cuts.len(), 1, "the host's own cut still draws");
        assert_eq!(read.cuts[0].source, area(0.0, 0.0, 64.0, 16.0));
        assert_eq!(read.frames, 1, "nothing was added but tags");
        // The block's shape and its placement are before the host's first
        // show-frame, so they are part of frame 1.
        let body = inflate(&injected).unwrap();
        let mut at = header_end(&body).unwrap();
        let mut saw_shape = false;
        let mut saw_place = false;
        while let Some((code, data, _, next)) = next_tag(&body, at) {
            at = next;
            if code == 1 {
                assert!(saw_place, "the block went in before the frame ended");
                break;
            }
            if code == 32 {
                saw_shape = true;
            }
            if code == 26 && data.get(1..3) == Some(&9u16.to_le_bytes()) {
                saw_place = true;
            }
        }
        assert!(saw_shape, "the block's shape is there");
    }

    #[test]
    fn an_injection_past_the_last_frame_adds_the_frames_it_needs() {
        let mut host = Movie::new(100.0, 100.0, 24.0).named("bwaui_tooltip");
        host.show_frame();
        let host = host.build();
        assert_eq!(frames(&host).unwrap(), 1);
        let mut block = Movie::new(100.0, 100.0, 24.0).first_character(50);
        let dot = block.solid(2.0, 2.0, [255, 255, 255, 255]);
        block.place(&Place::new(1, dot, 0.0, 0.0));
        let injected = insert(&host, &block.tags(), 3).unwrap();
        assert_eq!(frames(&injected).unwrap(), 3);
        crate::gfx::read(&injected).expect("it still reads");
    }

    #[test]
    fn a_block_started_above_the_host_cannot_share_a_character_id() {
        let mut host = Movie::new(100.0, 100.0, 24.0);
        let sheet = host.picture("bwa_uitexture_41.dds", 1024, 512);
        host.piece(sheet, area(0.0, 0.0, 8.0, 8.0)); // a region and a shape
        assert_eq!(
            highest_character(&host.build()).unwrap(),
            3,
            "a picture, a region and a shape are 1, 2 and 3"
        );
        let mut block = Movie::new(100.0, 100.0, 24.0).first_character(4);
        assert_eq!(block.character(), 4);
    }

    #[test]
    fn a_movie_with_no_frame_still_has_one_when_it_is_built() {
        let mut movie = Movie::new(50.0, 50.0, 24.0);
        let dot = movie.solid(2.0, 2.0, [0, 0, 0, 255]);
        movie.place(&Place::new(1, dot, 0.0, 0.0));
        let read = crate::gfx::read(&movie.build()).unwrap();
        assert_eq!(read.frames, 1);
        assert_eq!(read.width, 50.0);
    }
}
