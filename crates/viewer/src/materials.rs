//! Materials from the player's install, ready to draw: the maps
//! `swtor_world::materials` resolves become Bevy handles. Nothing from the
//! game is stored or written.
//!
//! The resolution — which maps a `.mat` names, what they are decoded at, the
//! opacity in the rotation map, the gloss as roughness, the packed normal
//! unpacked, the run's texel budget — is the shared crate's, so `tor
//! materials` prices exactly what this loads. This module only turns the
//! pixels into images and the look into a [`StandardMaterial`].

use std::collections::HashMap;
use std::sync::Arc;

use bevy::asset::RenderAssetUsages;
use bevy::image::{ImageAddressMode, ImageFilterMode, ImageSampler, ImageSamplerDescriptor};
use bevy::material::AlphaMode;
use bevy::pbr::StandardMaterial;
use bevy::prelude::*;
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};
use fmt_swtor::dds::Decoded;
use tor_vfs::Install;

/// The caps and the budget are the shared crate's, so the report and the
/// run cannot drift apart.
pub use swtor_world::appearance::FaceLayers;
pub use swtor_world::materials::{Dye, HEAD_MAX_SIDE, PROP_MAX_SIDE, TEXEL_BUDGET, surface};

/// Computes the subsurface scatter emission for a `SkinB` material from its
/// `.mat` parameters (`FleshBrightness` and `FlushTone`) and the character's
/// skin colour. Blending `FlushTone` with the character's own skin tone keeps
/// human and Sith Pureblood faces warm in blue room lighting without tinting
/// blue- or green-skinned species orange.
fn skin_scatter_emissive(
    params: &swtor_world::materials::CharacterParams,
    skin_rgb: Option<[u8; 3]>,
) -> LinearRgba {
    let strength = params.flesh_brightness.clamp(0.03, 0.25);
    let [fr, fg, fb] = params.flush_tone;
    let (r, g, b) = if let Some([sr, sg, sb]) = skin_rgb {
        let lr = (sr as f32 / 255.0).powf(2.2);
        let lg = (sg as f32 / 255.0).powf(2.2);
        let lb = (sb as f32 / 255.0).powf(2.2);
        (
            fr * 0.65 + lr * 0.35,
            fg * 0.65 + lg * 0.35,
            fb * 0.65 + lb * 0.35,
        )
    } else {
        (fr, fg, fb)
    };
    LinearRgba::new(r * strength, g * strength, b * strength, 1.0)
}

/// Computes the subtle self-illumination for an `Eye` material. Normal eyes
/// get a small lift so the iris stays readable under brow shadow; vivid
/// high-saturation warm eyes (such as Sith Pureblood red or yellow eyes) get
/// a stronger glow.
fn eye_emissive(dye: Option<Dye>) -> LinearRgba {
    if let Some((rgb, _)) = dye {
        let r = rgb[0] as f32 / 255.0;
        let g = rgb[1] as f32 / 255.0;
        let b = rgb[2] as f32 / 255.0;
        let max_c = r.max(g).max(b);
        let min_c = r.min(g).min(b);
        let sat = if max_c > 0.01 {
            (max_c - min_c) / max_c
        } else {
            0.0
        };
        // High-saturation warm irises (red, orange, yellow) glow like Sith eyes.
        if sat > 0.72 && r > 0.55 && r > b * 2.0 {
            let glow = 0.85 * sat;
            return LinearRgba::new(r * glow, g * glow, b * glow, 1.0);
        }
    }
    LinearRgba::new(0.08, 0.08, 0.08, 1.0)
}

/// The handles one run has made: each material and each image once, by the
/// file and cap it came from.
#[derive(Default)]
pub struct Library {
    inner: swtor_world::materials::Library,
    materials: HashMap<String, Option<Handle<StandardMaterial>>>,
    images: HashMap<(usize, bool), Handle<Image>>,
    /// Materials with `AnimatedUV` scroll speeds, updated each frame.
    pub animated: Vec<(Handle<StandardMaterial>, Vec2)>,
}

