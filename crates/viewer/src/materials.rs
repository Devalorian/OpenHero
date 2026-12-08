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
use swtor_world::sampler::{Address, Filter, Mip, SamplerSpec};

/// Character shader parameters recorded per `StandardMaterial` so the
/// viewer's material plugins can upgrade `SkinB`, `HairC`, and `Eye` meshes.
#[derive(Debug, Clone)]
pub enum CharacterShader {
    Skin {
        flush_tone: Vec3,
        flesh_brightness: f32,
        age_map: Option<Handle<Image>>,
        wrinkle_map: Option<Handle<Image>>,
        wrinkle_mask: Option<Handle<Image>>,
        wrinkle_intensity: f32,
        wrinkle_mult1: [f32; 4],
        wrinkle_mult2: [f32; 4],
    },
    Hair {
        rim_width: f32,
        rim_strength: f32,
        direction_map: Option<Handle<Image>>,
    },
    Eye,
    Garment,
}

/// Computes the blended flush tone for a `SkinB` material from its `.mat`
/// `FlushTone` and the character's skin colour.
fn skin_flush_tint(
    params: &swtor_world::materials::CharacterParams,
    skin_rgb: Option<[u8; 3]>,
) -> Vec3 {
    let [fr, fg, fb] = params.flush_tone;
    if let Some([sr, sg, sb]) = skin_rgb {
        let lr = (sr as f32 / 255.0).powf(2.2);
        let lg = (sg as f32 / 255.0).powf(2.2);
        let lb = (sb as f32 / 255.0).powf(2.2);
        Vec3::new(
            fr * 0.65 + lr * 0.35,
            fg * 0.65 + lg * 0.35,
            fb * 0.65 + lb * 0.35,
        )
    } else {
        Vec3::new(fr, fg, fb)
    }
}

/// Computes the subsurface scatter emission for a `SkinB` material from its
/// `.mat` parameters (`FleshBrightness` and `FlushTone`) and the character's
/// skin colour. Blending `FlushTone` with the character's own skin tone keeps
/// human and Sith Pureblood faces warm in blue room lighting without tinting
/// blue- or green-skinned species orange.
#[cfg_attr(not(test), allow(dead_code))]
fn skin_scatter_emissive(
    params: &swtor_world::materials::CharacterParams,
    skin_rgb: Option<[u8; 3]>,
) -> LinearRgba {
    let strength = params.flesh_brightness.clamp(0.03, 0.25);
    let tint = skin_flush_tint(params, skin_rgb);
    LinearRgba::new(tint.x * strength, tint.y * strength, tint.z * strength, 1.0)
}

/// 1x and 2x image handles for a character material so conversations can swap
/// to 2x upscaled textures and restore 1x when the conversation ends.
#[derive(Clone)]
pub struct UpscalePair {
    pub base_1x: Option<Handle<Image>>,
    pub base_2x: Option<Handle<Image>>,
    pub normal_1x: Option<Handle<Image>>,
    pub normal_2x: Option<Handle<Image>>,
}

/// Animation parameters for an `AnimatedUV` material ticked each frame.
#[derive(Debug, Clone)]
pub struct AnimatedMaterial {
    pub handle: Handle<StandardMaterial>,
    pub scroll: Vec2,
    pub rotation_speed: f32,
    pub pivot: Vec2,
    pub scale: Vec2,
}

/// A prop material's maps decoded into a library of their own, for a
/// [`Library`] to absorb: the slow half of [`Library::named`], with no Bevy
/// assets, so it runs on a worker and the frame only makes the handles.
pub fn decode_named_maps(install: &Install, name: &str) -> swtor_world::materials::Library {
    let mut library = swtor_world::materials::Library::with_budget(TEXEL_BUDGET);
    library.set_prefer_gpu_textures(true);
    let (name, _) = swtor_world::areas::split_tint(name);
    if let Some(path) = fmt_swtor::mat::install_path(name) {
        library.capped_maps_dyed(
            install,
            &path,
            PROP_MAX_SIDE,
            swtor_world::materials::Maps::All,
            None,
        );
    }
    library
}

