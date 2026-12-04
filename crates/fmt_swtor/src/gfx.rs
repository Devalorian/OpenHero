//! Scaleform GFx movies: the files that place the interface's pictures.
//!
//! A movie is a `CFX` container: three bytes of magic, a version byte and a
//! zlib stream. Inflated, the stream starts where an SWF body does, with the
//! stage's rectangle, the frame rate and the frame count, and then a list of
//! tags. It carries no `FWS` header and no file length, so the container's
//! own bytes are the frame around it.
//!
//! Four tags carry what the interface needs. Tag 1000 carries the movie's
//! own name (`ui_hud`, `bwaui_tooltip`), which is how a movie is recognised
//! without a name dictionary. Tag 1009 carries one external picture: the id
//! the movie's shapes refer to, the picture's size in texels, and the file
//! name the player resolves (`bwa_uitexture_41.dds`). Tag 56 names the
//! symbols the movie exports (`barBg`, `solidMetaFull`), which is how a
//! library movie's rectangles are asked for by name. The shape tags (2, 22,
//! 32 and 83) and the place tags (4, 26 and 70) then say, for every picture,
//! which rectangle of it to cut and where on the stage that cut goes.
//!
//! The shapes are read only as far as their fill styles: a bitmap fill names
//! its picture and a matrix, and the shape's own bounds give the rest. The
//! edges after the styles are never read, which is why a shape this reader
//! cannot follow is dropped rather than misread. A sprite's placements are
//! followed one level at a time, up to [`MAX_NESTING`], so a picture inside a
//! picture lands where the movie puts it.
//!
//! A tag walk ends a few bytes short of the body. The bytes after the last
//! tag are kept as `trailing` rather than called an error, because every
//! movie on the 2026 install has them.

use miniz_oxide::inflate::decompress_to_vec_zlib_with_limit;

/// The most a movie may inflate to, in bytes. The biggest movie on the 2026
/// install (`ui_hud`) inflates to 6.6 MB; this leaves room for a bigger one
/// without letting a damaged length ask for the machine's memory.
pub const MAX_INFLATED: usize = 64 << 20;

/// How deep a sprite may hold another sprite before the walk gives up. The
/// interface's movies nest two or three levels; a loop would be a damaged
/// file, not a layout.
pub const MAX_NESTING: usize = 8;

/// One picture a movie draws, from tag 1009: the id its shapes use, the name
/// the player resolves, and the size the movie expects the picture to be.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Image {
    /// The id a shape refers to this picture by, inside the movie.
    pub id: u16,
    /// The file name the movie asks for, as the movie writes it. A name
    /// begins `bwa_` for the interface's own art and may be an `.dds` or a
    /// `.tga`.
    pub file: String,
    /// The name the art had before it was packed, as the movie records it:
    /// `stop_square_green.png`, `refresh_small.png`. Empty when the movie
    /// carries none, which is true of the interface's older pictures.
    pub original: String,
    /// The picture's width in texels, as the movie declares it.
    pub width: u16,
    pub height: u16,
}

/// A rectangle in pixels, measured from its top left corner.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

impl Rect {
    /// Whether the rectangle has any area to draw.
    pub fn is_empty(&self) -> bool {
        self.width <= 0.0 || self.height <= 0.0
    }

    /// The same rectangle with its size rounded to whole pixels, which is
    /// what a texture cut is taken at: a half-pixel cut samples the wrong
    /// texel on every edge.
    pub fn rounded(&self) -> Rect {
        let left = self.x.round();
        let top = self.y.round();
        Rect {
            x: left,
            y: top,
            width: (self.x + self.width).round() - left,
            height: (self.y + self.height).round() - top,
        }
    }
}

/// One picture region a movie defines, from tag 1008: the fill id its shapes
/// refer to, the picture that id stands for and the rectangle of that picture.
/// Every movie defines these, including the library movies whose own timeline
/// places nothing because the movie that loads them does the placing.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Region {
    /// The id a shape's bitmap fill names this region by.
    pub character: u16,
    /// The picture, by the id tag 1009 gives it, so `Movie::images` names it.
    pub image: u16,
    /// The rectangle within the picture, in the picture's own pixels.
    pub source: Rect,
}

/// One symbol a movie exports, from tag 56: the name the game's code knows a
/// shape or sprite by, and the region characters its own shapes fill with.
/// A library movie draws nothing on its own timeline, so its name and these
/// regions are all a caller gets; where the game puts it is decided in code,
/// not in the movie.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Symbol {
    pub name: String,
    /// The region characters, as tag 1008 defines them, that the symbol's
    /// shapes fill with, in id order and without repeats.
    pub regions: Vec<u16>,
}

/// One picture as the movie draws it: which external picture, the part of it
/// to cut, and where that cut goes on the stage.
#[derive(Debug, Clone, PartialEq)]
pub struct Cut {
    /// The id from tag 1009, so `Movie::images` names the file.
    pub image: u16,
    /// The rectangle to cut out of the picture, in its own pixels.
    pub source: Rect,
    /// The rectangle the cut fills on the movie's stage, in pixels. Cuts are
    /// listed in the order the movie draws them, the deepest placement last.
    pub stage: Rect,
    /// The sprite character that places the cut, or 0 when the movie's own
    /// timeline does. A movie keeps its separate parts in separate sprites, so
    /// this is what tells one state of a widget from another.
    pub sprite: u16,
}

/// One library a movie borrows clips from, from tags 57 and 71: the file the
/// game loads, and the symbols this movie may place, by the id it places each
/// with.
///
/// A HUD element movie is built this way. `bwaui_party` imports `bwaui_bars`
/// twice, as `health` and as `energyStyles`, and borrows its portrait as
/// `PortraitMC` from `bwaui_portrait`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Import {
    /// The library's own name, as the import tag spells it.
    pub movie: String,
    /// The clips borrowed from it, each with the id this movie places it by.
    pub symbols: Vec<(u16, String)>,
}

/// A movie's header and what it draws.
#[derive(Debug, Clone, PartialEq)]
pub struct Movie {
    /// The container's version byte: 8, 9, 10 or 11 across the 2026 install.
    pub version: u8,
    /// The stage's width in pixels, from the header's rectangle.
    pub width: f32,
    pub height: f32,
    pub fps: f32,
    pub frames: u16,
    /// The movie's own name from tag 1000, or empty when it carries none.
    pub name: String,
    /// Every external picture its tags define, in tag order.
    pub images: Vec<Image>,
    /// Every picture region its shapes fill with, in tag order.
    pub regions: Vec<Region>,
    /// Every exported symbol whose own shapes fill a region, in tag order.
    pub symbols: Vec<Symbol>,
    /// Every picture the movie draws, with its cut and its place.
    pub cuts: Vec<Cut>,
    /// Every library it borrows clips from, in tag order.
    pub imports: Vec<Import>,
    /// How many tags were read before the end tag.
    pub tags: usize,
    /// The bytes between the end tag and the end of the body.
    pub trailing: usize,
}

