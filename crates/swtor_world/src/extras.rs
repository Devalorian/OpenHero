//! Engine-level `tor_vfs::Install` loaders for the supplementary SWTOR
//! asset formats (`tex`, `palette`, `envmat`, `charspec`, `fxspec`, `fxnode`,
//! `appearance_xml`, `mapnotes`, `ui_xml`, `animsettings`, `scpt`, and `SDEF`).

use fmt_swtor::{
    animsettings::{self, AnimSettings},
    appearance_xml::{self, AppearanceXml},
    charspec::{self, CharacterSpec},
    envmat::{self, Environment},
    fxnode::{self, FxNode},
    fxspec::{self, FxSpec},
    gom::pack::{self, ScriptDef},
    mapnotes::{self, MapNote},
    palette::{self, PaletteDef},
    scpt::{self, Script},
    tex::{self, TextureObject},
    ui_xml::{self, ControlType, GuiProfile},
};
use tor_vfs::Install;

fn read_bytes<'a>(install: &'a Install, path: &str) -> Option<std::borrow::Cow<'a, [u8]>> {
    install.read(path)?.ok()
}

/// Reads a `.tex` `<TextureObject>` sampler-state file from the install.
pub fn texture_object(install: &Install, path: &str) -> Option<TextureObject> {
    tex::read(&read_bytes(install, path)?).ok()
}

/// Reads a `<Palette>` XML definition from the install.
pub fn palette_def(install: &Install, path: &str) -> Option<PaletteDef> {
    palette::read(&read_bytes(install, path)?).ok()
}

/// Reads an `.emt` `<EnvironmentMaterial>` by name or full path.
pub fn environment_material(install: &Install, name_or_path: &str) -> Option<Environment> {
    let path = if name_or_path.contains('/') {
        name_or_path.to_string()
    } else {
        envmat::path(name_or_path)
    };
    Environment::read(&read_bytes(install, &path)?).ok()
}

/// Reads a `! Character Specification for ...` file from the install.
pub fn character_spec(install: &Install, path: &str) -> Option<CharacterSpec> {
    charspec::read(&read_bytes(install, path)?).ok()
}

/// Reads a `.prt` or `.fxspec` particle specification from the install.
pub fn fx_spec(install: &Install, path: &str) -> Option<FxSpec> {
    fxspec::read(&read_bytes(install, path)?).ok()
}

/// Reads a `<nodeWClasses>` effect node definition from the install.
pub fn fx_node(install: &Install, path: &str) -> Option<FxNode> {
    fxnode::read(&read_bytes(install, path)?).ok()
}

/// Reads an `<Appearance>` ability effect script XML from the install.
pub fn appearance_script_xml(install: &Install, path: &str) -> Option<AppearanceXml> {
    appearance_xml::read(&read_bytes(install, path)?).ok()
}

/// Reads `<v><k>mapNotes</k>` map notes from the install.
pub fn map_notes(install: &Install, path: &str) -> Option<Vec<MapNote>> {
    mapnotes::read(&read_bytes(install, path)?).ok()
}

/// Reads a `<createControlType>` UI control definition from the install.
pub fn control_type(install: &Install, path: &str) -> Option<ControlType> {
    ui_xml::read_control_type(&read_bytes(install, path)?).ok()
}

/// Reads a `<GUIProfile>` UI profile from the install.
pub fn gui_profile(install: &Install, path: &str) -> Option<GuiProfile> {
    ui_xml::read_gui_profile(&read_bytes(install, path)?).ok()
}

/// Reads an animation export settings file from the install.
pub fn anim_settings(install: &Install, path: &str) -> Option<AnimSettings> {
    animsettings::read(&read_bytes(install, path)?).ok()
}

/// Reads all `SDEF` script definition records from `swtor_main_global_1.tor`.
pub fn script_defs(install: &Install) -> Vec<ScriptDef> {
    for (h, l) in install.iter() {
        let archive = install
            .archive_path(l.archive)
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or_default();
        if !archive.starts_with("swtor_main_global") {
            continue;
        }
        if let Some(Ok(head)) = install.read_hash_prefix(*h, 4)
            && head.starts_with(pack::SDEF_MAGIC)
            && let Some(Ok(bytes)) = install.read_hash(*h)
            && let Ok(defs) = pack::scripts(&bytes)
        {
            return defs;
        }
    }
    Vec::new()
}

/// Reads an `SCPT` header from raw bytes.
pub fn script_header(bytes: &[u8]) -> Option<Script<'_>> {
    scpt::read(bytes).ok()
}