/// The handles one run has made: each material and each image once, by the
/// file and cap it came from.
pub struct Library {
    inner: swtor_world::materials::Library,
    materials: HashMap<String, Option<Handle<StandardMaterial>>>,
    character_shaders: HashMap<AssetId<StandardMaterial>, CharacterShader>,
    vegetation_materials: std::collections::HashSet<AssetId<StandardMaterial>>,
    glass_materials: std::collections::HashSet<AssetId<StandardMaterial>>,
    ice_materials: std::collections::HashSet<AssetId<StandardMaterial>>,
    skydome_materials: std::collections::HashSet<AssetId<StandardMaterial>>,
    images: HashMap<(usize, bool), Handle<Image>>,
    gpu_images: HashMap<(usize, bool), Handle<Image>>,
    /// A head's normal map with a face's scar worked in, by the normal map
    /// and the scar's path: many NPCs share a head and a scar and differ
    /// only in skin colour, and the blend cost ~80 ms a head.
    scarred: HashMap<(usize, String), Handle<Image>>,
    /// Skins painted on a worker ([`prepare_skin`]), by material key, used
    /// once when the material is built.
    prepared: HashMap<String, PreparedSkin>,
    /// Images a worker built for maps this library absorbed
    /// ([`prebuild_images`]), by the same key as `images`, added when a
    /// material first asks for them.
    prebuilt: HashMap<(usize, bool), Image>,
    /// Materials with `AnimatedUV` scroll or rotation speeds, updated each frame.
    pub animated: Vec<AnimatedMaterial>,
    /// Track 1x image handles for `HEAD_MAX_SIDE` character materials so
    /// conversations and the character creator can lazily upscale them 2x on demand.
    pub track_upscale: bool,
    /// Pairs of 1x and (lazily populated) 2x image handles for character materials.
    pub upscale_pairs: Vec<UpscalePair>,
}

impl Default for Library {
    fn default() -> Self {
        let mut inner = swtor_world::materials::Library::default();
        inner.set_prefer_gpu_textures(true);
        Library {
            inner,
            materials: HashMap::new(),
            character_shaders: HashMap::new(),
            vegetation_materials: std::collections::HashSet::new(),
            glass_materials: std::collections::HashSet::new(),
            ice_materials: std::collections::HashSet::new(),
            skydome_materials: std::collections::HashSet::new(),
            images: HashMap::new(),
            gpu_images: HashMap::new(),
            scarred: HashMap::new(),
            prepared: HashMap::new(),
            prebuilt: HashMap::new(),
            animated: Vec::new(),
            track_upscale: false,
            upscale_pairs: Vec::new(),
        }
    }
}

/// What a record paints on a material beyond its own maps: the garment's
/// dye, the skin colour on a part the game paints with it, and the face
/// layers over a head.
#[derive(Debug, Clone, Copy)]
pub struct Dress<'a> {
    pub dye: Option<Dye>,
    pub skin: Option<[u8; 3]>,
    pub hair: Option<[u8; 3]>,
    pub face: Option<&'a FaceLayers>,
    /// When true (for the `hair` slot, which holds both hair/horns and
    /// headbands/masks), skin tinting and shading only apply if the material
    /// itself uses the `SkinB` shader.
    pub skin_by_shader: bool,
}

impl Library {
    /// A library that may decode `budget` texels, apart from any other
    /// library's. The area's NPCs get one of their own, so that the props,
    /// which are decoded first, cannot use up the textures their faces need.
    pub fn with_budget(budget: usize) -> Self {
        let mut inner = swtor_world::materials::Library::with_budget(budget);
        inner.set_prefer_gpu_textures(true);
        Library {
            inner,
            ..Library::default()
        }
    }

    /// The material a model names, at a prop's cap. A name carrying its
    /// placement's colour ([`swtor_world::areas::tinted_material`]) is a
    /// layered effect drawn in that colour: a material of its own.
    pub fn named(
        &mut self,
        install: &Install,
        name: &str,
        materials: &mut Assets<StandardMaterial>,
        images: &mut Assets<Image>,
    ) -> Option<Handle<StandardMaterial>> {
        let (base_name, tint) = swtor_world::areas::split_tint(name);
        let path = fmt_swtor::mat::install_path(base_name)?;
        let base = self.capped(install, &path, PROP_MAX_SIDE, materials, images)?;
        let Some(tint) = tint else {
            return Some(base);
        };
        if let Some(Some(made)) = self.materials.get(name) {
            return Some(made.clone());
        }
        let Some(mut layered) = crate::animated_uv::layered(base.id()) else {
            return Some(base);
        };
        let own = materials.get(base.id())?.clone();
        let handle = materials.add(own);
        layered.ext.uniform.flat = Vec4::from_array(tint);
        crate::animated_uv::register(handle.id(), layered);
        self.materials
            .insert(name.to_string(), Some(handle.clone()));
        Some(handle)
    }

