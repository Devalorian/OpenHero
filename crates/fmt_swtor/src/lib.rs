//! SWTOR's formats, parsed from bytes (no files, no rendering), as kjk's
//! `fmt_odyssey` does for KOTOR. Each module is one format, read into plain
//! data here rather than converted to KOTOR's; no game data is needed to
//! build or test it, since every reader's tests build their own bytes.
//!
//! | module | format | becomes |
//! |---|---|---|
//! | `stb` | string tables | text by id |
//! | `gom` | GOM nodes and prototypes (`npc.*`, `cnv.*`, `stg.*`, `spn.*`) | typed records |
//! | `cnv` | conversations, with camera and actor-mark actions | dialogue graph |
//! | `stg` | stages: camera marks (pos, rot, fov, framed actors), actor marks | scene setups (marks' places as a vector or three floats) |
//! | `gr2` | Granny models, skeletons, animations | engine-neutral mesh/skeleton/clip |
//! | `mat` | XML materials | shader + texture bindings |
//! | `appearance` | `npp.` appearance specs, `art/dynamic` indexes | slots, meshes, materials |
//! | `dds` | DDS textures (DXT1, DXT5, 32-bit) | RGBA pixels |
//! | `area` | area and room `.dat` | placed rooms and objects |
//! | `hms` | terrain tiles, an instance's `.hms` blob | height grid and triangles |
//! | `acb` | per-conversation voice containers (`bnk2/*.acb`) | named `.wem` slices |
//! | `wwise` | Wwise containers (`.bnk`, `.wem`) | audio streams |
//! | `jba` | skeletal animations | bone tracks |
//! | `facefx` | FaceFX lip sync and face graphs | face bone poses, wrinkle weights |
//! | `clo` | cloth files (`OLCB`): the particle bones a hair or skirt moves on | rest places, parents, strands |
//! | `gfx` | Scaleform movies (`CFX`): the interface's widgets | movie names, stage, the pictures each draws |
//! | `swf` | plain SWF tags, written: a menu, or an element added to one of the game's movies | a movie the game never had |
//! | `charspec` | character specifications (`! Character Specification for ...`) | model, anim library, cue list, speeds |
//! | `fxspec` | particle and FX specifications (`.prt`, `.fxspec`) | dotted properties, nested specs |
//! | `animsettings` | animation export settings (`[SETTINGS]`) | skeleton and part macros |
//! | `tex` | texture sampler state (`<TextureObject>`) | wrap/clamp, filters, LOD bias, alpha |
//! | `palette` | dye and palette definitions (`<Palette>`) | hue, saturation, brightness, specular |
//! | `envmat` | environment blend materials (`<EnvironmentMaterial>`) | blend maps, crevice flag, blend params |
//! | `fxnode` | effect node definitions (`<nodeWClasses>`) | classes, resources, attach bones |
//! | `appearance_xml` | ability effect scripts XML (`<Appearance>`) | caster/target anims, clip bounds, FX |
//! | `mapnotes` | area map notes (`<v><k>mapNotes</k>`) | positions, rotations, map tags |
//! | `ui_xml` | UI control types and GUI profiles | control inheritance and layouts |
//! | `scpt` | compiled HeroScript headers (`SCPT`) | script id, encryption flag, payload |

// Readers written: no game data needed to build or test.
pub mod aam;
pub mod acb;
pub mod amx;
pub mod animsettings;
pub mod appearance;
pub mod appearance_xml;
pub mod area;
pub mod body_bounds;
pub mod charspec;
pub mod clo;
pub mod cnv;
pub mod dds;
pub mod envmat;
pub mod facefx;
pub mod fxnode;
pub mod fxlightning;
pub mod fxparam;
pub mod fxparticle;
pub mod fxspec;
pub mod gfx;
pub mod gom;
pub mod gr2;
pub mod hms;
pub mod jba;
pub mod mapnotes;
pub mod mat;
pub mod math;
pub mod mph;
pub mod palette;
pub mod qst;
pub mod scpt;
pub mod stb;
pub mod stg;
pub mod swf;
pub mod tex;
pub mod ui_xml;
pub mod wtr;
pub mod wwise;
