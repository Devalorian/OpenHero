//! The interface's own pictures, loaded for the HUD.
//!
//! `data/ui/pictures.txt` names the art in the game's `main_gfx` archives by
//! the hash the archive files it under. The HUD asks for a picture by its
//! name, so the names are the only thing this module needs to know: the table
//! is compiled in, and the pixels come from the install at start-up.
//!
//! `data/ui/sprites.txt` does the same for a *part* of a picture: a rectangle
//! cut out of it at the coordinates a Scaleform movie draws. The movies place
//! the interface, so a widget cut this way uses the game's own arithmetic
//! instead of a guess about where the art sits inside an atlas.
//!
//! `data/ui/slices.txt` says how far in from each edge a picture or a cut
//! stops being its own corner. A name with insets is drawn nine-sliced, so a
//! 27 texel window body or a 28 texel button keeps its corners at any size;
//! a name without them is stretched, as before.
//!
//! Nothing is fatal. A machine without an install, a patch that drops a
//! picture, or art the reader cannot decode leaves that name without a
//! handle, and the HUD keeps the flat panel it drew before.

use bevy::asset::RenderAssetUsages;
use bevy::image::Image;
use bevy::prelude::*;
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};
use bevy::sprite::{BorderRect, SliceScaleMode, TextureSlicer};
use fmt_swtor::gfx::Rect;
use std::collections::HashMap;

/// The pictures the HUD draws whole, by the name the table gives them. Every
/// one is a whole widget rather than a cut from a larger atlas.
pub const PICTURES: [&str; 3] = ["window.frame", "frame.slots", "frame.rounded"];

/// The largest side a picture is decoded at. The window chrome is 2048 by
/// 1024 and is drawn at a few hundred pixels; the rest are small already.
const MAX_SIDE: u32 = 1024;

/// The interface's pictures and sprites that could be read, by name.
#[derive(Debug, Default)]
pub struct Art {
    pictures: HashMap<&'static str, Handle<Image>>,
    slices: HashMap<&'static str, Slice>,
    /// The element the GUI profile places the player's frame with, when the
    /// install gave a profile to read.
    player_frame: Option<swtor_world::ui::Element>,
}

impl Art {
    /// The handle for a picture or a sprite, or none when the install did not
    /// give one.
    pub fn get(&self, name: &str) -> Option<Handle<Image>> {
        self.pictures.get(name).cloned()
    }

    /// The nine-slice insets a name was given, if it has any.
    pub fn slice(&self, name: &str) -> Option<Slice> {
        self.slices.get(name).copied()
    }

    /// How an image of this name should be drawn: nine-sliced when the table
    /// has insets for it, stretched otherwise. A widget that keeps its
    /// corners is the whole point of the table, so this is the only place a
    /// widget asks and the only place the answer can differ.
    pub fn mode(&self, name: &str) -> NodeImageMode {
        let Some(slice) = self.slice(name) else {
            return NodeImageMode::Stretch;
        };
        NodeImageMode::Sliced(TextureSlicer {
            border: slice.border(),
            center_scale_mode: SliceScaleMode::Stretch,
            sides_scale_mode: if slice.tile {
                SliceScaleMode::Tile { stretch_value: 1.0 }
            } else {
                SliceScaleMode::Stretch
            },
            max_corner_scale: 1.0,
        })
    }

    /// Where the profile puts the player's frame: its anchor code and the
    /// offsets from that anchor. None when the install gave no profile, and
    /// the HUD then uses the numbers the shipped profile carries.
    pub fn player_frame(&self) -> Option<&swtor_world::ui::Element> {
        self.player_frame.as_ref()
    }

    /// How many of the HUD's pictures and sprites were read.
    pub fn len(&self) -> usize {
        self.pictures.len()
    }

    pub fn is_empty(&self) -> bool {
        self.pictures.is_empty()
    }
}

/// The shipped name table, compiled in: the release folder carries `data/`,
/// but a build run from anywhere should still know its own names.
pub const TABLE: &str = include_str!("../../../data/ui/pictures.txt");