impl Library {
    /// A library that may decode `budget` texels, apart from any other
    /// library's. The area's NPCs get one of their own, so that the props,
    /// which are decoded first, cannot use up the textures their faces need.
    pub fn with_budget(budget: usize) -> Self {
        Library {
            inner: swtor_world::materials::Library::with_budget(budget),
            ..Library::default()
        }
    }

    /// The material a model names, at a prop's cap.
    pub fn named(
        &mut self,
        install: &Install,
        name: &str,
        materials: &mut Assets<StandardMaterial>,
        images: &mut Assets<Image>,
    ) -> Option<Handle<StandardMaterial>> {
        let path = fmt_swtor::mat::install_path(name)?;
        self.capped(install, &path, PROP_MAX_SIDE, materials, images)
    }

    /// The material at an install path, at a head's cap, which is how an
    /// appearance's `index.xml` names a head's material.
    pub fn at(
        &mut self,
        install: &Install,
        path: &str,
        materials: &mut Assets<StandardMaterial>,
        images: &mut Assets<Image>,
    ) -> Option<Handle<StandardMaterial>> {
        self.capped(install, path, HEAD_MAX_SIDE, materials, images)
    }

    /// The material at an install path with a garment's dye and, on a part
    /// the game paints with it, a character's skin colour: how an NPC's slot
    /// is drawn. Both are read from the record by `swtor_world::appearance`,
    /// the same way the look tool reads them.
    pub fn at_dressed(
        &mut self,
        install: &Install,
        path: &str,
        dye: Option<Dye>,
        skin: Option<[u8; 3]>,
        face: Option<&FaceLayers>,
        materials: &mut Assets<StandardMaterial>,
        images: &mut Assets<Image>,
    ) -> Option<Handle<StandardMaterial>> {
        self.capped_dressed(
            install,
            path,
            HEAD_MAX_SIDE,
            dye,
            skin,
            face,
            materials,
            images,
        )
    }

    fn capped(
        &mut self,
        install: &Install,
        path: &str,
        max_side: u32,
        materials: &mut Assets<StandardMaterial>,
        images: &mut Assets<Image>,
    ) -> Option<Handle<StandardMaterial>> {
        self.capped_dressed(install, path, max_side, None, None, None, materials, images)
    }