impl Movie {
    /// The picture one of the movie's cuts belongs to.
    pub fn image_of(&self, cut: &Cut) -> Option<&Image> {
        self.images.iter().find(|image| image.id == cut.image)
    }

    /// The picture one of the movie's regions belongs to.
    pub fn image_of_region(&self, region: &Region) -> Option<&Image> {
        self.images.iter().find(|image| image.id == region.image)
    }

    /// The name of the exported symbol that paints a region, when one does.
    /// A region can be painted by more than one symbol; the first in tag
    /// order is the one reported.
    pub fn symbol_of(&self, region: &Region) -> Option<&str> {
        self.symbols
            .iter()
            .find(|symbol| symbol.regions.contains(&region.character))
            .map(|symbol| symbol.name.as_str())
    }
}

/// Whether these bytes begin a Scaleform movie rather than a picture. The
/// interface archive holds both, and the two are told apart by their first
/// bytes alone.
pub fn is_movie(bytes: &[u8]) -> bool {
    bytes
        .get(..3)
        .is_some_and(|magic| magic == b"CFX" || magic == b"GFX")
}

/// Read one movie. The bytes are the archive entry as it is stored: a header
/// of eight bytes and a zlib stream to the end.
pub fn read(bytes: &[u8]) -> Result<Movie, String> {
    if !is_movie(bytes) {
        return Err("not a Scaleform movie".into());
    }
    if bytes.len() < 8 {
        return Err("movie header is short".into());
    }
    let version = bytes[3];
    let body = decompress_to_vec_zlib_with_limit(&bytes[8..], MAX_INFLATED)
        .map_err(|e| format!("the movie's zlib body did not inflate: {e:?}"))?;

    let mut bits = Bits::new(&body);
    let nbits = bits.take(5)? as u32;
    if !(1..=31).contains(&nbits) {
        return Err(format!("the stage rectangle says {nbits} bits a side"));
    }
    let x_min = bits.signed(nbits)?;
    let x_max = bits.signed(nbits)?;
    let y_min = bits.signed(nbits)?;
    let y_max = bits.signed(nbits)?;
    let mut at = bits.byte_position();
    // Twips are twentieths of a pixel, the unit SWF and GFx both measure in.
    let width = (x_max - x_min) as f32 / 20.0;
    let height = (y_max - y_min) as f32 / 20.0;
    let fps = {
        let raw = u16_at(&body, at).ok_or("the header has no frame rate")?;
        at += 2;
        f32::from(raw) / 256.0
    };
    let frames = u16_at(&body, at).ok_or("the header has no frame count")?;
    at += 2;

    let mut movie = Movie {
        version,
        width,
        height,
        fps,
        frames,
        name: String::new(),
        images: Vec::new(),
        regions: Vec::new(),
        symbols: Vec::new(),
        cuts: Vec::new(),
        imports: Vec::new(),
        tags: 0,
        trailing: 0,
    };
    // The tag bodies are needed twice: once for the header's own tags, and
    // again after the walk, when every shape and sprite is known. Keeping
    // their places in the body costs a few bytes a tag and no copies.
    let mut ranges: Vec<(u16, usize, usize)> = Vec::new();
    // Every exported symbol, in tag order: a library's names are what its
    // rectangles are asked for by, so they are read even when the symbol's
    // shapes are found later in the file.
    let mut exports: Vec<(u16, String)> = Vec::new();
    let header_end = at;
    while at + 2 <= body.len() {
        let header = u16_at(&body, at).expect("two bytes were checked");
        at += 2;
        let code = header >> 6;
        let mut length = usize::from(header & 0x3f);
        if length == 0x3f {
            length = u32_at(&body, at).ok_or("a tag's long length is cut short")? as usize;
            at += 4;
        }
        let end = at
            .checked_add(length)
            .filter(|end| *end <= body.len())
            .ok_or_else(|| format!("tag {code} runs past the end of the body"))?;
        let tag = &body[at..end];
        match code {
            0 => {
                at = end;
                movie.trailing = body.len().saturating_sub(at);
                ranges.push((code, at - length, at));
                let (cuts, symbols) = cuts(
                    &body,
                    &ranges,
                    &movie.images,
                    header_end,
                    &movie.regions,
                    &exports,
                );
                movie.cuts = cuts;
                movie.symbols = symbols;
                return Ok(movie);
            }
            1000 => movie.name = movie_name(tag)?,
            1008 => {
                if let Some((character, region)) = texture_region(tag) {
                    let source = region.texels.texels();
                    movie.regions.retain(|held| held.character != character);
                    movie.regions.push(Region {
                        character,
                        image: region.image,
                        source,
                    });
                }
            }
            1009 => {
                if let Some(image) = image(tag) {
                    movie.images.push(image);
                }
            }
            56 => exports.extend(exports_tag(tag)),
            57 | 71 => {
                if let Some(import) = import_tag(tag, code) {
                    movie.imports.push(import);
                }
            }
            _ => {}
        }
        movie.tags += 1;
        ranges.push((code, at, end));
        at = end;
    }
    Err("the tags ran out with no end tag".into())
}

/// Tag 1000 is the movie's name: a small header, then a counted string. Its
/// layout is fixed across the 2026 install, the same eleven bytes whatever
/// the name's length, so the name is read at its own offset.
fn movie_name(tag: &[u8]) -> Result<String, String> {
    let length = usize::from(*tag.get(9).ok_or("tag 1000 is short")?);
    let name = tag
        .get(10..10 + length)
        .ok_or("tag 1000's name runs past the tag")?;
    Ok(name.iter().map(|b| char::from(*b)).collect())
}

/// Tag 1009 asks for one external picture: the id shapes use, a format, the
/// picture's size and two counted names. The first is the name the art had
/// before it was packed and may be empty; the second is the file the player
/// is asked for. The movie declares the size it expects, which is how a
/// picture is checked against the file the player finds.
fn image(tag: &[u8]) -> Option<Image> {
    if tag.len() < 12 {
        return None;
    }
    let mut at = 10;
    let (original, next) = counted_string(tag, at)?;
    at = next;
    let (file, _) = counted_string(tag, at)?;
    if file.is_empty() || !file.iter().all(u8::is_ascii_graphic) {
        return None;
    }
    Some(Image {
        id: u16_at(tag, 0)?,
        file: file.iter().map(|b| char::from(*b)).collect(),
        original: original.iter().map(|b| char::from(*b)).collect(),
        width: u16_at(tag, 6)?,
        height: u16_at(tag, 8)?,
    })
}

