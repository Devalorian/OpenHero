//! Which of the format readers takes each family of files in the install.
//!
//! Scratch tool for an unknown-formats audit. Modes, all sampled and
//! bounded so a run stays cheap:
//!
//! - `readers`: group every entry by its first four bytes, sample a few
//!   from each group, and report which readers accept them.
//! - `dds`: the pixel formats over a stride of the install's textures.
//! - `spec`: the text of the "Character Specification" files, which name
//!   their own skeleton, tallied by skeleton.
//! - `scpt`: the first bytes of the SCPT family, to look for a layout.
//! - `riff`: the format tags and rates of the RIFF streams.

use std::collections::BTreeMap;

use tor_vfs::Install;

const SAMPLE: usize = 6;
const STRIDE: usize = 40;
const MAX_BYTES: usize = 16 * 1024 * 1024;

fn label(p: &[u8]) -> String {
    if p.len() >= 4 && p[..4].iter().all(|b| b.is_ascii_graphic()) {
        String::from_utf8_lossy(&p[..4]).into_owned()
    } else {
        p.iter().take(4).map(|b| format!("{b:02x}")).collect()
    }
}

/// Every reader, as a name and a test.
fn verdicts(b: &[u8]) -> Vec<&'static str> {
    let mut got = vec![];
    if fmt_swtor::dds::read(b).is_ok() {
        got.push("dds");
    }
    if fmt_swtor::gr2::read(b).is_ok() {
        got.push("gr2");
    }
    if fmt_swtor::jba::read(b).is_ok() {
        got.push("jba");
    }
    if fmt_swtor::stb::read(b).is_ok() {
        got.push("stb");
    }
    if fmt_swtor::hms::read(b).is_ok() {
        got.push("hms");
    }
    if fmt_swtor::clo::read(b).is_ok() {
        got.push("clo");
    }
    if fmt_swtor::acb::read(b).is_ok() {
        got.push("acb");
    }
    if fmt_swtor::wwise::read_bank(b).is_ok() {
        got.push("wwise-bank");
    }
    if fmt_swtor::wwise::read_wem(b).is_ok() {
        got.push("wwise-wem");
    }
    if fmt_swtor::gfx::read(b).is_ok() {
        got.push("gfx");
    }
    if fmt_swtor::scpt::read(b).is_ok() {
        got.push("scpt");
    }
    if fmt_swtor::gom::pack::objects(b).is_ok() {
        got.push("gom-pinf");
    }
    if fmt_swtor::gom::pack::buckets(b).is_ok() {
        got.push("gom-pbck");
    }
    if fmt_swtor::gom::pack::scripts(b).is_ok() {
        got.push("gom-sdef");
    }
    if fmt_swtor::gom::schema::read(b).is_ok() {
        got.push("gom-schema");
    }
    if fmt_swtor::amx::clips(b).is_ok() {
        got.push("amx");
    }
    if fmt_swtor::mph::read(b).is_ok() {
        got.push("mph");
    }
    if fmt_swtor::gom::bucket::read(b).is_ok() {
        got.push("gom-bucket");
    }
    if fmt_swtor::gom::prototype::read(b).is_ok() {
        got.push("gom-prototype");
    }
    if fmt_swtor::area::read_area(b).is_ok() {
        got.push("area");
    }
    if fmt_swtor::area::read_room(b).is_ok() {
        got.push("room");
    }
    if fmt_swtor::facefx::read_actor(b).is_ok() {
        got.push("facex-actor");
    }
    if fmt_swtor::facefx::read_anim_set(b).is_ok() {
        got.push("facex-set");
    }
    if fmt_swtor::aam::is_action_table(b) {
        got.push("aam");
    }
    if fmt_swtor::charspec::read(b).is_ok() {
        got.push("charspec");
    }
    if fmt_swtor::fxspec::read(b).is_ok() {
        got.push("fxspec");
    }
    if fmt_swtor::animsettings::read(b).is_ok() {
        got.push("animsettings");
    }
    if b.starts_with(b"\xff\xfe<\0") || b.starts_with(b"<\0") {
        got.push("text-utf16");
        if fmt_swtor::envmat::Environment::read(b).is_ok() {
            got.push("envmat");
        }
        if fmt_swtor::fxnode::read(b).is_ok() {
            got.push("fxnode");
        }
        if fmt_swtor::appearance_xml::read(b).is_ok() {
            got.push("appearance-xml");
        }
        if fmt_swtor::tex::read(b).is_ok() {
            got.push("tex");
        }
        if fmt_swtor::palette::read(b).is_ok() {
            got.push("palette");
        }
        if fmt_swtor::mapnotes::read(b).is_ok() {
            got.push("mapnotes");
        }
        if fmt_swtor::ui_xml::read_control_type(b).is_ok() {
            got.push("ui-control");
        }
        if fmt_swtor::ui_xml::read_gui_profile(b).is_ok() {
            got.push("ui-profile");
        }
    } else if (b.starts_with(b"\xef\xbb\xbf") || b.starts_with(b"<"))
        && std::str::from_utf8(b).is_ok()
    {
        got.push("text-utf8");
        if let Ok(text) = std::str::from_utf8(b)
            && fmt_swtor::mat::read_xml(text).is_ok()
        {
            got.push("mat");
        }
        if fmt_swtor::tex::read(b).is_ok() {
            got.push("tex");
        }
        if fmt_swtor::palette::read(b).is_ok() {
            got.push("palette");
        }
        if fmt_swtor::envmat::Environment::read(b).is_ok() {
            got.push("envmat");
        }
        if fmt_swtor::mapnotes::read(b).is_ok() {
            got.push("mapnotes");
        }
        if fmt_swtor::ui_xml::read_control_type(b).is_ok() {
            got.push("ui-control");
        }
        if fmt_swtor::ui_xml::read_gui_profile(b).is_ok() {
            got.push("ui-profile");
        }
    }
    got
}