/// The shipped sprite table, compiled in for the same reason.
pub const SPRITES: &str = include_str!("../../../data/ui/sprites.txt");

/// The shipped slice table, compiled in for the same reason.
pub const SLICES: &str = include_str!("../../../data/ui/slices.txt");

/// How far in from each edge a picture's own art stops, so a widget can be
/// any size with its corners unchanged.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Slice {
    /// Insets from the left, right, top and bottom edges, in the decoded
    /// picture's texels.
    pub left: f32,
    pub right: f32,
    pub top: f32,
    pub bottom: f32,
    /// The sides repeat rather than stretch, for art drawn as a pattern.
    pub tile: bool,
}

impl Slice {
    /// These insets as Bevy's own border, which is a minimum corner and a
    /// maximum one rather than four sides.
    pub fn border(self) -> BorderRect {
        BorderRect {
            min_inset: Vec2::new(self.left, self.top),
            max_inset: Vec2::new(self.right, self.bottom),
        }
    }

    /// Whether the insets leave something to stretch in a picture of this
    /// size. Insets that meet or cross would ask Bevy to slice a corner out
    /// of nothing.
    pub fn fits(self, width: u32, height: u32) -> bool {
        self.left + self.right < width as f32 && self.top + self.bottom < height as f32
    }
}

/// Read the HUD's pictures and sprites out of the install.
pub fn load(images: &mut Assets<Image>) -> Art {
    let install = tor_vfs::Install::find().and_then(|root| tor_vfs::Install::open(&root).ok());
    load_with_install(install.as_ref(), images)
}

/// Read the HUD's pictures and sprites from an already-opened install.
pub fn load_with_install(install: Option<&tor_vfs::Install>, images: &mut Assets<Image>) -> Art {
    let mut art = Art::default();
    let Ok(names) = swtor_world::ui::read_names(TABLE) else {
        return art;
    };
    let Ok(sprites) = read_sprites(SPRITES) else {
        return art;
    };
    let Some(install) = install else {
        return art;
    };
    // The player's frame takes its place from the profile rather than from a
    // number typed into the HUD, because that is where the game keeps it.
    art.player_frame = swtor_world::ui::profile(install).ok().and_then(|elements| {
        elements
            .into_iter()
            .find(|element| element.name == "PlayerPortrait")
    });
    // Every picture's size, so a slice row can be checked against the art it
    // claims to slice before it is used.
    let mut sizes: HashMap<&'static str, (u32, u32)> = HashMap::new();
    for name in PICTURES {
        let Some(named) = names.iter().find(|named| named.name == name) else {
            continue;
        };
        let Ok(picture) = install
            .read_hash(named.hash)
            .and_then(Result::ok)
            .ok_or_else(|| "not in the install".to_string())
            .and_then(|bytes| fmt_swtor::dds::read_capped(&bytes, MAX_SIDE))
        else {
            continue;
        };
        sizes.insert(name, (picture.width, picture.height));
        art.pictures.insert(name, texture(images, &picture));
    }
    let whole = art.pictures.len();
    let mut sheets: HashMap<u64, Option<fmt_swtor::dds::Decoded>> = HashMap::new();
    for (name, hash, rect) in sprites {
        let picture = sheets.entry(hash).or_insert_with(|| {
            install
                .read_hash(hash)
                .and_then(Result::ok)
                .and_then(|bytes| fmt_swtor::dds::read(&bytes).ok())
        });
        let Some(picture) = picture.as_ref() else {
            continue;
        };
        let Some(cut) = crop(picture, rect) else {
            continue;
        };
        sizes.insert(name, (cut.width, cut.height));
        art.pictures.insert(name, texture(images, &cut));
    }
    let mut kept = 0usize;
    for (name, slice) in read_slices(SLICES).unwrap_or_default() {
        let Some(&(width, height)) = sizes.get(name) else {
            continue;
        };
        if !slice.fits(width, height) {
            warn!(
                "ui art: `{name}` is {width} by {height} and its insets \
                 {},{}/{},{} leave nothing to stretch",
                slice.left, slice.right, slice.top, slice.bottom
            );
            continue;
        }
        art.slices.insert(name, slice);
        kept += 1;
    }
    // The counts say whether the HUD is drawing the game's art or the flat
    // panels it falls back to, which a screenshot alone cannot tell.
    info!(
        "ui art: {whole} whole picture(s), {} sprite cut(s) and {kept} nine-slice(s) read",
        art.pictures.len() - whole
    );
    art
}

