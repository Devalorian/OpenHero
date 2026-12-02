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

// Readers written: no game data needed to build or test.
pub mod aam;
pub mod acb;
pub mod amx;
pub mod appearance;
pub mod area;
pub mod clo;
pub mod cnv;
pub mod dds;
pub mod envmat;
pub mod facefx;
pub mod gfx;
pub mod gom;
pub mod gr2;
pub mod hms;
pub mod jba;
pub mod mat;
pub mod math;
pub mod mph;
pub mod qst;
pub mod stb;
pub mod stg;
pub mod wwise;
