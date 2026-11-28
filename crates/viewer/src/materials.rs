//! Materials from the player's install, ready to draw: a `.mat` read, its
//! textures decoded once each, and the handles Bevy draws with. Nothing
//! from the game is stored or written.
//!
//! The mapping is the one `fmt_swtor::mat` documents: the diffuse map is
//! the colour, the gloss map's inverse is roughness, a tested or blended
//! material takes its opacity from its rotation map's red channel, a
//! two-sided material draws both faces, and an `EmissiveOnly` material is
//! unlit. A file the install does not have is reported, never guessed: the
//! caller draws its stand-in and the run's log names the file.

use std::collections::{BTreeSet, HashMap};

use bevy::asset::RenderAssetUsages;
use bevy::image::{ImageAddressMode, ImageSampler, ImageSamplerDescriptor};
use bevy::material::AlphaMode;
use bevy::pbr::StandardMaterial;
use bevy::prelude::*;
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};
use fmt_swtor::dds::Decoded;
use fmt_swtor::mat::{self, Material};
use tor_vfs::Install;

/// The handles one run has made, by the file they came from, so a texture
/// a hundred props share is decoded once.
#[derive(Default)]
pub struct Library {
    /// By install path.
    materials: HashMap<String, Option<Handle<StandardMaterial>>>,
    /// By what the image was made from (its role and paths).
    textures: HashMap<String, Option<Handle<Image>>>,
    /// Materials read this run.
    pub materials_read: usize,
    /// Textures decoded this run.
    pub textures_read: usize,
    /// Files the install does not have, by path.
    pub missing: BTreeSet<String>,
    /// Files it has that could not be read, with the reason.
    pub failed: BTreeSet<String>,
}

impl Library {
    /// The material a model names, looked up the way a `.gr2` names it
    /// (`fmt_swtor::mat::install_path`). `None` when the name does not
    /// resolve, is not in the install, or cannot be read; the library keeps
    /// the reason for [`Library::report`].
    pub fn named(
        &mut self,
        install: &Install,
        name: &str,
        materials: &mut Assets<StandardMaterial>,
        images: &mut Assets<Image>,
    ) -> Option<Handle<StandardMaterial>> {
        let path = mat::install_path(name)?;
        self.at(install, &path, materials, images)
    }

    /// The material at an install path, which is how an appearance's
    /// `index.xml` names a head's material.
    pub fn at(
        &mut self,
        install: &Install,
        path: &str,
        materials: &mut Assets<StandardMaterial>,
        images: &mut Assets<Image>,
    ) -> Option<Handle<StandardMaterial>> {
        let key = path.to_ascii_lowercase();
        if let Some(cached) = self.materials.get(&key) {
            return cached.clone();
        }
        let made = self.read(install, path, materials, images);
        self.materials.insert(key, made.clone());
        made
    }

    fn read(
        &mut self,
        install: &Install,
        path: &str,
        materials: &mut Assets<StandardMaterial>,
        images: &mut Assets<Image>,
    ) -> Option<Handle<StandardMaterial>> {
        let Some(bytes) = install.read(path) else {
            self.missing.insert(path.to_string());
            return None;
        };
        let bytes = match bytes {
            Ok(bytes) => bytes,
            Err(error) => {
                self.failed.insert(format!("{path}: {error}"));
                return None;
            }
        };
        let Ok(text) = std::str::from_utf8(&bytes) else {
            self.failed.insert(format!("{path}: the file is not text"));
            return None;
        };
        let mat = match Material::read(text) {
            Ok(mat) => mat,
            Err(error) => {
                self.failed.insert(format!("{path}: {error}"));
                return None;
            }
        };
        self.materials_read += 1;
        let look = mat.look();
        let mut out = StandardMaterial {
            // A base colour multiplies the diffuse texture, so it stays
            // white where there is one; grey only stands in for a material
            // that names no diffuse at all.
            base_color: Color::WHITE,
            perceptual_roughness: 0.8,
            alpha_mode: match (look.blended, look.cut) {
                (true, _) => AlphaMode::Blend,
                (false, Some(cut)) => AlphaMode::Mask(cut),
                (false, None) => AlphaMode::Opaque,
            },
            double_sided: look.two_sided,
            unlit: look.glows,
            ..default()
        };
        if let Some(diffuse) = mat.diffuse() {
            out.base_color_texture = self.diffuse(install, &mat, diffuse, images);
        }
        if out.base_color_texture.is_none() {
            out.base_color = Color::srgb(0.7, 0.7, 0.72);
        }
        if let Some(gloss) = mat.texture("GlossMap") {
            out.metallic_roughness_texture =
                self.roughness(install, &mat::full_path(gloss), images);
        }
        Some(materials.add(out))
    }