/// One counted string and the byte after it: a length byte, then that many
/// bytes. Both of tag 1009's names are written this way.
fn counted_string(tag: &[u8], at: usize) -> Option<(&[u8], usize)> {
    let length = usize::from(*tag.get(at)?);
    let from = at + 1;
    let name = tag.get(from..from + length)?;
    Some((name, from + length))
}

/// Tag 56 is a movie's ExportAssets: a count, then that many pairs of a
/// character id and a name ending in a zero byte. Unlike tag 1009's names,
/// these are not counted: the zero byte is the end, so a name can be any
/// length the file has room for.
fn exports_tag(tag: &[u8]) -> Vec<(u16, String)> {
    let Some(count) = u16_at(tag, 0) else {
        return Vec::new();
    };
    let mut exports = Vec::new();
    let mut at = 2;
    for _ in 0..count {
        let Some(id) = u16_at(tag, at) else {
            break;
        };
        at += 2;
        let Some(end) = tag[at..].iter().position(|byte| *byte == 0) else {
            break;
        };
        let name: String = tag[at..at + end].iter().map(|b| char::from(*b)).collect();
        at += end + 1;
        if !name.is_empty() {
            exports.push((id, name));
        }
    }
    exports
}

/// An affine transform, the way SWF stores one: `x' = a x + c y + e` and
/// `y' = b x + d y + f`, with the scale and skew in 16.16 fixed point and
/// the translation in twips.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Matrix {
    a: f32,
    b: f32,
    c: f32,
    d: f32,
    e: f32,
    f: f32,
}

impl Matrix {
    const IDENTITY: Matrix = Matrix {
        a: 1.0,
        b: 0.0,
        c: 0.0,
        d: 1.0,
        e: 0.0,
        f: 0.0,
    };

    fn apply(&self, x: f32, y: f32) -> (f32, f32) {
        (
            self.a * x + self.c * y + self.e,
            self.b * x + self.d * y + self.f,
        )
    }

    /// The transform that does this one first and `parent` after it.
    fn then(&self, parent: &Matrix) -> Matrix {
        Matrix {
            a: parent.a * self.a + parent.c * self.b,
            b: parent.b * self.a + parent.d * self.b,
            c: parent.a * self.c + parent.c * self.d,
            d: parent.b * self.c + parent.d * self.d,
            e: parent.a * self.e + parent.c * self.f + parent.e,
            f: parent.b * self.e + parent.d * self.f + parent.f,
        }
    }

    fn inverse(&self) -> Option<Matrix> {
        let det = self.a * self.d - self.b * self.c;
        if det.abs() < 1e-9 {
            return None;
        }
        let a = self.d / det;
        let b = -self.b / det;
        let c = -self.c / det;
        let d = self.a / det;
        Some(Matrix {
            a,
            b,
            c,
            d,
            e: -(a * self.e + c * self.f),
            f: -(b * self.e + d * self.f),
        })
    }

    /// The rectangle a transform puts a rectangle in, as the box round its
    /// four transformed corners. A rotated shape gets the box it occupies.
    fn rect(&self, rect: Twips) -> Twips {
        let corners = [
            self.apply(rect.x0, rect.y0),
            self.apply(rect.x1, rect.y0),
            self.apply(rect.x0, rect.y1),
            self.apply(rect.x1, rect.y1),
        ];
        let mut out = Twips {
            x0: f32::INFINITY,
            y0: f32::INFINITY,
            x1: f32::NEG_INFINITY,
            y1: f32::NEG_INFINITY,
        };
        for (x, y) in corners {
            out.x0 = out.x0.min(x);
            out.y0 = out.y0.min(y);
            out.x1 = out.x1.max(x);
            out.y1 = out.y1.max(y);
        }
        out
    }
}

/// A rectangle in twips, the unit a shape's bounds and a matrix's
/// translation are stored in.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Twips {
    x0: f32,
    y0: f32,
    x1: f32,
    y1: f32,
}

impl Twips {
    fn pixels(&self) -> Rect {
        Rect {
            x: self.x0 / 20.0,
            y: self.y0 / 20.0,
            width: (self.x1 - self.x0) / 20.0,
            height: (self.y1 - self.y0) / 20.0,
        }
    }

    /// A rectangle measured in texels, which are pixels already: a picture's
    /// own units, not twentieths of one.
    fn texels(&self) -> Rect {
        Rect {
            x: self.x0,
            y: self.y0,
            width: self.x1 - self.x0,
            height: self.y1 - self.y0,
        }
    }

    fn intersect(&self, other: Twips) -> Option<Twips> {
        let out = Twips {
            x0: self.x0.max(other.x0),
            y0: self.y0.max(other.y0),
            x1: self.x1.min(other.x1),
            y1: self.y1.min(other.y1),
        };
        (out.x1 > out.x0 && out.y1 > out.y0).then_some(out)
    }
}

/// A shape's bounds and the pictures its fills draw, from a DefineShape tag.
#[derive(Debug, Clone)]
struct Shape {
    bounds: Twips,
    /// The fill's character id and the matrix that maps the picture's pixels
    /// onto the shape's twips.
    fills: Vec<(u16, Matrix)>,
}

/// One picture region from tag 1008: a character id a shape fills with, the
/// picture that id stands for, and the rectangle of that picture the fill
/// takes. The rectangle is in the picture's own texels.
#[derive(Debug, Clone, Copy)]
struct Texture {
    image: u16,
    texels: Twips,
}

/// Tag 1008 is always twelve bytes: the fill character, the picture it names
/// and the rectangle within that picture, as four little-endian halves. Every
/// one of the 2026 install's 3965 entries names a picture its movie declares.
fn texture_region(tag: &[u8]) -> Option<(u16, Texture)> {
    if tag.len() < 12 {
        return None;
    }
    let character = u16_at(tag, 0)?;
    let image = u16_at(tag, 2)?;
    let texels = Twips {
        x0: f32::from(u16_at(tag, 4)?),
        y0: f32::from(u16_at(tag, 6)?),
        x1: f32::from(u16_at(tag, 8)?),
        y1: f32::from(u16_at(tag, 10)?),
    };
    if texels.x1 <= texels.x0 || texels.y1 <= texels.y0 {
        return None;
    }
    Some((character, Texture { image, texels }))
}

/// One placement of the movie's timeline.
#[derive(Debug, Clone, Copy)]
struct Place {
    character: u16,
    matrix: Matrix,
}

