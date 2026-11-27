//! Lists an `.acb` file's voice lines and each `.wem`'s format:
//! `cargo run -p fmt_swtor --example acb_probe -- file.acb`.
//! (Extract one first with `tor extract`; never commit game files.)
fn main() {
    let path = std::env::args().nth(1).expect("an .acb file");
    let file = std::fs::read(&path).expect("readable");
    let sounds = fmt_swtor::acb::read(&file).expect("an .acb");
    for s in &sounds {
        match fmt_swtor::wwise::read_wem(s.bytes) {
            Ok(w) => println!("{:<60} {:>8} bytes  {:?}", s.name, s.bytes.len(), w),
            Err(e) => println!("{:<60} {:>8} bytes  not read: {e}", s.name, s.bytes.len()),
        }
    }
    println!("{} sounds", sounds.len());
}