    fn capped_dressed(
        &mut self,
        install: &Install,
        path: &str,
        max_side: u32,
        dye: Option<Dye>,
        skin: Option<[u8; 3]>,
        face: Option<&FaceLayers>,
        materials: &mut Assets<StandardMaterial>,
        images: &mut Assets<Image>,
    ) -> Option<Handle<StandardMaterial>> {
        let face = face.filter(|face| !face.is_empty());
        let key = format!(
            "{max_side}:{}:{dye:?}:{skin:?}:{face:?}",
            path.to_ascii_lowercase()
        );
        if let Some(cached) = self.materials.get(&key) {
            return cached.clone();
        }
        let resolved = self.inner.capped_maps_dyed(
            install,
            path,
            max_side,
            swtor_world::materials::Maps::All,
            dye,
        );
        let made = resolved.map(|resolved| {
            let [tr, tg, tb, ta] = resolved.tint;
            let gain = if resolved.unlit {
                resolved.hdr_gain
            } else {
                1.0
            };
            let base_color = if gain > 1.01 {
                Color::LinearRgba(LinearRgba::new(tr * gain, tg * gain, tb * gain, ta))
            } else {
                Color::srgba(tr, tg, tb, ta)
            };
            let mut out = StandardMaterial {
                // A base colour multiplies the diffuse texture, so it stays
                // white where there is one; tinted/HDR on `AnimatedUV`
                // displays and grey only where a material names no diffuse.
                base_color,
                perceptual_roughness: if resolved.roughness.is_some() {
                    1.0
                } else {
                    0.8
                },
                metallic: if resolved.metallic && resolved.roughness.is_some() {
                    1.0
                } else {
                    0.0
                },
                alpha_mode: match resolved.alpha {
                    swtor_world::materials::Alpha::Opaque => AlphaMode::Opaque,
                    swtor_world::materials::Alpha::Mask(cut) => AlphaMode::Mask(cut),
                    swtor_world::materials::Alpha::Blend => AlphaMode::Blend,
                    swtor_world::materials::Alpha::Add => AlphaMode::Add,
                },
                double_sided: resolved.two_sided,
                unlit: resolved.unlit,
                fog_enabled: !resolved.skydome,
                ..default()
            };
            let is_hair = resolved.shader == swtor_world::materials::ShaderKind::Hair
                || path.to_ascii_lowercase().contains("/hair_");
            let is_skin = resolved.shader == swtor_world::materials::ShaderKind::Skin;
            let is_eye = resolved.shader == swtor_world::materials::ShaderKind::Eye;
            if let Some(diffuse) = &resolved.diffuse {
                let handle = match skin {
                    // A head's colour map is painted in one neutral tone and
                    // the game paints the character's skin over it.
                    Some(colour) if is_hair => {
                        let tinted = swtor_world::materials::tinted_hair(diffuse, colour);
                        image(&tinted, images, false)
                    }
                    Some(colour) => {
                        let mut tinted = swtor_world::materials::tinted_skin(diffuse, colour);
                        // A face's complexion and makeup are painted over
                        // its skin: eyebrows, blush, eyeshadow and lips.
                        if let Some(face) = face {
                            let mut layer = |path: &Option<String>| {
                                path.as_deref()
                                    .and_then(|path| self.inner.texture(install, path, max_side))
                            };
                            let complexion = layer(&face.complexion);
                            let facepaint = layer(&face.facepaint);
                            tinted = swtor_world::materials::painted_face(
                                &tinted,
                                complexion.as_deref(),
                                facepaint.as_deref(),
                            );
                        }
                        // The game's skin shader scatters light through the
                        // flesh using `FleshBrightness` and `FlushTone`. The
                        // glow uses the painted map, so brows and makeup stay
                        // dark.
                        let handle = image(&tinted, images, false);
                        out.emissive = skin_scatter_emissive(&resolved.character, Some(colour));
                        out.emissive_texture = Some(handle.clone());
                        handle
                    }
                    None => self.image(diffuse, images, false),
                };
                out.base_color_texture = Some(handle);
            }
            if out.base_color_texture.is_none() {
                out.base_color = Color::srgb(0.7, 0.7, 0.72);
            }
            if is_hair {
                // `HairC` carries `RimWidth` and `RimStrength` for its strand
                // sheen. Anisotropy + clearcoat give the characteristic band
                // highlight across hair strands, and double-sided rendering
                // keeps thin hair card tips visible from every angle.
                let rim = resolved.character.rim_strength.clamp(0.25, 2.0);
                out.clearcoat = (0.35 * rim).clamp(0.2, 0.7);
                out.clearcoat_perceptual_roughness = 0.42;
                out.anisotropy_strength = 0.65;
                out.anisotropy_rotation = 0.0;
                out.reflectance = 0.35;
                out.double_sided = true;
            } else if is_skin || (skin.is_some() && !is_eye) {
                // Real skin has a lower dielectric F0 than plastic (~0.028)
                // and a soft oil sheen that catches highlights on the nose
                // bridge, cheekbones, brow ridges and lips.
                out.reflectance = 0.35;
                out.clearcoat = 0.12;
                out.clearcoat_perceptual_roughness = 0.45;
                if out.emissive_texture.is_none()
                    && let Some(tex) = out.base_color_texture.clone()
                {
                    out.emissive = skin_scatter_emissive(&resolved.character, skin);
                    out.emissive_texture = Some(tex);
                }
            } else if is_eye {
                // Wet cornea clearcoat for crisp specular catchlights, plus
                // subtle iris lift (or Sith glow for saturated warm eyes).
                out.clearcoat = 1.0;
                out.clearcoat_perceptual_roughness = 0.04;
                out.reflectance = 0.65;
                if resolved.roughness.is_none() {
                    out.perceptual_roughness = 0.15;
                }
                if let Some(tex) = out.base_color_texture.clone() {
                    out.emissive = eye_emissive(dye);
                    out.emissive_texture = Some(tex);
                }
            }
            if let Some(roughness) = &resolved.roughness {
                out.metallic_roughness_texture = Some(self.image(roughness, images, true));
            }
            if let Some(normal) = &resolved.normal {
                out.normal_map_texture = Some(self.image(normal, images, true));
            }
            if let Some(emissive) = &resolved.emissive {
                // Emissive strips, ceiling light panels and consoles glow into
                // the HDR bloom pass regardless of camera exposure.
                out.emissive = LinearRgba::rgb(3.2, 3.2, 3.2);
                out.emissive_exposure_weight = 0.0;
                out.emissive_texture = Some(self.image(emissive, images, false));
            }
            let handle = materials.add(out);
            if let Some(scroll) = resolved.uv_scroll {
                self.animated
                    .push((handle.clone(), Vec2::new(scroll[0], scroll[1])));
            }
            handle
        });
        self.materials.insert(key, made.clone());
        made
    }

