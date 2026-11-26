//! SWTOR's formats, parsed from bytes (no files, no rendering), as kjk's
//! `fmt_odyssey` does for KOTOR. Each module is a slot for a reader that
//! already exists in the SWTOR-into-KJK work (slices 1-4, on the owner's
//! computer): move it here, dropping its conversion to KOTOR formats.
//!
//! | module | format | becomes |
//! |---|---|---|
//! | `stb` | string tables | text by id |
//! | `gom` | GOM nodes and prototypes (`npc.*`, `cnv.*`, `stg.*`, `spn.*`) | typed records |
//! | `cnv` | conversations, with camera and actor-mark actions | dialogue graph |
//! | `stg` | stages: camera marks (pos, rot, fov, framed actors), actor marks | scene setups |
//! | `gr2` | Granny models, skeletons, animations | engine-neutral mesh/skeleton/clip |
//! | `mat` | XML materials | shader + texture bindings |
//! | `area` | area and room `.dat`, terrain | placed rooms and objects |
//! | `wem` | Wwise audio | PCM |

pub mod stb {}
pub mod gom {}
pub mod cnv {}
pub mod stg {}
pub mod gr2 {}
pub mod mat {}
pub mod area {}
pub mod wem {}
