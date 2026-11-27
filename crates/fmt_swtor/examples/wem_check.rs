//! Converts every `.wem` inside the voice banks (`.acb`) given on the
//! command line to Ogg Vorbis, in memory, and reports how many convert and
//! validate: `wem_check bank.acb...`. Numbers only; nothing is written.
fn main() {
    let (mut ok, mut failed, mut ogg_bytes, mut wem_bytes) = (0, 0, 0usize, 0usize);
    let mut first_error = None;
    for path in std::env::args().skip(1) {
        let Ok(bytes) = std::fs::read(&path) else {
            continue;
        };
        let Ok(sounds) = fmt_swtor::acb::read(&bytes) else {
            continue;
        };
        for s in sounds {
            wem_bytes += s.bytes.len();
            match fmt_swtor::wwise::to_ogg(s.bytes) {
                Ok(ogg) => {
                    ok += 1;
                    ogg_bytes += ogg.len();
                }
                Err(e) => {
                    failed += 1;
                    first_error.get_or_insert(e);
                }
            }
        }
    }
    println!(
        "{ok} sounds converted and validated, {failed} failed; {wem_bytes} bytes in, {ogg_bytes} out"
    );
    if let Some(e) = first_error {
        println!("first failure: {e}");
    }
}