/// One sprite table line: the name the HUD asks for, the picture's hash and
/// the rectangle to cut, in that picture's texels.
pub fn read_sprites(text: &str) -> Result<Vec<(&str, u64, Rect)>, String> {
    let mut sprites: Vec<(&str, u64, Rect)> = Vec::new();
    for (number, line) in text.lines().enumerate() {
        let line = line.split('#').next().unwrap_or_default().trim();
        if line.is_empty() {
            continue;
        }
        let line_number = number + 1;
        let words: Vec<&str> = line.split_whitespace().collect();
        if words.len() != 6 {
            return Err(format!(
                "line {line_number}: a sprite is a name, a hash and four numbers"
            ));
        }
        let name = words[0];
        if !name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
        {
            return Err(format!(
                "line {line_number}: `{name}` holds a character a name should not"
            ));
        }
        if sprites.iter().any(|sprite| sprite.0 == name) {
            return Err(format!("line {line_number}: `{name}` is named twice"));
        }
        let hash = words[1];
        if hash.len() != 16 || !hash.chars().all(|c| c.is_ascii_hexdigit()) {
            return Err(format!("line {line_number}: `{hash}` is not 16 hex digits"));
        }
        let hash = u64::from_str_radix(hash, 16).unwrap_or_default();
        let mut numbers = [0.0f32; 4];
        for (slot, word) in numbers.iter_mut().zip(&words[2..]) {
            let Ok(value) = word.parse::<f32>() else {
                return Err(format!(
                    "line {line_number}: `{word}` is not a whole number of texels"
                ));
            };
            *slot = value;
        }
        let rect = Rect {
            x: numbers[0],
            y: numbers[1],
            width: numbers[2],
            height: numbers[3],
        };
        if rect.is_empty() {
            return Err(format!("line {line_number}: `{name}` has no area"));
        }
        sprites.push((name, hash, rect));
    }
    Ok(sprites)
}

/// One slice table line: a picture or a sprite's name, and how far in from
/// each edge its own art stops. Read the way [`read_sprites`] reads its own
/// table: a comment starts at `#`, a bad line is reported with its number
/// and never skipped, and a name used twice is an error rather than the
/// second line winning.
pub fn read_slices(text: &str) -> Result<Vec<(&str, Slice)>, String> {
    let mut slices: Vec<(&str, Slice)> = Vec::new();
    for (number, line) in text.lines().enumerate() {
        let line = line.split('#').next().unwrap_or_default().trim();
        if line.is_empty() {
            continue;
        }
        let line_number = number + 1;
        let words: Vec<&str> = line.split_whitespace().collect();
        if words.len() != 5 && words.len() != 6 {
            return Err(format!(
                "line {line_number}: a slice is a name, four insets and an optional `tile`"
            ));
        }
        let name = words[0];
        if !name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
        {
            return Err(format!(
                "line {line_number}: `{name}` holds a character a name should not"
            ));
        }
        if slices.iter().any(|(other, _)| *other == name) {
            return Err(format!("line {line_number}: `{name}` is named twice"));
        }
        let mut insets = [0.0f32; 4];
        for (slot, word) in insets.iter_mut().zip(&words[1..5]) {
            let Ok(value) = word.parse::<f32>() else {
                return Err(format!(
                    "line {line_number}: `{word}` is not a number of texels"
                ));
            };
            if !(value >= 0.0) || !value.is_finite() {
                return Err(format!(
                    "line {line_number}: `{word}` is not a number of texels"
                ));
            }
            *slot = value;
        }
        let tile = match words.get(5) {
            None => false,
            Some(&"tile") => true,
            Some(other) => {
                return Err(format!(
                    "line {line_number}: `{other}` is not the word `tile`"
                ));
            }
        };
        slices.push((
            name,
            Slice {
                left: insets[0],
                right: insets[1],
                top: insets[2],
                bottom: insets[3],
                tile,
            },
        ));
    }
    Ok(slices)
}