    /// The extension that draws a layered `AnimatedUV` effect. Its layers
    /// are read as stored, not decoded from sRGB, because the layered blend
    /// works on the raw values (layer 1 is centred on a mid grey).
    fn layered_ext(
        &mut self,
        layers: &swtor_world::materials::Layers,
        images: &mut Assets<Image>,
    ) -> crate::animated_uv::AnimatedUvExt {
        let p = &layers.params;
        let v = |a: [f32; 4]| Vec4::from_array(a);
        crate::animated_uv::AnimatedUvExt {
            uniform: crate::animated_uv::AnimatedUvUniform {
                tint0: v(p.tints[0]),
                tint1: v(p.tints[1]),
                tint2: v(p.tints[2]),
                hue0: v(p.hues[0]),
                hue1: v(p.hues[1]),
                flat: Vec4::ONE,
                scroll01: Vec4::new(
                    p.scrolls[0][0],
                    p.scrolls[0][1],
                    p.scrolls[1][0],
                    p.scrolls[1][1],
                ),
                scroll2: Vec4::new(
                    p.scrolls[2][0],
                    p.scrolls[2][1],
                    if layers.fresnel.is_some() { 1.0 } else { 0.0 },
                    0.0,
                ),
                bloom: Vec4::new(p.bloom[0], p.bloom[1], 0.0, 0.0),
            },
            layer1: layers
                .layer1
                .as_ref()
                .map(|d| self.image(d, images, true, None)),
            layer2: layers
                .layer2
                .as_ref()
                .map(|d| self.image(d, images, true, None)),
            fresnel: layers
                .fresnel
                .as_ref()
                .map(|d| self.image(d, images, true, None)),
        }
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
        dress: Dress<'_>,
        materials: &mut Assets<StandardMaterial>,
        images: &mut Assets<Image>,
    ) -> Option<Handle<StandardMaterial>> {
        self.capped_dressed(install, path, HEAD_MAX_SIDE, dress, materials, images)
    }

    /// Keeps skins a worker painted ([`prepare_skin`]) for the materials
    /// that will ask for them.
    pub fn add_prepared(&mut self, skins: Vec<PreparedSkin>) {
        for skin in skins {
            self.prepared.insert(skin.key.clone(), skin);
        }
    }

    fn capped(
        &mut self,
        install: &Install,
        path: &str,
        max_side: u32,
        materials: &mut Assets<StandardMaterial>,
        images: &mut Assets<Image>,
    ) -> Option<Handle<StandardMaterial>> {
        self.capped_dressed(
            install,
            path,
            max_side,
            Dress {
                dye: None,
                skin: None,
                hair: None,
                face: None,
                skin_by_shader: false,
            },
            materials,
            images,
        )
    }