/// Read a shape tag's id, bounds and bitmap fills. A tag this cannot follow
/// is `None`, and its pixels are left out rather than guessed at.
fn read_shape(tag: &[u8], code: u16) -> Option<(u16, Shape)> {
    read_shape_inner(tag, code).ok()
}

fn read_shape_inner(tag: &[u8], code: u16) -> Result<(u16, Shape), String> {
    let mut bits = Bits::new(tag);
    let id = bits.byte_u16(0)?;
    bits.skip_bytes(2)?;
    let bounds = bits.rect()?;
    if code == 83 {
        // DefineShape4 adds the edge bounds and three flags before the
        // styles; they never change where the shape draws.
        bits.rect()?;
        bits.take(8)?;
    }
    let rgba = matches!(code, 32 | 83);
    let count = match bits.byte_u8()? {
        0xff => bits.byte_u16(0)? as usize,
        count => usize::from(count),
    };
    let mut fills = Vec::new();
    for _ in 0..count {
        let kind = bits.byte_u8()?;
        match kind {
            0x00 => bits.skip_bytes(if rgba { 4 } else { 3 })?,
            0x10..=0x13 => {
                // A gradient's matrix and colour ramp are skipped: only a
                // picture fill names something to cut.
                bits.matrix()?;
                let stops = bits.byte_u8()?;
                bits.skip_bytes(usize::from(stops) * if rgba { 5 } else { 4 })?;
                if kind == 0x13 {
                    bits.skip_bytes(2)?;
                }
            }
            0x40..=0x43 => {
                let picture = bits.byte_u16(0)?;
                let matrix = bits.matrix()?;
                if picture != u16::MAX {
                    fills.push((picture, matrix));
                }
            }
            _ => return Err(format!("a fill style of type {kind:#x}")),
        }
    }
    Ok((id, Shape { bounds, fills }))
}

/// Read one place tag: which character, at which depth, with which matrix.
/// A place with no character of its own moves the one already at its depth.
fn read_place(tag: &[u8], code: u16) -> Option<(u16, Option<u16>, Option<Matrix>)> {
    match code {
        26 => {
            let flags = *tag.first()?;
            let depth = u16_at(tag, 1)?;
            let mut at = 3;
            let character = if flags & 0x02 != 0 {
                let character = u16_at(tag, at)?;
                at += 2;
                Some(character)
            } else {
                None
            };
            let matrix = if flags & 0x04 != 0 {
                let mut bits = Bits::new(tag);
                bits.skip_bytes(at).ok()?;
                Some(bits.matrix().ok()?)
            } else {
                None
            };
            Some((depth, character, matrix))
        }
        4 => Some((u16_at(tag, 2)?, Some(u16_at(tag, 0)?), {
            let mut bits = Bits::new(tag);
            bits.skip_bytes(4).ok()?;
            Some(bits.matrix().ok()?)
        })),
        _ => None,
    }
}

/// Every picture the movie draws, with the cut taken from each picture and
/// the place the cut lands on the stage.
fn cuts(
    body: &[u8],
    ranges: &[(u16, usize, usize)],
    images: &[Image],
    header_end: usize,
    defined: &[Region],
    exports: &[(u16, String)],
) -> (Vec<Cut>, Vec<Symbol>) {
    use std::collections::HashMap;

    let mut shapes: HashMap<u16, Shape> = HashMap::new();
    let mut sprites: HashMap<u16, Vec<Place>> = HashMap::new();
    let regions: HashMap<u16, Region> = defined
        .iter()
        .map(|region| (region.character, *region))
        .collect();
    for (code, from, to) in ranges {
        let tag = &body[*from..*to];
        match code {
            2 | 22 | 32 | 83 => {
                if let Some((id, shape)) = read_shape(tag, *code) {
                    shapes.insert(id, shape);
                }
            }
            39 => {
                if tag.len() < 4 {
                    continue;
                }
                let id = u16::from_le_bytes([tag[0], tag[1]]);
                sprites.insert(id, timeline(&tag[4..]));
            }
            _ => {}
        }
    }
    // A symbol names the regions its own shapes fill, through any sprites
    // it holds. Symbols with no shapes of their own (classes, and clips the
    // movie builds in code) name nothing here, so they are left out rather
    // than listed as empty.
    let mut symbols: Vec<Symbol> = Vec::new();
    for (id, name) in exports {
        let mut regions = Vec::new();
        region_characters(*id, &shapes, &sprites, &mut regions, 0);
        regions.sort_unstable();
        regions.dedup();
        if !regions.is_empty() {
            symbols.push(Symbol {
                name: name.clone(),
                regions,
            });
        }
    }
    let root = timeline(&body[header_end..]);
    let mut out = Vec::new();
    let parts = Parts {
        shapes: &shapes,
        sprites: &sprites,
        regions: &regions,
        images,
    };
    for place in root {
        flatten(&place, Matrix::IDENTITY, &parts, &mut out, 0, 0);
    }
    (out, symbols)
}

/// The region characters a character's own shapes fill, following sprites
/// down to the shapes they hold.
fn region_characters(
    character: u16,
    shapes: &std::collections::HashMap<u16, Shape>,
    sprites: &std::collections::HashMap<u16, Vec<Place>>,
    out: &mut Vec<u16>,
    depth: usize,
) {
    if depth > MAX_NESTING {
        return;
    }
    if let Some(shape) = shapes.get(&character) {
        out.extend(shape.fills.iter().map(|(fill, _)| *fill));
    }
    if let Some(places) = sprites.get(&character) {
        for place in places {
            region_characters(place.character, shapes, sprites, out, depth + 1);
        }
    }
}

/// The placements a timeline ends on: each depth holds the character placed
/// there, and a removal empties it. The tags inside a sprite are a timeline
/// of their own and are read the same way. A timeline that runs into a tag
/// it cannot frame keeps the placements it has rather than losing them all:
/// one bad tag costs its own frame, not the movie.
fn timeline(bytes: &[u8]) -> Vec<Place> {
    let mut at = 0;
    let mut depth_of: std::collections::BTreeMap<u16, Place> = Default::default();
    while at + 2 <= bytes.len() {
        let Some(header) = u16_at(bytes, at) else {
            break;
        };
        at += 2;
        let code = header >> 6;
        let mut length = usize::from(header & 0x3f);
        if length == 0x3f {
            let Some(long) = u32_at(bytes, at) else {
                break;
            };
            length = long as usize;
            at += 4;
        }
        let Some(end) = at.checked_add(length).filter(|end| *end <= bytes.len()) else {
            break;
        };
        let tag = &bytes[at..end];
        match code {
            0 | 1 => {}
            4 | 26 => {
                if let Some((depth, character, matrix)) = read_place(tag, code) {
                    let previous = depth_of.get(&depth).copied();
                    match (character, matrix) {
                        (Some(character), matrix) => {
                            depth_of.insert(
                                depth,
                                Place {
                                    character,
                                    matrix: matrix.unwrap_or(Matrix::IDENTITY),
                                },
                            );
                        }
                        (None, Some(matrix)) => {
                            if let Some(mut place) = previous {
                                place.matrix = matrix;
                                depth_of.insert(depth, place);
                            }
                        }
                        (None, None) => {}
                    }
                }
            }
            28 => {
                if let Some(depth) = u16_at(tag, 0) {
                    depth_of.remove(&depth);
                }
            }
            _ => {}
        }
        at = end;
    }
    depth_of.into_values().collect()
}

