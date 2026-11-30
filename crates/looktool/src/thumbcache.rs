//! The picker's small pictures on disk, so a second launch does not draw
//! them again.
//!
//! One file per picture, holding the raw RGBA of a [`thumbs::SIDE`] square.
//! The name is a hash of what the picture is drawn from: the model's mesh
//! path with the body type filled in, its material and its group overrides.
//! Two slots that name the same file therefore share one picture, and a
//! change to any of those files makes a new name rather than showing a stale
//! picture.
//!
//! The folder is `$OPENHERO_CACHE/thumbs`, else `~/.cache/OpenHero/thumbs`.
//! `OPENHERO_NO_CACHE=1` turns the cache off, the same way it turns off the
//! install's own caches.

use std::path::PathBuf;

use eframe::egui::ColorImage;

use crate::thumbs::SIDE;

/// Bumped when the way a picture is drawn changes, so old files are not
/// shown for new art.
const VERSION: u32 = 2;

const FNV_OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
const FNV_PRIME: u64 = 0x0000_0100_0000_01b3;

/// A picture's name on disk: the hash of the files it is drawn from.
pub fn key(mesh: &str, material: Option<&str>, overrides: &[(i32, String)]) -> String {
    let mut hash = FNV_OFFSET;
    let mut feed = |text: &str| {
        for byte in text.as_bytes() {
            hash ^= u64::from(*byte);
            hash = hash.wrapping_mul(FNV_PRIME);
        }
        hash ^= 0xff;
        hash = hash.wrapping_mul(FNV_PRIME);
    };
    feed(&format!("v{VERSION}"));
    feed(mesh);
    feed(material.unwrap_or(""));
    for (at, file) in overrides {
        feed(&format!("{at}:{file}"));
    }
    format!("{hash:016x}")
}

/// The folder the pictures are kept in, when the cache is on.
pub fn folder() -> Option<PathBuf> {
    if std::env::var_os("OPENHERO_NO_CACHE").is_some() {
        return None;
    }
    let base = std::env::var_os("OPENHERO_CACHE")
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".cache").join("OpenHero"))
        })?;
    Some(base.join("thumbs"))
}

/// Whether a picture is already on disk, without reading it.
pub fn has(key: &str) -> bool {
    let Some(folder) = folder() else {
        return false;
    };
    std::fs::metadata(folder.join(format!("{key}.rgba")))
        .map(|meta| meta.len() == (SIDE * SIDE * 4) as u64)
        .unwrap_or(false)
}

/// A picture from the cache, when it is there and whole.
pub fn read(key: &str) -> Option<ColorImage> {
    let path = folder()?.join(format!("{key}.rgba"));
    let bytes = std::fs::read(path).ok()?;
    let side = SIDE;
    (bytes.len() == side * side * 4)
        .then(|| ColorImage::from_rgba_unmultiplied([side, side], &bytes))
}

/// Writes a picture for the next launch. A cache that cannot be written is
/// not an error: the picture is still on screen for this run.
pub fn write(key: &str, image: &ColorImage) {
    let Some(folder) = folder() else {
        return;
    };
    if std::fs::create_dir_all(&folder).is_err() {
        return;
    }
    let mut bytes = Vec::with_capacity(image.pixels.len() * 4);
    for pixel in &image.pixels {
        bytes.extend_from_slice(&pixel.to_array());
    }
    let _ = std::fs::write(folder.join(format!("{key}.rgba")), bytes);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn picture() -> ColorImage {
        ColorImage::new(
            [SIDE, SIDE],
            vec![eframe::egui::Color32::from_rgb(1, 2, 3); SIDE * SIDE],
        )
    }

    #[test]
    fn the_name_follows_the_files_the_picture_is_drawn_from() {
        let plain = key("resources/a.gr2", Some("resources/a.mat"), &[]);
        assert_eq!(plain.len(), 16, "a hex name: {plain}");
        assert_eq!(plain, key("resources/a.gr2", Some("resources/a.mat"), &[]));
        assert_ne!(plain, key("resources/b.gr2", Some("resources/a.mat"), &[]));
        assert_ne!(plain, key("resources/a.gr2", Some("resources/b.mat"), &[]));
        assert_ne!(plain, key("resources/a.gr2", None, &[]));
        assert_ne!(
            plain,
            key(
                "resources/a.gr2",
                Some("resources/a.mat"),
                &[(1, "resources/eye.mat".into())]
            ),
            "an override changes what is drawn"
        );
    }

    #[test]
    fn a_picture_written_comes_back_the_same() {
        let folder = std::env::temp_dir().join(format!("openhero-thumbs-{}", std::process::id()));
        // SAFETY: this test owns the variable for the run of the test.
        unsafe { std::env::set_var("OPENHERO_CACHE", &folder) };
        let key = "cafe0000cafe0000";
        assert!(read(key).is_none(), "nothing is there yet");
        let drawn = picture();
        write(key, &drawn);
        let back = read(key).expect("the picture just written");
        assert_eq!(back.size, drawn.size);
        assert_eq!(back.pixels, drawn.pixels);
        let _ = std::fs::remove_dir_all(&folder);
    }
}