    fn capped_dressed(
        &mut self,
        install: &Install,
        path: &str,
        max_side: u32,
        dress: Dress<'_>,
        materials: &mut Assets<StandardMaterial>,
        images: &mut Assets<Image>,
    ) -> Option<Handle<StandardMaterial>> {
        let Dress {
            dye,
            skin,
            hair,
            face,
            skin_by_shader,
        } = dress;
        let face = face.filter(|face| !face.is_empty());
        let track = self.track_upscale && max_side == HEAD_MAX_SIDE;
        let key = material_key(path, max_side, &dress);
        if let Some(cached) = self.materials.get(&key) {
            return cached.clone();
        }
        let mut prepared = self.prepared.remove(&key);
        // `OPENHERO_LOOK_TIMING=1` says how much of a material's cost is the
        // shared crate's decode and recolour, and how much is the images and
        // handles made here.
        let shared_at = std::time::Instant::now();
        let resolved = self.inner.capped_maps_dyed(
            install,
            path,
            max_side,
            swtor_world::materials::Maps::All,
            dye,
        );
        let shared_ms = shared_at.elapsed().as_secs_f64() * 1000.0;
        let viewer_at = std::time::Instant::now();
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
                    swtor_world::materials::Alpha::Multiply => AlphaMode::Multiply,
                },
                double_sided: resolved.two_sided,
                unlit: resolved.unlit,
                fog_enabled: !resolved.skydome,
                ..default()
            };
            let is_hair = resolved.shader == swtor_world::materials::ShaderKind::Hair;
            let is_skin = resolved.shader == swtor_world::materials::ShaderKind::Skin;
            let is_eye = resolved.shader == swtor_world::materials::ShaderKind::Eye;
            let use_skin = resolved.takes_skin
                && (is_skin || (!skin_by_shader && skin.is_some() && !is_hair && !is_eye));
            let mut pair = UpscalePair {
                base_1x: None,
                base_2x: None,
                normal_1x: None,
                normal_2x: None,
            };
            if let Some(gpu) = &resolved.diffuse_gpu {
                let handle = self.gpu_image(gpu, images, false, resolved.sampler);
                out.base_color_texture = Some(handle);
            } else if let Some(diffuse) = &resolved.diffuse {
                let handle = if is_hair {
                    match hair {
                        Some(colour) => {
                            let tinted = swtor_world::materials::tinted_hair(diffuse, colour);
                            into_image(tinted, images, false, resolved.sampler)
                        }
                        None => self.image(diffuse, images, false, resolved.sampler),
                    }
                } else if use_skin {
                    match skin {
                        // A head's colour map is painted in one neutral tone and
                        // the game paints the character's skin over it.
                        Some(_) if prepared.as_ref().is_some_and(|p| p.base.is_some()) => {
                            let base = prepared.as_mut().and_then(|p| p.base.take()).unwrap();
                            add_image(base, images, resolved.sampler)
                        }
                        Some(colour) => {
                            let timing = std::env::var_os("OPENHERO_LOOK_TIMING").is_some();
                            let t0 = std::time::Instant::now();
                            let mut tinted = swtor_world::materials::tinted_skin(diffuse, colour);
                            let t_tint = t0.elapsed();
                            // A face's complexion, scar and makeup are painted
                            // over its skin: eyebrows, blush, eyeshadow, lips and
                            // the shading in a scar's grooves.
                            if let Some(face) = face {
                                let mut layer = |path: &Option<String>| {
                                    path.as_deref()
                                        .and_then(|path| self.inner.texture(install, path, max_side))
                                };
                                let t1 = std::time::Instant::now();
                                let complexion = layer(&face.complexion);
                                let scar = layer(&face.scar);
                                let facepaint = layer(&face.facepaint);
                                let t_layers = t1.elapsed();
                                let t2 = std::time::Instant::now();
                                tinted = swtor_world::materials::painted_face(
                                    &tinted,
                                    complexion.as_deref(),
                                    scar.as_deref(),
                                    facepaint.as_deref(),
                                );
                                if timing {
                                    eprintln!(
                                        "head timing: {}x{} tint {:.0} ms, layers {:.0} ms, paint {:.0} ms",
                                        tinted.width, tinted.height,
                                        t_tint.as_secs_f64() * 1000.0,
                                        t_layers.as_secs_f64() * 1000.0,
                                        t2.elapsed().as_secs_f64() * 1000.0
                                    );
                                }
                            }
                            let t3 = std::time::Instant::now();
                            let handle = into_image(tinted, images, false, resolved.sampler);
                            if timing {
                                eprintln!("head timing: image {:.0} ms", t3.elapsed().as_secs_f64() * 1000.0);
                            }
                            // `SkinPlugin` / `skin.wgsl` applies wrapped subsurface scattering
                            // instead of a flat emissive lift so shadow contrast stays intact.
                            handle
                        }
                        None => self.image(diffuse, images, false, resolved.sampler),
                    }
                } else {
                    self.image(diffuse, images, false, resolved.sampler)
                };
                pair.base_1x = Some(handle.clone());
                out.base_color_texture = Some(handle);
            }
            if out.base_color_texture.is_none() {
                out.base_color = Color::srgb(0.7, 0.7, 0.72);
            }
            if is_hair {
                // `HairC` carries `RimWidth` and `RimStrength` for its strand
                // sheen. Clearcoat brightens the grazing edges of a lock
                // without needing vertex tangents.
                let rim = resolved.character.rim_strength.clamp(0.25, 1.5);
                out.clearcoat = (0.35 * rim).clamp(0.2, 0.55);
                out.clearcoat_perceptual_roughness = 0.5;
                out.reflectance = 0.35;
                out.double_sided = true;
            } else if use_skin {
                // Real skin has a lower dielectric F0 than plastic (~0.028)
                // and a soft oil sheen that catches highlights on the nose
                // bridge, cheekbones, brow ridges and lips.
                out.reflectance = 0.42;
                out.clearcoat = 0.22;
                out.clearcoat_perceptual_roughness = 0.34;
            } else if is_eye {
                // Eyeballs are dielectric, never metallic; `UsesReflection` on
                // an `Eye` `.mat` is for corneal reflection, not metal, and
                // setting `metallic = 1.0` turns the white sclera black.
                // A tight clearcoat over a low-roughness dielectric surface
                // produces crisp corneal catchlights without washing out the
                // iris. A gentle emissive lift from the eye's own texture
                // keeps the sclera clean in shadow without glowing in dark rooms.
                out.alpha_mode = AlphaMode::Opaque;
                out.metallic = 0.0;
                out.perceptual_roughness = 0.08;
                out.reflectance = 0.75;
                out.clearcoat = 0.85;
                out.clearcoat_perceptual_roughness = 0.04;
                if let Some(tex) = out.base_color_texture.clone() {
                    out.emissive = LinearRgba::rgb(0.14, 0.14, 0.14);
                    out.emissive_texture = Some(tex);
                }
            }
            if !is_eye && let Some(roughness) = &resolved.roughness {
                out.metallic_roughness_texture = Some(self.image(roughness, images, true, None));
            }
            if !is_eye && !is_hair && !use_skin && resolved.metallic {
                if resolved.reflection_blur > 0.01 {
                    let floor = (resolved.reflection_blur * 0.25).clamp(0.0, 0.85);
                    out.perceptual_roughness = out.perceptual_roughness.max(floor);
                }
                if (resolved.reflection_spec - 1.0).abs() > 0.01 {
                    out.reflectance = (out.reflectance * resolved.reflection_spec).clamp(0.1, 1.0);
                }
            }
            if let Some(normal) = &resolved.normal {
                // A scar's bumps are added to a face's own normal map.
                let scar_path = face
                    .filter(|_| skin.is_some() && !is_hair && !is_eye)
                    .and_then(|face| face.scar.as_deref());
                let n1 = match scar_path {
                    Some(path) => {
                        let key = (Arc::as_ptr(normal) as usize, path.to_ascii_lowercase());
                        match self.scarred.get(&key) {
                            Some(cached) => cached.clone(),
                            None if prepared.as_ref().is_some_and(|p| p.scarred.is_some()) => {
                                let scarred = prepared.as_mut().and_then(|p| p.scarred.take()).unwrap();
                                let handle = add_image(scarred, images, None);
                                self.scarred.insert(key, handle.clone());
                                handle
                            }
                            None => {
                                let n_at = std::time::Instant::now();
                                let handle = match self.inner.texture(install, path, max_side) {
                                    Some(scar) => into_image(
                                        swtor_world::materials::scarred_normal(normal, &scar),
                                        images,
                                        true,
                                        None,
                                    ),
                                    None => self.image(normal, images, true, None),
                                };
                                if std::env::var_os("OPENHERO_LOOK_TIMING").is_some() {
                                    eprintln!(
                                        "head timing: scar {}x{} {:.0} ms",
                                        normal.width,
                                        normal.height,
                                        n_at.elapsed().as_secs_f64() * 1000.0
                                    );
                                }
                                self.scarred.insert(key, handle.clone());
                                handle
                            }
                        }
                    }
                    None => self.image(normal, images, true, None),
                };
                pair.normal_1x = Some(n1.clone());
                out.normal_map_texture = Some(n1);
            }
            if track && (pair.base_1x.is_some() || pair.normal_1x.is_some()) {
                self.upscale_pairs.push(pair);
            }
            if let Some(emissive_gpu) = &resolved.emissive_gpu {
                out.emissive = LinearRgba::rgb(3.2, 3.2, 3.2);
                out.emissive_exposure_weight = 0.0;
                out.emissive_texture = Some(self.gpu_image(emissive_gpu, images, false, None));
            } else if let Some(emissive) = &resolved.emissive {
                // Emissive strips, ceiling light panels and consoles glow into
                // the HDR bloom pass regardless of camera exposure.
                out.emissive = LinearRgba::rgb(3.2, 3.2, 3.2);
                out.emissive_exposure_weight = 0.0;
                out.emissive_texture = Some(self.image(emissive, images, false, None));
            }
            if let Some(scale) = resolved.uv_scale {
                out.uv_transform = bevy::math::Affine2::from_scale(Vec2::new(scale[0], scale[1]));
            }
            // `OPENHERO_MAT_DEBUG=<part of a path>`: what a material became.
            if let Ok(want) = std::env::var("OPENHERO_MAT_DEBUG")
                && path.to_ascii_lowercase().contains(&want.to_ascii_lowercase())
            {
                eprintln!(
                    "material {path}: shader {:?}, alpha {:?} (resolved {:?}), double-sided {}, cull {:?}, base texture {}, base colour {:?}, uv {:?}, unlit {}",
                    resolved.shader,
                    out.alpha_mode,
                    resolved.alpha,
                    out.double_sided,
                    out.cull_mode,
                    out.base_color_texture.is_some(),
                    out.base_color,
                    resolved.uv_scale,
                    out.unlit
                );
                if let Some(d) = &resolved.diffuse {
                    let n = (d.rgba.len() / 4).max(1);
                    let solid = d.rgba.as_chunks::<4>().0.iter().filter(|p| p[3] >= 128).count();
                    eprintln!("  diffuse {}x{}, {:.0}% of texels at or above alpha 0.5", d.width, d.height, 100.0 * solid as f64 / n as f64);
                }
            }
            let handle = materials.add(out);
            if let Some(layers) = &resolved.layers {
                let ext = self.layered_ext(layers, images);
                crate::animated_uv::register(handle.id(), crate::animated_uv::Layered { ext });
            }
            if is_eye {
                self.character_shaders
                    .insert(handle.id(), CharacterShader::Eye);
            } else if is_hair {
                let direction_map = resolved
                    .direction
                    .as_ref()
                    .map(|dir| self.image(dir, images, true, None));
                self.character_shaders.insert(
                    handle.id(),
                    CharacterShader::Hair {
                        rim_width: resolved.character.rim_width,
                        rim_strength: resolved.character.rim_strength,
                        direction_map,
                    },
                );
            } else if use_skin {
                let age_map = resolved
                    .age_map
                    .as_ref()
                    .map(|m| self.image(m, images, true, None));
                let wrinkle_map = resolved
                    .wrinkle_map
                    .as_ref()
                    .map(|m| self.image(m, images, true, None));
                let wrinkle_mask = resolved
                    .wrinkle_mask
                    .as_ref()
                    .map(|m| self.image(m, images, true, None));
                self.character_shaders.insert(
                    handle.id(),
                    CharacterShader::Skin {
                        flush_tone: skin_flush_tint(&resolved.character, skin),
                        flesh_brightness: resolved.character.flesh_brightness,
                        age_map,
                        wrinkle_map,
                        wrinkle_mask,
                        wrinkle_intensity: resolved.wrinkle_intensity,
                        wrinkle_mult1: resolved.wrinkle_mult1,
                        wrinkle_mult2: resolved.wrinkle_mult2,
                    },
                );
            } else if resolved.shader == swtor_world::materials::ShaderKind::Vegetation {
                self.vegetation_materials.insert(handle.id());
            } else if resolved.shader == swtor_world::materials::ShaderKind::Glass {
                self.glass_materials.insert(handle.id());
            } else if resolved.shader == swtor_world::materials::ShaderKind::Ice {
                self.ice_materials.insert(handle.id());
            } else if resolved.shader == swtor_world::materials::ShaderKind::Skydome
                || resolved.skydome
            {
                self.skydome_materials.insert(handle.id());
            } else if max_side == HEAD_MAX_SIDE {
                self.character_shaders
                    .insert(handle.id(), CharacterShader::Garment);
            }
            if resolved.uv_scroll.is_some() || resolved.uv_rotation.is_some() {
                let scroll = resolved
                    .uv_scroll
                    .map(|s| Vec2::new(s[0], s[1]))
                    .unwrap_or(Vec2::ZERO);
                let (rotation_speed, pivot) = resolved
                    .uv_rotation
                    .map(|(r, p)| (r, Vec2::new(p[0], p[1])))
                    .unwrap_or((0.0, Vec2::splat(0.5)));
                let scale = resolved
                    .uv_scale
                    .map(|s| Vec2::new(s[0], s[1]))
                    .unwrap_or(Vec2::ONE);
                self.animated.push(AnimatedMaterial {
                    handle: handle.clone(),
                    scroll,
                    rotation_speed,
                    pivot,
                    scale,
                });
            }
            handle
        });
        if std::env::var("OPENHERO_LOOK_TIMING").is_ok() {
            eprintln!(
                "material timing {}: shared {shared_ms:.0} ms, viewer {:.0} ms",
                path.rsplit('/').next().unwrap_or(path),
                viewer_at.elapsed().as_secs_f64() * 1000.0
            );
        }
        self.materials.insert(key, made.clone());
        made
    }

    /// Uploads a GPU-compressed (`BC1`/`BC3`/`BC5`) mip chain once per texture,
    /// bypassing CPU decompression and releasing CPU bytes after upload.
    fn gpu_image(
        &mut self,
        tex: &Arc<fmt_swtor::dds::GpuTexture>,
        images: &mut Assets<Image>,
        linear: bool,
        sampler: Option<SamplerSpec>,
    ) -> Handle<Image> {
        let key = (Arc::as_ptr(tex) as usize, linear);
        if let Some(cached) = self.gpu_images.get(&key) {
            return cached.clone();
        }
        let built = crate::dds::compressed_image(tex, linear);
        let made = add_image(built, images, sampler);
        self.gpu_images.insert(key, made.clone());
        made
    }

    /// The image for `decoded`, made once: the library's maps are shared by
    /// every material that names the same file, and so is the upload.
    fn image(
        &mut self,
        decoded: &Arc<Decoded>,
        images: &mut Assets<Image>,
        linear: bool,
        sampler: Option<SamplerSpec>,
    ) -> Handle<Image> {
        let key = (Arc::as_ptr(decoded) as usize, linear);
        if let Some(cached) = self.images.get(&key) {
            return cached.clone();
        }
        if let Some(built) = self.prebuilt.remove(&key) {
            let made = add_image(built, images, sampler);
            self.images.insert(key, made.clone());
            return made;
        }
        let at = std::time::Instant::now();
        // World/prop textures do not need a permanent CPU pixel copy after GPU
        // upload; character textures tracked for 2x conversation upscaling keep
        // CPU data so `upscale_image_2x` can read them.
        let usages = if self.track_upscale {
            RenderAssetUsages::default()
        } else {
            RenderAssetUsages::RENDER_WORLD
        };
        let made = add_image(
            build_image_with_usages(decoded, linear, usages),
            images,
            sampler,
        );
        if std::env::var_os("OPENHERO_LOOK_TIMING").is_some() {
            eprintln!(
                "image built here: {}x{} linear {linear}, {:.0} ms",
                decoded.width,
                decoded.height,
                at.elapsed().as_secs_f64() * 1000.0
            );
        }
        self.images.insert(key, made.clone());
        made
    }

    /// What character shader, if any, was built for `material`.
    pub fn character_shader(&self, material: &Handle<StandardMaterial>) -> Option<CharacterShader> {
        self.character_shaders.get(&material.id()).cloned()
    }

    /// Whether `material` was built from a `Vegetation` or `Grass` `.mat`.
    pub fn is_vegetation(&self, material: &Handle<StandardMaterial>) -> bool {
        self.vegetation_materials.contains(&material.id())
    }

    /// Whether `material` was built from a `Glass` `.mat`.
    pub fn is_glass(&self, material: &Handle<StandardMaterial>) -> bool {
        self.glass_materials.contains(&material.id())
    }

    /// Whether `material` was built from an `Ice` `.mat`.
    pub fn is_ice(&self, material: &Handle<StandardMaterial>) -> bool {
        self.ice_materials.contains(&material.id())
    }

    /// Whether `material` was built from a `Skydome` `.mat`.
    pub fn is_skydome(&self, material: &Handle<StandardMaterial>) -> bool {
        self.skydome_materials.contains(&material.id())
    }

    /// Takes every material and texture a library on another thread resolved,
    /// so a look's maps that were decoded in the background are not decoded
    /// again here.
    pub fn absorb(&mut self, other: &mut swtor_world::materials::Library) {
        self.inner.absorb(other);
    }

    /// [`Library::absorb`] for each of a worker's libraries, keeping the
    /// images it built ([`prebuild_images`]) for the maps this library takes
    /// from them; images for maps it already had are dropped.
    pub fn absorb_with_images(
        &mut self,
        others: Vec<swtor_world::materials::Library>,
        built: Vec<((usize, bool), Image)>,
    ) {
        let mut built: HashMap<(usize, bool), Image> = built.into_iter().collect();
        for mut other in others {
            let kept: Vec<(usize, bool)> = self
                .inner
                .new_maps(&other)
                .iter()
                .map(|(map, linear)| (Arc::as_ptr(map) as usize, *linear))
                .collect();
            self.inner.absorb(&mut other);
            for key in kept {
                if let Some(image) = built.remove(&key)
                    && !self.images.contains_key(&key)
                {
                    self.prebuilt.insert(key, image);
                }
            }
        }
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

/// Upscales a 2D RGBA8 Bevy [`Image`] 2x on the CPU using Hybrid 2x xBRZ,
/// preserving its `TextureFormat` and sampler. Returns `None` if the image
/// has no CPU pixel data or is already at or above `UPSCALE_MAX_SIDE`.
pub fn upscale_image_2x(src: &Image) -> Option<Image> {
    let w = src.width();
    let h = src.height();
    if w >= swtor_world::materials::UPSCALE_MAX_SIDE
        || h >= swtor_world::materials::UPSCALE_MAX_SIDE
    {
        return None;
    }
    let data = src.data.as_ref()?;
    let decoded = Decoded {
        width: w,
        height: h,
        rgba: data.clone(),
    };
    let up = swtor_world::materials::upscale_2x_deposterize(&decoded);
    if up.width == w && up.height == h {
        return None;
    }
    let mut out = Image::new(
        Extent3d {
            width: up.width,
            height: up.height,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        up.rgba,
        src.texture_descriptor.format,
        RenderAssetUsages::default(),
    );
    out.sampler = src.sampler.clone();
    Some(out)
}

/// Decoded pixels as an image. A diffuse is sRGB; the maps a shader reads
/// as numbers (roughness, a normal) are linear. Textures repeat, because a
/// prop's coordinates tile across its surface.
/// The key a dressed material is kept under.
fn material_key(path: &str, max_side: u32, dress: &Dress<'_>) -> String {
    let Dress {
        dye,
        skin,
        hair,
        face,
        skin_by_shader,
    } = *dress;
    let face = face.filter(|face| !face.is_empty());
    format!(
        "{max_side}:{}:{dye:?}:{skin:?}:{hair:?}:{face:?}:{skin_by_shader}",
        path.to_ascii_lowercase()
    )
}

/// A head's skin painted, and its normal map scarred, ahead of the material
/// that wears them: the per-NPC texture work [`Library::at_dressed`] would
/// otherwise do on the main thread (~35 ms a 1024 x 1024 head).
pub struct PreparedSkin {
    key: String,
    base: Option<Image>,
    scarred: Option<Image>,
}

/// What [`Library::at_dressed`] paints for `path` in `dress`, done with a
/// worker's own library: `None` when the material wears no skin.
pub fn prepare_skin(
    inner: &mut swtor_world::materials::Library,
    install: &Install,
    path: &str,
    dress: Dress<'_>,
) -> Option<PreparedSkin> {
    let max_side = HEAD_MAX_SIDE;
    let face = dress.face.filter(|face| !face.is_empty());
    let colour = dress.skin?;
    let resolved = inner.capped_maps_dyed(
        install,
        path,
        max_side,
        swtor_world::materials::Maps::All,
        dress.dye,
    )?;
    let is_hair = resolved.shader == swtor_world::materials::ShaderKind::Hair;
    let is_skin = resolved.shader == swtor_world::materials::ShaderKind::Skin;
    let is_eye = resolved.shader == swtor_world::materials::ShaderKind::Eye;
    let use_skin =
        resolved.takes_skin && (is_skin || (!dress.skin_by_shader && !is_hair && !is_eye));
    if !use_skin {
        return None;
    }
    let base = resolved.diffuse.as_ref().map(|diffuse| {
        let tinted = swtor_world::materials::tinted_skin(diffuse, colour);
        match face {
            Some(face) => {
                let mut layer = |p: &Option<String>| {
                    p.as_deref()
                        .and_then(|p| inner.texture(install, p, max_side))
                };
                let complexion = layer(&face.complexion);
                let scar = layer(&face.scar);
                let facepaint = layer(&face.facepaint);
                swtor_world::materials::painted_face(
                    &tinted,
                    complexion.as_deref(),
                    scar.as_deref(),
                    facepaint.as_deref(),
                )
            }
            None => tinted,
        }
    });
    let scarred = match (&resolved.normal, face.and_then(|f| f.scar.as_deref())) {
        (Some(normal), Some(scar)) if !is_hair && !is_eye => inner
            .texture(install, scar, max_side)
            .map(|scar| swtor_world::materials::scarred_normal(normal, &scar)),
        _ => None,
    };
    Some(PreparedSkin {
        key: material_key(path, max_side, &dress),
        base: base.map(|d| build_image(&d, false)),
        scarred: scarred.map(|d| build_image(&d, true)),
    })
}

/// The sampler a texture's `.tex` names, in Bevy's terms. A texture with no
/// `.tex` beside it repeats and filters linearly on both axes, which is what
/// every texture did before.
fn sampler_descriptor(spec: Option<SamplerSpec>) -> ImageSamplerDescriptor {
    let spec = spec.unwrap_or_default();
    let address = |address: Address| match address {
        Address::Repeat => ImageAddressMode::Repeat,
        Address::Clamp => ImageAddressMode::ClampToEdge,
        Address::Mirror => ImageAddressMode::MirrorRepeat,
    };
    let filter = |filter: Filter| match filter {
        Filter::Nearest => ImageFilterMode::Nearest,
        Filter::Linear => ImageFilterMode::Linear,
    };
    let mipmap_filter = match spec.mip {
        Mip::None | Mip::Nearest => ImageFilterMode::Nearest,
        Mip::Linear => ImageFilterMode::Linear,
    };
    let all_linear =
        spec.mag == Filter::Linear && spec.min == Filter::Linear && spec.mip == Mip::Linear;
    ImageSamplerDescriptor {
        address_mode_u: address(spec.u),
        address_mode_v: address(spec.v),
        address_mode_w: address(spec.w),
        mag_filter: filter(spec.mag),
        min_filter: filter(spec.min),
        mipmap_filter,
        // A file that names no mips samples the top level alone.
        lod_max_clamp: if spec.mip == Mip::None { 0.0 } else { 32.0 },
        // Surfaces seen at a slant (leaf cards, floors, walls) keep their
        // detail instead of taking a blurred level. Only allowed when every
        // filter is linear.
        anisotropy_clamp: if all_linear { 16 } else { 1 },
        ..default()
    }
}

fn into_image(
    decoded: Decoded,
    images: &mut Assets<Image>,
    linear: bool,
    sampler: Option<SamplerSpec>,
) -> Handle<Image> {
    add_image(build_image(&decoded, linear), images, sampler)
}

/// The images for `maps` (each with whether it holds numbers), built on the
/// calling thread, by the key [`Library`] keeps images under: a worker's
/// share of an NPC's texture work, so the main thread only adds them.
pub fn prebuild_images(maps: &[(Arc<Decoded>, bool)]) -> Vec<((usize, bool), Image)> {
    maps.iter()
        .map(|(map, linear)| {
            (
                (Arc::as_ptr(map) as usize, *linear),
                build_image(map, *linear),
            )
        })
        .collect()
}

/// `image` with its sampler, added to the image assets.
fn add_image(
    mut image: Image,
    images: &mut Assets<Image>,
    sampler: Option<SamplerSpec>,
) -> Handle<Image> {
    image.sampler = ImageSampler::Descriptor(sampler_descriptor(sampler));
    images.add(image)
}

/// A texture's image with its full mip chain, without a sampler.
fn build_image(decoded: &Decoded, linear: bool) -> Image {
    build_image_with_usages(decoded, linear, RenderAssetUsages::default())
}

fn build_image_with_usages(decoded: &Decoded, linear: bool, usages: RenderAssetUsages) -> Image {
    let format = if linear {
        TextureFormat::Rgba8Unorm
    } else {
        TextureFormat::Rgba8UnormSrgb
    };
    // A full mip chain (`crate::mips`): the decoder keeps the top level
    // only. A colour texture that looks like a cut-out keeps its coverage.
    let keep = !linear && crate::mips::is_cutout(&decoded.rgba);
    let (data, levels) = crate::mips::chain(decoded.width, decoded.height, &decoded.rgba, keep);
    let mut image = Image::new(
        Extent3d {
            width: decoded.width,
            height: decoded.height,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        data,
        format,
        usages,
    );
    image.texture_descriptor.mip_level_count = levels;
    image
}

#[cfg(test)]
mod tests {
    use super::*;
    use swtor_world::materials::CharacterParams;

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