/// The tables a sprite walk reads: what a character's shape fills, what a
/// sprite holds, the region a fill tag names, and the pictures themselves.
struct Parts<'a> {
    shapes: &'a std::collections::HashMap<u16, Shape>,
    sprites: &'a std::collections::HashMap<u16, Vec<Place>>,
    regions: &'a std::collections::HashMap<u16, Region>,
    images: &'a [Image],
}

/// Walk one placement down to the pictures it draws.
fn flatten(
    place: &Place,
    parent: Matrix,
    parts: &Parts,
    out: &mut Vec<Cut>,
    depth: usize,
    sprite: u16,
) {
    if depth > MAX_NESTING {
        return;
    }
    let matrix = place.matrix.then(&parent);
    if let Some(shape) = parts.shapes.get(&place.character) {
        for (fill, mapping) in &shape.fills {
            let Some(inverse) = mapping.inverse() else {
                continue;
            };
            // A fill names a picture region from tag 1008. The matrix puts
            // that region on the shape, so the part of the shape the region
            // paints is the part to cut, and the cut lives at the region's
            // own corner in the picture.
            let resolved = match parts.regions.get(fill) {
                Some(region) => {
                    // The region's own corner is the matrix's origin, so the
                    // shape-space box it paints starts at zero, not at the
                    // region's place in the picture.
                    let size = Twips {
                        x0: 0.0,
                        y0: 0.0,
                        x1: region.source.width,
                        y1: region.source.height,
                    };
                    let Some(space) = mapping.rect(size).intersect(shape.bounds) else {
                        continue;
                    };
                    let Some(local) = inverse.rect(space).intersect(size) else {
                        continue;
                    };
                    Some((region.image, local, (region.source.x, region.source.y)))
                }
                // A few fills name a picture straight, with no region tag.
                None => parts
                    .images
                    .iter()
                    .find(|image| image.id == *fill)
                    .map(|_| (*fill, inverse.rect(shape.bounds), (0.0, 0.0))),
            };
            let Some((picture, local, (origin_x, origin_y))) = resolved else {
                continue;
            };
            let Some(image) = parts.images.iter().find(|image| image.id == picture) else {
                continue;
            };
            let whole = Twips {
                x0: 0.0,
                y0: 0.0,
                x1: f32::from(image.width),
                y1: f32::from(image.height),
            };
            // The cut is absolute texels; the stage is where the same area
            // lands after every matrix above it, so it is worked out from
            // the region-relative box rather than the absolute one.
            let absolute = Twips {
                x0: local.x0 + origin_x,
                y0: local.y0 + origin_y,
                x1: local.x1 + origin_x,
                y1: local.y1 + origin_y,
            };
            let Some(visible) = absolute.intersect(whole) else {
                continue;
            };
            let local = Twips {
                x0: visible.x0 - origin_x,
                y0: visible.y0 - origin_y,
                x1: visible.x1 - origin_x,
                y1: visible.y1 - origin_y,
            };
            let stage = matrix.rect(mapping.rect(local)).pixels();
            let source = Rect {
                x: visible.x0,
                y: visible.y0,
                width: visible.x1 - visible.x0,
                height: visible.y1 - visible.y0,
            };
            if source.is_empty() || stage.is_empty() {
                continue;
            }
            out.push(Cut {
                image: image.id,
                source,
                stage,
                sprite,
            });
        }
    }
    if let Some(places) = parts.sprites.get(&place.character) {
        for inner in places {
            flatten(inner, matrix, parts, out, depth + 1, place.character);
        }
    }
}

/// One string from a tag, to its terminating zero byte, with the place the
/// next field starts at.
fn tag_string(tag: &[u8], at: usize) -> Option<(String, usize)> {
    let end = tag.get(at..)?.iter().position(|byte| *byte == 0)? + at;
    let text = String::from_utf8_lossy(tag.get(at..end)?).to_string();
    Some((text, end + 1))
}

/// Tags 57 and 71 name a library and the clips this movie borrows from it.
///
/// SWTOR's exporter writes both tags the same way: the library's name, two
/// counted fields of one, then each clip's id before its name, one clip to a
/// tag. Adobe's spec puts no counted fields in tag 71 and the id after the
/// name, so that reading is tried when the first does not use up the tag.
fn import_tag(tag: &[u8], _code: u16) -> Option<Import> {
    read_import(tag, 2, true).or_else(|| read_import(tag, 0, false))
}

/// One import tag, read with the counted fields skipped or not and the id
/// before the name or after it. A reading that leaves bytes over is not the
/// tag's layout.
fn read_import(tag: &[u8], skip: usize, id_first: bool) -> Option<Import> {
    let (movie, mut at) = tag_string(tag, 0)?;
    at += skip;
    let count = usize::from(u16_at(tag, at)?);
    at += 2;
    let mut symbols = Vec::new();
    for _ in 0..count {
        let (id, name) = if id_first {
            let id = u16_at(tag, at)?;
            at += 2;
            let (name, next) = tag_string(tag, at)?;
            at = next;
            (id, name)
        } else {
            let (name, next) = tag_string(tag, at)?;
            at = next;
            let id = u16_at(tag, at)?;
            at += 2;
            (id, name)
        };
        symbols.push((id, name));
    }
    (at == tag.len()).then_some(Import { movie, symbols })
}

fn u16_at(bytes: &[u8], at: usize) -> Option<u16> {
    bytes
        .get(at..at + 2)
        .map(|b| u16::from_le_bytes([b[0], b[1]]))
}

fn u32_at(bytes: &[u8], at: usize) -> Option<u32> {
    bytes
        .get(at..at + 4)
        .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
}

/// The body's bits, most significant first, as SWF packs a rectangle.
struct Bits<'a> {
    bytes: &'a [u8],
    bit: usize,
}