/// The part of a picture a rectangle covers, in whole texels and clipped to
/// the picture's edge. A rectangle entirely outside it gives none.
pub fn crop(picture: &fmt_swtor::dds::Decoded, rect: Rect) -> Option<fmt_swtor::dds::Decoded> {
    let rect = rect.rounded();
    let left = rect.x.max(0.0) as u32;
    let top = rect.y.max(0.0) as u32;
    let right = (rect.x + rect.width).min(picture.width as f32).max(0.0) as u32;
    let bottom = (rect.y + rect.height).min(picture.height as f32).max(0.0) as u32;
    if right <= left || bottom <= top {
        return None;
    }
    let width = right - left;
    let height = bottom - top;
    let mut rgba = Vec::with_capacity((width * height * 4) as usize);
    for y in top..bottom {
        let from = ((y * picture.width + left) * 4) as usize;
        let to = from + (width * 4) as usize;
        rgba.extend_from_slice(&picture.rgba[from..to]);
    }
    Some(fmt_swtor::dds::Decoded {
        width,
        height,
        rgba,
    })
}

fn texture(images: &mut Assets<Image>, picture: &fmt_swtor::dds::Decoded) -> Handle<Image> {
    images.add(Image::new(
        Extent3d {
            width: picture.width,
            height: picture.height,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        picture.rgba.clone(),
        TextureFormat::Rgba8UnormSrgb,
        RenderAssetUsages::default(),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_picture_the_hud_draws_has_a_name() {
        let names = swtor_world::ui::read_names(TABLE).expect("the shipped table reads");
        for name in PICTURES {
            assert!(
                names.iter().any(|named| named.name == name),
                "`{name}` is not in data/ui/pictures.txt"
            );
        }
    }

    #[test]
    fn a_picture_that_was_not_read_has_no_handle() {
        let art = Art::default();
        assert!(art.get("window.frame").is_none());
        assert!(art.is_empty());
    }

    #[test]
    fn the_shipped_sprite_table_reads() {
        let sprites = read_sprites(SPRITES).expect("the shipped table reads");
        assert!(!sprites.is_empty(), "the shipped table cuts nothing");
        for (name, _, rect) in &sprites {
            assert!(
                !PICTURES.contains(name),
                "`{name}` is both a whole picture and a sprite"
            );
            assert!(!rect.is_empty(), "`{name}` has no area");
        }
    }

    #[test]
    fn a_slice_line_reads_its_insets() {
        let slices =
            read_slices("window.body 9 8 7 6\nbtn.frame 3 3 3 3 tile  # a comment\n").unwrap();
        assert_eq!(
            slices,
            vec![
                (
                    "window.body",
                    Slice {
                        left: 9.0,
                        right: 8.0,
                        top: 7.0,
                        bottom: 6.0,
                        tile: false
                    }
                ),
                (
                    "btn.frame",
                    Slice {
                        left: 3.0,
                        right: 3.0,
                        top: 3.0,
                        bottom: 3.0,
                        tile: true
                    }
                ),
            ]
        );
    }

    #[test]
    fn a_slice_line_with_a_number_missing_is_reported_with_its_line() {
        let err = read_slices("window.body 9 9 9\n").unwrap_err();
        assert!(err.contains("line 1"), "{err}");
        let err = read_slices("window.body -9 9 9 9\n").unwrap_err();
        assert!(err.contains("not a number of texels"), "{err}");
    }

    #[test]
    fn insets_must_leave_something_to_stretch() {
        let slice = Slice {
            left: 20.0,
            right: 20.0,
            top: 4.0,
            bottom: 4.0,
            tile: false,
        };
        assert!(slice.fits(84, 28));
        assert!(!slice.fits(40, 28), "the left and right insets meet");
        assert!(!slice.fits(84, 8), "the top and bottom insets meet");
    }

    #[test]
    fn the_shipped_slice_table_names_art_the_hud_loads() {
        let pictures = swtor_world::ui::read_names(TABLE).expect("the shipped table reads");
        let sprites = read_sprites(SPRITES).expect("the shipped table reads");
        let slices = read_slices(SLICES).expect("the shipped slice table reads");
        assert!(!slices.is_empty(), "the shipped slice table slices nothing");
        for (name, slice) in &slices {
            assert!(
                PICTURES.contains(name)
                    || sprites.iter().any(|(sprite, ..)| sprite == name)
                    || pictures.iter().any(|named| named.name == *name),
                "`{name}` is sliced but not loaded"
            );
            assert!(
                slice.left > 0.0 || slice.top > 0.0,
                "`{name}` has an inset of nothing on two sides"
            );
        }
    }

    #[test]
    fn a_sprite_line_reads_its_rectangle() {
        let sprites = read_sprites("slot.frame 321332dba40eb4d8 491 194 28 28\n").unwrap();
        assert_eq!(
            sprites,
            vec![(
                "slot.frame",
                0x3213_32db_a40e_b4d8,
                Rect {
                    x: 491.0,
                    y: 194.0,
                    width: 28.0,
                    height: 28.0
                }
            )]
        );
    }

    #[test]
    fn a_sprite_line_with_a_word_missing_is_reported_with_its_line() {
        let err = read_sprites("slot.frame 321332dba40eb4d8 491 194 28\n").unwrap_err();
        assert!(err.contains("line 1"), "{err}");
    }

    #[test]
    fn two_sprites_cannot_share_a_name() {
        let err = read_sprites(
            "a 0000000000000001 0 0 4 4\nb 0000000000000002 0 0 4 4\na 0000000000000003 0 0 4 4\n",
        )
        .unwrap_err();
        assert!(err.contains("named twice"), "{err}");
    }

    #[test]
    fn a_crop_takes_the_rectangle_out_of_the_picture() {
        // A 4 by 3 picture whose red channel counts texels left to right.
        let mut rgba = Vec::new();
        for y in 0..3u32 {
            for x in 0..4u32 {
                rgba.extend([(y * 4 + x) as u8, 0, 0, 255]);
            }
        }
        let picture = fmt_swtor::dds::Decoded {
            width: 4,
            height: 3,
            rgba,
        };
        let cut = crop(
            &picture,
            Rect {
                x: 1.0,
                y: 1.0,
                width: 2.0,
                height: 2.0,
            },
        )
        .expect("the rectangle is inside the picture");
        assert_eq!((cut.width, cut.height), (2, 2));
        assert_eq!(&cut.rgba[..8], &[5, 0, 0, 255, 6, 0, 0, 255]);
        assert_eq!(&cut.rgba[8..], &[9, 0, 0, 255, 10, 0, 0, 255]);
    }

    #[test]
    fn a_crop_past_the_edge_keeps_what_fits() {
        let picture = fmt_swtor::dds::Decoded {
            width: 2,
            height: 2,
            rgba: vec![255; 2 * 2 * 4],
        };
        let cut = crop(
            &picture,
            Rect {
                x: 1.0,
                y: 1.0,
                width: 4.0,
                height: 4.0,
            },
        )
        .expect("one texel is inside");
        assert_eq!((cut.width, cut.height), (1, 1));
        assert!(
            crop(
                &picture,
                Rect {
                    x: 5.0,
                    y: 5.0,
                    width: 2.0,
                    height: 2.0
                }
            )
            .is_none()
        );
    }
}
