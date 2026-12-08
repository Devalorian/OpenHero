//! A contact sheet of the interface pictures of one size (the loading
//! screens are 1600 x 692), in hash order, `cols` across, each cut down to
//! `cell` pixels wide, written as a PNG, with the hash order printed so a
//! cell can be named. For naming pictures by eye; never commit the sheet.
//!
//! cargo run --release -p cli --example loading_sheet -- <w>x<h> <out.png> [cols] [cell] [skip] [limit]

fn crc32(data: &[u8]) -> u32 {
    let mut crc = 0xffff_ffffu32;
    for &b in data {
        crc ^= u32::from(b);
        for _ in 0..8 {
            crc = if crc & 1 != 0 {
                (crc >> 1) ^ 0xedb8_8320
            } else {
                crc >> 1
            };
        }
    }
    !crc
}

fn png(path: &str, w: usize, h: usize, rgb: &[u8]) {
    let mut raw = Vec::with_capacity((w * 3 + 1) * h);
    for row in rgb.chunks(w * 3) {
        raw.push(0);
        raw.extend_from_slice(row);
    }
    let z = miniz_oxide::deflate::compress_to_vec_zlib(&raw, 6);
    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut chunk = |kind: &[u8], data: &[u8]| {
        out.extend_from_slice(&(data.len() as u32).to_be_bytes());
        let mut c = kind.to_vec();
        c.extend_from_slice(data);
        out.extend_from_slice(&c);
        out.extend_from_slice(&crc32(&c).to_be_bytes());
    };
    let mut ihdr = Vec::new();
    ihdr.extend_from_slice(&(w as u32).to_be_bytes());
    ihdr.extend_from_slice(&(h as u32).to_be_bytes());
    ihdr.extend_from_slice(&[8, 2, 0, 0, 0]);
    chunk(b"IHDR", &ihdr);
    chunk(b"IDAT", &z);
    chunk(b"IEND", &[]);
    std::fs::write(path, out).unwrap();
}

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let (tw, th) = a[0]
        .split_once('x')
        .map(|(w, h)| (w.parse::<u32>().unwrap(), h.parse::<u32>().unwrap()))
        .unwrap();
    let cols: usize = a.get(2).and_then(|v| v.parse().ok()).unwrap_or(6);
    let cell: usize = a.get(3).and_then(|v| v.parse().ok()).unwrap_or(260);
    let skip: usize = a.get(4).and_then(|v| v.parse().ok()).unwrap_or(0);
    let limit: usize = a.get(5).and_then(|v| v.parse().ok()).unwrap_or(48);
    let root = tor_vfs::Install::find().expect("no install");
    let install = tor_vfs::Install::open(&root).expect("open install");
    let mut pics: Vec<_> = swtor_world::ui::textures(&install)
        .into_iter()
        .filter(|t| t.width == tw && t.height == th)
        .collect();
    pics.sort_by_key(|t| t.hash);
    let pics: Vec<_> = pics.into_iter().skip(skip).take(limit).collect();
    let ch = cell * th as usize / tw as usize;
    let rows = pics.len().div_ceil(cols);
    let (w, h) = (cols * cell, rows * (ch + 4));
    let mut sheet = vec![0u8; w * h * 3];
    for (i, t) in pics.iter().enumerate() {
        println!("{:3} {:016x}", skip + i, t.hash);
        let Some(Ok(bytes)) = install.read_hash(t.hash) else {
            continue;
        };
        let Ok(d) = fmt_swtor::dds::read(&bytes) else {
            continue;
        };
        let (ox, oy) = ((i % cols) * cell, (i / cols) * (ch + 4));
        for y in 0..ch {
            for x in 0..cell {
                let sx = x * d.width as usize / cell;
                let sy = y * d.height as usize / ch;
                let s = (sy * d.width as usize + sx) * 4;
                let o = ((oy + y) * w + ox + x) * 3;
                sheet[o..o + 3].copy_from_slice(&d.rgba[s..s + 3]);
            }
        }
    }
    png(&a[1], w, h, &sheet);
}
