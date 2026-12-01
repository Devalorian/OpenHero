//! OpenHero change: Ruffle builds its ActionScript library ("playerglobal")
//! from the `.as` sources with an ActionScript compiler that needs Java. The
//! outputs are kept in `prebuilt/` instead, built once from the same sources at
//! the upstream commit README.md names, so OpenHero builds without Java. To
//! rebuild them, run upstream Ruffle's `core/build.rs` and copy its OUT_DIR.

use std::path::PathBuf;

fn main() {
    let out_dir = PathBuf::from(std::env::var_os("OUT_DIR").unwrap());
    let prebuilt = PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").unwrap()).join("prebuilt");
    for name in [
        "native_table.rs",
        "playerglobal_avm1.swf",
        "playerglobal_avm2.swf",
        "playerglobal_import.abc",
    ] {
        std::fs::copy(prebuilt.join(name), out_dir.join(name))
            .unwrap_or_else(|e| panic!("prebuilt/{name} could not be copied: {e}"));
        println!("cargo:rerun-if-changed=prebuilt/{name}");
    }
    println!(
        "cargo:rustc-env=RUFFLE_PLAYERGLOBAL_ABC_PATH={}/playerglobal_import.abc",
        out_dir.to_str().unwrap()
    );
}
