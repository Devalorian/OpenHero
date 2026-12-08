//! Save SWTOR interface movies from the install as plain SWF files, so a
//! disassembler or a Flash tool can read them.
//!
//! usage: flash_hud_dump <out folder> <movie name>...
//!
//! A movie name is the archive name without its extension, such as `ui_hud`
//! or `bwaui_portrait`. The install is $OPENHERO_GAME_DIR or the usual Steam
//! folder.

use flash_hud::game::GameData;

fn main() -> Result<(), String> {
    let mut args = std::env::args().skip(1);
    let out = std::path::PathBuf::from(
        args.next()
            .ok_or("usage: flash_hud_dump <out folder> <movie>...")?,
    );
    let names: Vec<String> = args.collect();
    if names.is_empty() {
        return Err("name at least one movie".into());
    }
    let root = tor_vfs::Install::find().ok_or("no SWTOR install found")?;
    let install = tor_vfs::Install::open(&root).map_err(|e| e.to_string())?;
    let game = GameData::new(install);
    std::fs::create_dir_all(&out).map_err(|e| e.to_string())?;
    for name in names {
        match game.movie(&name) {
            Some(swf) => {
                let path = out.join(format!("{name}.swf"));
                std::fs::write(&path, swf.as_slice()).map_err(|e| e.to_string())?;
                println!("{}: {} bytes", path.display(), swf.len());
            }
            None => println!("{name}: not in the install"),
        }
    }
    Ok(())
}