/// The entries whose first four bytes are `label`.
fn family(
    i: &Install,
    located: &std::collections::HashMap<u64, tor_vfs::Located>,
    order: &[u64],
    want: &str,
    sample: usize,
) -> Vec<(u64, u32)> {
    let mut got = vec![];
    for h in order {
        let Some(l) = located.get(h) else { continue };
        let Some(Ok(p)) = i.read_hash_prefix(*h, 4) else {
            continue;
        };
        if label(&p) != want {
            continue;
        }
        got.push((*h, l.entry.size));
    }
    if got.len() <= sample {
        return got;
    }
    let step = got.len() / sample;
    got.into_iter().step_by(step.max(1)).take(sample).collect()
}

fn main() {
    let root = Install::find().unwrap_or_else(|| {
        eprintln!("no game install found; set OPENHERO_GAME_DIR");
        std::process::exit(1);
    });
    let i = Install::open(&root).unwrap_or_else(|e| {
        eprintln!("{}: {e}", root.display());
        std::process::exit(1);
    });
    let mode = std::env::args().nth(1).unwrap_or_else(|| "readers".into());
    let order = i.sweep_order();
    let located: std::collections::HashMap<u64, tor_vfs::Located> =
        i.iter().map(|(h, l)| (*h, l.clone())).collect();

    match mode.as_str() {
        "dds" => {
            let mut formats: BTreeMap<String, (usize, u64)> = BTreeMap::new();
            let (mut seen, mut bad) = (0usize, 0usize);
            for h in order.iter().step_by(STRIDE) {
                let Some(l) = located.get(h) else { continue };
                let Some(Ok(p)) = i.read_hash_prefix(*h, 148) else {
                    continue;
                };
                if !p.starts_with(b"DDS ") {
                    continue;
                }
                seen += 1;
                let name = fmt_swtor::dds::format(&p).unwrap_or_else(|e| format!("unread: {e}"));
                let e = formats.entry(name.clone()).or_default();
                e.0 += 1;
                e.1 += u64::from(l.entry.size);
                // Decode the whole file, so a format the header names but
                // the reader cannot take is caught.
                if l.entry.size as usize <= 8 * 1024 * 1024
                    && let Some(Ok(b)) = i.read_hash(*h)
                    && fmt_swtor::dds::read(&b).is_err()
                    && fmt_swtor::dds::read_volume(&b).is_err()
                {
                    bad += 1;
                    if bad < 15 {
                        println!("  does not decode: {} in {name}", b.len());
                    }
                }
            }
            println!("{seen} textures sampled (every {STRIDE}th entry)");
            for (f, (n, bytes)) in &formats {
                println!("{n:>8}  {bytes:>12}  {f}");
            }
            println!("{bad} sampled textures this reader does not decode");
        }
        "spec" => {
            let mut skeletons: BTreeMap<String, usize> = BTreeMap::new();
            let mut heads: BTreeMap<String, usize> = BTreeMap::new();
            let mut keys: BTreeMap<String, usize> = BTreeMap::new();
            let sample = family(&i, &located, &order, "210d0a21", 400);
            for (h, _) in &sample {
                let Some(Ok(b)) = i.read_hash(*h) else {
                    continue;
                };
                let Ok(text) = std::str::from_utf8(&b) else {
                    continue;
                };
                for line in text.lines() {
                    let line = line.trim();
                    if let Some(v) = line.strip_prefix("Skeleton=") {
                        let v = v.trim_end_matches(".gr2").to_string();
                        *skeletons.entry(v).or_default() += 1;
                    }
                    if let Some(v) = line.split_once('=').map(|(k, _)| k) {
                        *keys.entry(v.to_string()).or_default() += 1;
                    }
                }
                if let Some(first) = text.lines().next() {
                    *heads.entry(first.trim().to_string()).or_default() += 1;
                }
            }
            println!("{} files sampled", sample.len());
            println!("first lines:");
            for (k, n) in &heads {
                println!("  {n:>4}  {k}");
            }
            println!("fields seen:");
            for (k, n) in &keys {
                println!("  {n:>4}  {k}");
            }
            println!("skeletons named: {}", skeletons.len());
            for (k, n) in skeletons.iter().take(40) {
                println!("  {n:>4}  {k}");
            }
            if let Some((h, _)) = sample.first()
                && let Some(Ok(b)) = i.read_hash(*h)
            {
                println!("\none file in full:\n{}", String::from_utf8_lossy(&b));
            }
        }
        "scpt" => {
            let sample = family(&i, &located, &order, "SCPT", 12);
            for (h, size) in &sample {
                let Some(Ok(b)) = i.read_hash(*h) else {
                    continue;
                };
                let head: Vec<String> = b[..0x28.min(b.len())]
                    .chunks(4)
                    .map(|c| format!("{:08x}", u32::from_le_bytes([c[0], c[1], c[2], c[3]])))
                    .collect();
                println!("{h:016x} {size:>8} B  {}", head.join(" "));
            }
        }
        "riff" => {
            let sample = family(&i, &located, &order, "RIFF", 40);
            for (h, size) in &sample {
                let Some(Ok(b)) = i.read_hash(*h) else {
                    continue;
                };
                let riff_size = u32::from_le_bytes([b[4], b[5], b[6], b[7]]);
                let tag = u16::from_le_bytes([b[20], b[21]]);
                let channels = u16::from_le_bytes([b[22], b[23]]);
                let rate = u32::from_le_bytes([b[24], b[25], b[26], b[27]]);
                let bits = u16::from_le_bytes([b[34], b[35]]);
                let mut chunks = vec![];
                let mut at = 12;
                while at + 8 <= b.len() && chunks.len() < 8 {
                    let id = String::from_utf8_lossy(&b[at..at + 4]).into_owned();
                    let n = u32::from_le_bytes([b[at + 4], b[at + 5], b[at + 6], b[at + 7]]);
                    chunks.push(format!("{id}:{n}"));
                    at += 8 + n as usize;
                }
                println!(
                    "{h:016x} {size:>8} B riff {riff_size} fmt {tag} {channels}ch {rate}Hz {bits}bit chunks {}",
                    chunks.join(",")
                );
            }
        }
        _ => {
            let mut groups: BTreeMap<String, (usize, Vec<u64>)> = BTreeMap::new();
            for h in &order {
                let Some(Ok(p)) = i.read_hash_prefix(*h, 4) else {
                    continue;
                };
                let e = groups.entry(label(&p)).or_default();
                e.0 += 1;
                if e.1.len() < 256 {
                    e.1.push(*h);
                }
            }
            let (mut covered, mut uncovered) = (0usize, 0usize);
            let mut lines: Vec<(usize, String)> = vec![];
            for (label, (count, samples)) in &groups {
                let step = samples.len().div_ceil(SAMPLE).max(1);
                let mut tally: BTreeMap<String, usize> = BTreeMap::new();
                let mut tried = 0usize;
                for h in samples.iter().step_by(step).take(SAMPLE) {
                    let Some(l) = located.get(h) else { continue };
                    if l.entry.size as usize > MAX_BYTES {
                        continue;
                    }
                    let Some(Ok(b)) = i.read_hash(*h) else {
                        continue;
                    };
                    tried += 1;
                    let got = verdicts(&b);
                    let key = if got.is_empty() {
                        "none".to_string()
                    } else {
                        got.join("+")
                    };
                    *tally.entry(key).or_default() += 1;
                }
                if tally.contains_key("none") {
                    uncovered += count;
                } else {
                    covered += count;
                }
                let verdicts: Vec<String> = tally
                    .iter()
                    .map(|(k, n)| format!("{k} {n}/{tried}"))
                    .collect();
                lines.push((
                    *count,
                    format!("{label}  count {count}: {}", verdicts.join(", ")),
                ));
            }
            lines.sort_by_key(|(n, _)| std::cmp::Reverse(*n));
            for (_, line) in lines {
                println!("{line}");
            }
            println!("\ncovered by some reader: {covered}; no reader on any sample: {uncovered}");
        }
    }
}