    /// The image for `decoded`, made once: the library's maps are shared by
    /// every material that names the same file, and so is the upload.
    fn image(
        &mut self,
        decoded: &Arc<Decoded>,
        images: &mut Assets<Image>,
        linear: bool,
    ) -> Handle<Image> {
        let key = (Arc::as_ptr(decoded) as usize, linear);
        if let Some(cached) = self.images.get(&key) {
            return cached.clone();
        }
        let made = image(decoded, images, linear);
        self.images.insert(key, made.clone());
        made
    }

    /// What the library did, for the run's log.
    pub fn report(&self) -> String {
        self.inner.report()
    }

    /// The textures the run has decoded so far: an area decodes its props'
    /// maps as they come into view, so this grows as the player looks
    /// around.
    pub fn textures_read(&self) -> usize {
        self.inner.textures_read
    }
}

/// Decoded pixels as an image. A diffuse is sRGB; the maps a shader reads
/// as numbers (roughness, a normal) are linear. Textures repeat, because a
/// prop's coordinates tile across its surface.
fn image(decoded: &Decoded, images: &mut Assets<Image>, linear: bool) -> Handle<Image> {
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
        decoded.rgba.clone(),
        format,
        RenderAssetUsages::default(),
    );
    image.sampler = ImageSampler::Descriptor(ImageSamplerDescriptor {
        address_mode_u: ImageAddressMode::Repeat,
        address_mode_v: ImageAddressMode::Repeat,
        mag_filter: ImageFilterMode::Linear,
        min_filter: ImageFilterMode::Linear,
        mipmap_filter: ImageFilterMode::Linear,
        ..default()
    });
    images.add(image)
}

#[cfg(test)]
mod tests {
    use super::*;
    use swtor_world::materials::CharacterParams;

    #[test]
    fn normal_eyes_get_subtle_lift_and_sith_red_eyes_glow() {
        let blue = eye_emissive(Some(([103, 136, 137], [0, 0, 0])));
        assert!((blue.red - 0.08).abs() < 1e-4);
        let sith_red = eye_emissive(Some(([240, 25, 15], [0, 0, 0])));
        assert!(
            sith_red.red > 0.6,
            "saturated red eyes should glow: {sith_red:?}"
        );
        assert!(sith_red.red > sith_red.blue * 4.0);
    }

    #[test]
    fn skin_scatter_respects_flesh_brightness_and_skin_tone() {
        let params = CharacterParams {
            flesh_brightness: 0.12,
            flush_tone: [0.85, 0.35, 0.25],
            ..CharacterParams::default()
        };
        let human = skin_scatter_emissive(&params, Some([220, 175, 150]));
        let chiss = skin_scatter_emissive(&params, Some([60, 110, 190]));
        assert!(human.red > human.blue);
        assert!(
            chiss.blue > human.blue,
            "blue skin should shift scatter toward blue: chiss={chiss:?} human={human:?}"
        );
    }
}