impl<'a> Bits<'a> {
    fn new(bytes: &'a [u8]) -> Self {
        Self { bytes, bit: 0 }
    }

    fn take(&mut self, count: u32) -> Result<u32, String> {
        let mut value = 0u32;
        for _ in 0..count {
            let byte = *self
                .bytes
                .get(self.bit / 8)
                .ok_or("the stage rectangle runs past the body")?;
            value = (value << 1) | u32::from((byte >> (7 - self.bit % 8)) & 1);
            self.bit += 1;
        }
        Ok(value)
    }

    fn signed(&mut self, count: u32) -> Result<i32, String> {
        // A zero-bit field means the value is zero; shifting by a word would
        // overflow and end the run instead.
        if count == 0 {
            return Ok(0);
        }
        let value = self.take(count)?;
        let shift = 32 - count;
        Ok(((value << shift) as i32) >> shift)
    }

    fn signed_f32(&mut self, count: u32) -> Result<f32, String> {
        Ok(self.signed(count)? as f32)
    }

    /// Where the next byte begins, rounding up: a header's fields after the
    /// rectangle are byte-aligned.
    fn byte_position(&self) -> usize {
        self.bit.div_ceil(8)
    }

    /// Move the reader to `at`, a byte of the tag.
    fn skip_bytes(&mut self, at: usize) -> Result<(), String> {
        self.bit = at * 8;
        if self.bit > self.bytes.len() * 8 {
            return Err("a tag is shorter than its own fields".into());
        }
        Ok(())
    }

    /// The byte at `at`, without moving the reader.
    fn byte_u8(&mut self) -> Result<u8, String> {
        self.align();
        let byte = *self
            .bytes
            .get(self.bit / 8)
            .ok_or("a tag is shorter than its own fields")?;
        self.bit += 8;
        Ok(byte)
    }

    /// The little-endian pair at the current byte, or at `at` when one is
    /// given, moving the reader past it.
    fn byte_u16(&mut self, at: usize) -> Result<u16, String> {
        if at != 0 {
            self.skip_bytes(at)?;
        }
        self.align();
        let at = self.bit / 8;
        let value = u16_at(self.bytes, at).ok_or("a tag is shorter than its own fields")?;
        self.bit += 16;
        Ok(value)
    }

    fn align(&mut self) {
        self.bit = self.bit.div_ceil(8) * 8;
    }

    fn rect(&mut self) -> Result<Twips, String> {
        let nbits = self.take(5)?;
        if !(1..=31).contains(&nbits) {
            return Err(format!("a rectangle says {nbits} bits a side"));
        }
        let x0 = self.signed_f32(nbits)?;
        let x1 = self.signed_f32(nbits)?;
        let y0 = self.signed_f32(nbits)?;
        let y1 = self.signed_f32(nbits)?;
        self.align();
        Ok(Twips { x0, y0, x1, y1 })
    }

    fn fixed(&mut self, count: u32) -> Result<f32, String> {
        Ok(self.signed_f32(count)? / 65536.0)
    }