    /// The diffuse texture, with its opacity taken from the rotation map
    /// when the material is tested or blended.
    fn diffuse(
        &mut self,
        install: &Install,
        mat: &Material,
        diffuse: &str,
        images: &mut Assets<Image>,
    ) -> Option<Handle<Image>> {
        let diffuse_path = mat::full_path(diffuse);
        let opacity = (mat.look().cut.is_some() || mat.look().blended)
            .then(|| {
                mat.texture("RotationMap1")
                    .or_else(|| mat.texture("RotationMap"))
            })
            .flatten()
            .map(mat::full_path);
        let key = format!(
            "diffuse:{diffuse_path}:{}",
            opacity.as_deref().unwrap_or("")
        );
        if let Some(cached) = self.textures.get(&key) {
            return cached.clone();
        }
        let made = self
            .diffuse_pixels(install, &diffuse_path, opacity.as_deref())
            .map(|pixels| image(pixels, images, false));
        self.textures.insert(key, made.clone());
        made
    }

    /// A diffuse's pixels, keeping its size: with the rotation map's red
    /// channel as its opacity when there is one, else as stored.
    fn diffuse_pixels(
        &mut self,
        install: &Install,
        diffuse: &str,
        opacity: Option<&str>,
    ) -> Option<Decoded> {
        let diffuse = self.decode(install, diffuse)?;
        match opacity {
            Some(opacity) => {
                let opacity = self.decode(install, opacity)?;
                fmt_swtor::dds::with_opacity(&diffuse, &opacity)
            }
            None => Some(diffuse),
        }
    }

    /// A gloss map as the roughness Bevy's standard material reads.
    fn roughness(
        &mut self,
        install: &Install,
        path: &str,
        images: &mut Assets<Image>,
    ) -> Option<Handle<Image>> {
        let key = format!("gloss:{path}");
        if let Some(cached) = self.textures.get(&key) {
            return cached.clone();
        }
        let made = self
            .decode(install, path)
            .map(|gloss| image(fmt_swtor::dds::roughness_from_gloss(&gloss), images, true));
        self.textures.insert(key, made.clone());
        made
    }

    /// A `.dds` file's pixels, read from the install.
    fn decode(&mut self, install: &Install, path: &str) -> Option<Decoded> {
        let Some(bytes) = install.read(path) else {
            self.missing.insert(path.to_string());
            return None;
        };
        let bytes = match bytes {
            Ok(bytes) => bytes,
            Err(error) => {
                self.failed.insert(format!("{path}: {error}"));
                return None;
            }
        };
        match fmt_swtor::dds::read(&bytes) {
            Ok(decoded) => {
                self.textures_read += 1;
                Some(decoded)
            }
            Err(error) => {
                self.failed.insert(format!("{path}: {error}"));
                None
            }
        }
    }

    /// What the library did, for the run's log: how many materials and
    /// textures it read, and what it could not, so a wrong path or a
    /// changed format is named rather than silently missing.
    pub fn report(&self) -> String {
        let mut out = format!(
            "materials: {} read, {} textures decoded",
            self.materials_read, self.textures_read
        );
        if !self.missing.is_empty() {
            out.push_str(&format!(
                "; {} not in the install{}",
                self.missing.len(),
                listed(&self.missing)
            ));
        }
        if !self.failed.is_empty() {
            out.push_str(&format!(
                "; {} unreadable{}",
                self.failed.len(),
                listed(&self.failed)
            ));
        }
        out
    }
}

/// Decoded pixels as an image. A diffuse is sRGB; the maps a shader reads
/// as numbers (roughness) are linear. Textures repeat, because a prop's
/// coordinates tile across its surface.
fn image(decoded: Decoded, images: &mut Assets<Image>, linear: bool) -> Handle<Image> {
    let format = if linear {
        TextureFormat::Rgba8Unorm
    } else {
        TextureFormat::Rgba8UnormSrgb
    };
    let mut image = Image::new(
        Extent3d {
            width: decoded.width,
            height: decoded.height,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        decoded.rgba,
        format,
        RenderAssetUsages::default(),
    );
    image.sampler = ImageSampler::Descriptor(ImageSamplerDescriptor {
        address_mode_u: ImageAddressMode::Repeat,
        address_mode_v: ImageAddressMode::Repeat,
        ..default()
    });
    images.add(image)
}

/// The first few of `items`, after a colon, and how many more there are.
fn listed(items: &BTreeSet<String>) -> String {
    const SHOWN: usize = 5;
    let shown: Vec<&str> = items.iter().take(SHOWN).map(String::as_str).collect();
    let mut out = format!(": {}", shown.join(", "));
    if items.len() > SHOWN {
        out.push_str(&format!(" and {} more", items.len() - SHOWN));
    }
    out
}
