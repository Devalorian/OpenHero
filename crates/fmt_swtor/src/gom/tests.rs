//! Made-up files in the layouts the readers expect.

use super::*;

fn pad8(v: &mut Vec<u8>) {
    while !v.len().is_multiple_of(8) {
        v.push(0);
    }
}

/// A bucket record: id, name, and fields compressed.
fn bucket_record(id: u64, name: &str, fields: &[u8]) -> Vec<u8> {
    let name_at = 24u16;
    let z = miniz_oxide::deflate::compress_to_vec_zlib(fields, 6);
    let data_at = name_at as usize + name.len() + 1;
    let mut r = vec![0u8; 24];
    r[8..16].copy_from_slice(&id.to_le_bytes());
    r[16..18].copy_from_slice(&15u16.to_le_bytes());
    r[18..20].copy_from_slice(&(data_at as u16).to_le_bytes());
    r[20..22].copy_from_slice(&name_at.to_le_bytes());
    r.extend(name.as_bytes());
    r.push(0);
    r.extend(&z);
    let len = r.len() as u32;
    r[0..4].copy_from_slice(&len.to_le_bytes());
    r
}

fn bucket(records: &[Vec<u8>]) -> Vec<u8> {
    let mut b = b"PBUK".to_vec();
    b.extend(2u16.to_le_bytes());
    b.extend(5u16.to_le_bytes());
    b.extend(12u32.to_le_bytes());
    b.extend(b"DBLB");
    b.extend(2u32.to_le_bytes());
    b.extend(0u32.to_le_bytes());
    b.extend(0u32.to_le_bytes());
    b.extend(b"DBLB");
    b.extend(2u32.to_le_bytes());
    for r in records {
        b.extend(r);
        // Aligned from where the records start (36), as in real buckets.
        while !(b.len() - bucket::RECORDS_AT).is_multiple_of(8) {
            b.push(0);
        }
    }
    b.extend(0u32.to_le_bytes());
    b
}

#[test]
fn reads_a_bucket() {
    let file = bucket(&[
        bucket_record(7, "abl.test.strike", b"field values"),
        bucket_record(8, "npc.test.dummy", b"more"),
    ]);
    let nodes = bucket::read(&file).unwrap();
    assert_eq!(nodes.len(), 2);
    assert_eq!(nodes[0].name, "abl.test.strike");
    assert_eq!(nodes[0].kind(), "abl");
    assert_eq!(nodes[0].id, 7);
    assert_eq!(nodes[0].fields().unwrap(), b"field values");
    assert_eq!(nodes[1].kind(), "npc");
}

#[test]
fn reads_a_prototype() {
    let mut f = b"PROT".to_vec();
    f.extend(2u16.to_le_bytes());
    f.extend(5u16.to_le_bytes());
    f.extend(0xE000_0001_2345_6789u64.to_le_bytes());
    let name = b"cnv.test.hello\0";
    f.extend((name.len() as u32).to_le_bytes());
    f.extend(name);
    f.extend(b"fields");
    let n = prototype::read(&f).unwrap();
    assert_eq!(
        (n.id, n.name, n.raw),
        (0xE000_0001_2345_6789, "cnv.test.hello", &b"fields"[..])
    );
}

#[test]
fn reads_schema_enums() {
    // One enum record: 30-byte head, names, then the offset table.
    let names = ["NONE", "TOP", "BOTTOM"];
    let mut r = vec![0u8; 30];
    r[16..18].copy_from_slice(&146u16.to_le_bytes());
    let mut offsets = vec![];
    for n in names {
        offsets.push(r.len() as u16);
        r.extend(n.as_bytes());
        r.push(0);
    }
    let table = r.len() as u16;
    for o in offsets {
        r.extend(o.to_le_bytes());
    }
    r[24..26].copy_from_slice(&(names.len() as u16).to_le_bytes());
    r[26..28].copy_from_slice(&table.to_le_bytes());
    r[4..12].copy_from_slice(&42u64.to_le_bytes());
    let len = r.len() as u32;
    r[0..4].copy_from_slice(&len.to_le_bytes());
    let mut file = b"DBLB".to_vec();
    file.extend(2u32.to_le_bytes());
    file.extend(&r);
    pad8(&mut file);
    file.extend(0u32.to_le_bytes());
    let recs = schema::read(&file).unwrap();
    assert_eq!(recs.len(), 1);
    assert_eq!(schema::kind(&recs[0]), schema::Kind::Enum);
    assert_eq!(schema::enum_values(&recs[0]).unwrap(), names);
}