    fn matrix(&mut self) -> Result<Matrix, String> {
        let mut matrix = Matrix::IDENTITY;
        if self.take(1)? == 1 {
            let nbits = self.take(5)?;
            matrix.a = self.fixed(nbits)?;
            matrix.d = self.fixed(nbits)?;
        }
        if self.take(1)? == 1 {
            let nbits = self.take(5)?;
            matrix.b = self.fixed(nbits)?;
            matrix.c = self.fixed(nbits)?;
        }
        let nbits = self.take(5)?;
        matrix.e = self.signed_f32(nbits)?;
        matrix.f = self.signed_f32(nbits)?;
        self.align();
        Ok(matrix)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use miniz_oxide::deflate::compress_to_vec_zlib;

    /// A bit writer for building tags the way SWF packs them.
    struct Writer {
        bits: Vec<u8>,
    }

    impl Writer {
        fn new() -> Self {
            Self { bits: Vec::new() }
        }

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

    fn rect(w: &mut Writer, x1: i32, y1: i32) {
        w.push(15, 5);
        for value in [0, x1, 0, y1] {
            w.push(value, 15);
        }
        w.align();
    }

    fn name_tag(name: &str) -> Vec<u8> {
        let mut tag = vec![0x01, 0x04, 0, 0, 0, 0, 0x0e, 0, 0, name.len() as u8];
        tag.extend(name.as_bytes());
        tag.extend([0, 0]);
        tag
    }

    fn image_tag(id: u16, width: u16, height: u16, file: &str) -> Vec<u8> {
        let mut tag = Vec::new();
        tag.extend(id.to_le_bytes());
        tag.extend([0x09, 0x00, 0x0e, 0x00]);
        tag.extend(width.to_le_bytes());
        tag.extend(height.to_le_bytes());
        tag.push(0);
        tag.push(file.len() as u8);
        tag.extend(file.as_bytes());
        tag
    }

    fn tag(code: u16, body: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        if body.len() < 0x3f {
            out.extend(((code << 6) | body.len() as u16).to_le_bytes());
        } else {
            out.extend(((code << 6) | 0x3f).to_le_bytes());
            out.extend((body.len() as u32).to_le_bytes());
        }
        out.extend(body);
        out
    }

    /// The bits a signed value needs, at least two.
    fn bits_for(values: &[i32]) -> u32 {
        values.iter().fold(2, |n, value| {
            (1..=31)
                .find(|bits| {
                    let low = -(1i64 << (bits - 1));
                    let high = (1i64 << (bits - 1)) - 1;
                    i64::from(*value) >= low && i64::from(*value) <= high
                })
                .map_or(n, |bits| n.max(bits as u32))
        })
    }

    /// A DefineShape2 with one bitmap fill covering the whole shape. The fill
    /// scale is 20, so one picture pixel is one stage pixel, and the offset
    /// says where the picture's own corner sits in shape pixels.
    fn shape_tag(id: u16, picture: u16, width: i32, height: i32, at_x: i32, at_y: i32) -> Vec<u8> {
        let mut w = Writer::new();
        w.bytes(&id.to_le_bytes());
        rect(&mut w, width, height);
        w.push(1, 8); // one fill style
        w.push(0x41, 8); // clipped bitmap
        w.bytes(&picture.to_le_bytes());
        let scale = 20 * 65536;
        let nbits = bits_for(&[scale, at_x * 20, at_y * 20]);
        w.push(1, 1); // has scale
        w.push(nbits as i32, 5);
        w.push(scale, nbits);
        w.push(scale, nbits);
        w.push(0, 1); // no rotate
        w.push(nbits as i32, 5);
        w.push(at_x * 20, nbits);
        w.push(at_y * 20, nbits);
        w.align();
        w.push(0, 8); // no line styles
        w.push(0, 8); // no fill or line bits
        w.push(0, 8); // end of the shape records
        w.take()
    }

    fn place_tag(depth: u16, character: u16, x: f32, y: f32) -> Vec<u8> {
        let mut w = Writer::new();
        let tx = (x * 20.0).round() as i32;
        let ty = (y * 20.0).round() as i32;
        let nbits = bits_for(&[tx, ty]);
        w.push(0, 1); // no scale
        w.push(0, 1); // no rotate
        w.push(nbits as i32, 5);
        w.push(tx, nbits);
        w.push(ty, nbits);
        let matrix = w.take();
        let mut tag = vec![0x06]; // has a character and a matrix
        tag.extend(depth.to_le_bytes());
        tag.extend(character.to_le_bytes());
        tag.extend(matrix);
        tag
    }

    fn movie(version: u8, tags: &[Vec<u8>], trailing: &[u8]) -> Vec<u8> {
        let mut body = {
            let mut w = Writer::new();
            rect(&mut w, 1000, 500);
            w.bytes(&(24u16 << 8).to_le_bytes());
            w.bytes(&1u16.to_le_bytes());
            w.take()
        };
        for tag in tags {
            body.extend(tag);
        }
        body.extend(tag(0, &[]));
        body.extend(trailing);
        let mut out = Vec::from(&b"CFX"[..]);
        out.push(version);
        out.extend([0u8; 4]);
        out.extend(compress_to_vec_zlib(&body, 6));
        out
    }

    #[test]
    fn a_movie_gives_its_name_stage_and_pictures() {
        let bytes = movie(
            10,
            &[
                tag(1000, &name_tag("ui_hud")),
                tag(1009, &image_tag(9, 1024, 512, "bwa_uitexture_41.dds")),
            ],
            &[],
        );
        let read = read(&bytes).unwrap();
        assert_eq!(read.version, 10);
        assert_eq!(read.name, "ui_hud");
        assert_eq!((read.width, read.height), (50.0, 25.0));
        assert_eq!(read.fps, 24.0);
        assert_eq!(read.frames, 1);
        assert_eq!(read.tags, 2);
        assert_eq!(
            read.images,
            vec![Image {
                id: 9,
                file: "bwa_uitexture_41.dds".into(),
                original: String::new(),
                width: 1024,
                height: 512,
            }]
        );
    }

    #[test]
    fn a_picture_reads_both_of_its_names() {
        let mut tag = Vec::new();
        tag.extend(3u16.to_le_bytes());
        tag.extend([0x09, 0x00, 0x0e, 0x00]);
        tag.extend(1024u16.to_le_bytes());
        tag.extend(1024u16.to_le_bytes());
        tag.push(21);
        tag.extend(b"stop_square_green.png");
        tag.push(20);
        tag.extend(b"bwa_uitexture_69.dds");
        let image = image(&tag).expect("one picture");
        assert_eq!(image.id, 3);
        assert_eq!(image.file, "bwa_uitexture_69.dds");
        assert_eq!(image.original, "stop_square_green.png");
        assert_eq!((image.width, image.height), (1024, 1024));
    }

    #[test]
    fn a_shape_and_its_place_give_a_cut_and_a_stage_rectangle() {
        let shape = shape_tag(1, 9, 200, 100, 0, 0); // 10 by 5 pixels
        let place = tag(26, &place_tag(1, 1, 30.0, 10.0));
        let bytes = movie(
            10,
            &[
                tag(1000, &name_tag("bwaui_slots")),
                tag(1009, &image_tag(9, 64, 64, "bwa_uitexture_9.dds")),
                tag(22, &shape),
                place,
            ],
            &[],
        );
        let read = read(&bytes).unwrap();
        assert_eq!(read.cuts.len(), 1, "{:?}", read.cuts);
        let cut = &read.cuts[0];
        assert_eq!(cut.image, 9);
        assert_eq!(
            cut.source,
            Rect {
                x: 0.0,
                y: 0.0,
                width: 10.0,
                height: 5.0
            }
        );
        assert_eq!(
            cut.stage,
            Rect {
                x: 30.0,
                y: 10.0,
                width: 10.0,
                height: 5.0
            }
        );
    }

    /// Tag 1008: a fill character, the picture it stands for, and the texel
    /// rectangle of that picture.
    fn region_tag(character: u16, image: u16, rect: [u16; 4]) -> Vec<u8> {
        let mut tag = Vec::new();
        tag.extend(character.to_le_bytes());
        tag.extend(image.to_le_bytes());
        for value in rect {
            tag.extend(value.to_le_bytes());
        }
        tag
    }

    #[test]
    fn a_region_tag_says_which_part_of_the_picture_a_fill_takes() {
        let shape = shape_tag(1, 1, 200, 100, 0, 0); // 10 by 5 pixels, fill id 1
        let place = tag(26, &place_tag(1, 1, 40.0, 50.0));
        let bytes = movie(
            10,
            &[
                tag(1009, &image_tag(9, 64, 64, "bwa_uitexture_9.dds")),
                tag(1008, &region_tag(1, 9, [20, 30, 30, 35])),
                tag(22, &shape),
                place,
            ],
            &[],
        );
        let read = read(&bytes).unwrap();
        let cut = read.cuts.first().expect("one cut");
        assert_eq!(cut.image, 9);
        assert_eq!(
            cut.source,
            Rect {
                x: 20.0,
                y: 30.0,
                width: 10.0,
                height: 5.0
            }
        );
        assert_eq!(
            cut.stage,
            Rect {
                x: 40.0,
                y: 50.0,
                width: 10.0,
                height: 5.0
            }
        );
    }

    #[test]
    fn a_region_is_reported_whether_or_not_a_shape_uses_it() {
        let bytes = movie(
            10,
            &[
                tag(1009, &image_tag(9, 128, 128, "bwa_uitexture_9.dds")),
                tag(1008, &region_tag(4, 9, [64, 8, 96, 40])),
            ],
            &[],
        );
        let read = read(&bytes).unwrap();
        assert_eq!(
            read.regions,
            vec![Region {
                character: 4,
                image: 9,
                source: Rect {
                    x: 64.0,
                    y: 8.0,
                    width: 32.0,
                    height: 32.0
                },
            }]
        );
        assert_eq!(
            read.image_of_region(&read.regions[0]).map(|i| i.width),
            Some(128)
        );
    }

    /// Tag 56: a count, then each symbol's character id and its name, ended
    /// by a zero byte.
    fn symbol_tag(symbols: &[(u16, &str)]) -> Vec<u8> {
        let mut tag = (symbols.len() as u16).to_le_bytes().to_vec();
        for (id, name) in symbols {
            tag.extend(id.to_le_bytes());
            tag.extend(name.as_bytes());
            tag.push(0);
        }
        tag
    }

    /// Tag 39: a sprite's id, its frame count and the timeline it holds.
    fn sprite_tag(id: u16, places: &[Vec<u8>]) -> Vec<u8> {
        let mut body = id.to_le_bytes().to_vec();
        body.extend((places.len() as u16).to_le_bytes());
        for place in places {
            body.extend(place);
        }
        body.extend(tag(0, &[]));
        body
    }

    #[test]
    fn an_exported_symbol_names_the_regions_its_shapes_fill() {
        let shape = shape_tag(7, 4, 200, 100, 0, 0); // fill id 4
        let sprite = sprite_tag(20, &[tag(26, &place_tag(1, 7, 0.0, 0.0))]);
        let bytes = movie(
            10,
            &[
                tag(1009, &image_tag(9, 128, 128, "bwa_uitexture_9.dds")),
                tag(1008, &region_tag(4, 9, [64, 8, 96, 40])),
                tag(22, &shape),
                tag(39, &sprite),
                tag(
                    56,
                    &symbol_tag(&[(7, "barBg"), (20, "goldbar"), (40, "aClass")]),
                ),
            ],
            &[],
        );
        let read = read(&bytes).unwrap();
        // The shape and the sprite that holds it both reach region 4; the
        // class, which owns no shape, names nothing and is left out.
        assert_eq!(
            read.symbols,
            vec![
                Symbol {
                    name: "barBg".into(),
                    regions: vec![4],
                },
                Symbol {
                    name: "goldbar".into(),
                    regions: vec![4],
                },
            ]
        );
        assert_eq!(read.symbol_of(&read.regions[0]), Some("barBg"));
    }

    #[test]
    fn a_region_no_symbol_paints_has_no_name() {
        let bytes = movie(
            10,
            &[
                tag(1009, &image_tag(9, 128, 128, "bwa_uitexture_9.dds")),
                tag(1008, &region_tag(4, 9, [0, 0, 16, 16])),
                tag(56, &symbol_tag(&[(7, "barBg")])),
            ],
            &[],
        );
        let read = read(&bytes).unwrap();
        assert!(read.symbols.is_empty(), "{:?}", read.symbols);
        assert_eq!(read.symbol_of(&read.regions[0]), None);
    }

    #[test]
    fn a_region_tag_with_no_area_is_ignored() {
        assert!(texture_region(&region_tag(1, 9, [30, 30, 20, 35])).is_none());
        assert!(texture_region(&region_tag(1, 9, [20, 30, 30, 35])).is_some());
    }

    #[test]
    fn a_cut_stops_at_the_pictures_edge() {
        // The shape is 10 by 5 pixels but the picture's corner sits 4 pixels
        // inside it, so the cut starts where the shape does, not at the
        // picture's own corner.
        let shape = shape_tag(1, 9, 200, 100, 4, 0);
        let place_bytes = place_tag(1, 1, 0.0, 0.0);
        let bytes = movie(
            10,
            &[
                tag(1009, &image_tag(9, 64, 64, "bwa_uitexture_9.dds")),
                tag(22, &shape),
                tag(26, &place_bytes),
            ],
            &[],
        );
        let read = read(&bytes).unwrap();
        let cut = &read.cuts[0];
        assert_eq!(
            cut.source,
            Rect {
                x: 0.0,
                y: 0.0,
                width: 6.0,
                height: 5.0
            }
        );
        assert_eq!(
            cut.stage,
            Rect {
                x: 4.0,
                y: 0.0,
                width: 6.0,
                height: 5.0
            }
        );
    }

    #[test]
    fn the_bytes_after_the_end_tag_are_kept_as_a_count() {
        let bytes = movie(10, &[tag(1000, &name_tag("ui_hud"))], &[1, 2, 3, 4, 5]);
        let read = read(&bytes).unwrap();
        assert_eq!(read.trailing, 5);
    }

    #[test]
    fn a_picture_is_not_a_movie() {
        let mut bytes = Vec::from(&b"DDS "[..]);
        bytes.resize(128, 0);
        assert!(!is_movie(&bytes));
        assert!(read(&bytes).is_err());
    }

    #[test]
    fn a_body_that_does_not_inflate_is_reported() {
        let mut bytes = Vec::from(&b"CFX"[..]);
        bytes.push(10);
        bytes.extend([0u8; 4]);
        bytes.extend([0x78, 0x9c, 0xff, 0xff, 0xff]);
        let error = read(&bytes).unwrap_err();
        assert!(error.contains("did not inflate"), "{error}");
    }

    #[test]
    fn a_picture_tag_that_lies_about_its_size_is_ignored() {
        let mut short = image_tag(1, 64, 64, "bwa_x.dds");
        short.truncate(14);
        let bytes = movie(10, &[tag(1009, &short)], &[]);
        assert!(read(&bytes).unwrap().images.is_empty());
    }

    #[test]
    fn a_cut_rectangle_rounds_to_whole_pixels() {
        let rect = Rect {
            x: 10.4,
            y: 3.6,
            width: 5.2,
            height: 2.5,
        };
        assert_eq!(
            rect.rounded(),
            Rect {
                x: 10.0,
                y: 4.0,
                width: 6.0,
                height: 2.0
            }
        );
    }
}

#[cfg(test)]
mod import_tests {
    use super::*;

    #[test]
    fn an_import_tag_names_its_library_and_its_clips() {
        let mut tag = b"bwaui_bars.swf\0".to_vec();
        tag.extend([1, 0]); // reserved, then digest
        tag.extend([2, 0]); // two clips
        tag.extend([21, 0]);
        tag.extend(b"health\0");
        tag.extend([28, 0]);
        tag.extend(b"energyStyles\0");
        let import = import_tag(&tag, 57).expect("the tag reads");
        assert_eq!(import.movie, "bwaui_bars.swf");
        assert_eq!(
            import.symbols,
            vec![
                (21, "health".to_string()),
                (28, "energyStyles".to_string())
            ]
        );
    }

    #[test]
    fn an_older_import_tag_puts_the_id_after_the_name() {
        let mut tag = b"bwaui_portrait.swf\0".to_vec();
        tag.extend([1, 0]);
        tag.extend(b"PortraitMC\0");
        tag.extend([26, 0]);
        let import = import_tag(&tag, 71).expect("the tag reads");
        assert_eq!(import.movie, "bwaui_portrait.swf");
        assert_eq!(import.symbols, vec![(26, "PortraitMC".to_string())]);
    }
}
