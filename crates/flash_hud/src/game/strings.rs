//! Scaleform `loc:` string table translation helpers.

/// Replace every `loc:<id>[:<table>][:u]` key in `text` using `lookup`.
/// Keys that omit `:<table>` default to the `"scaleform"` string table.
pub(super) fn translate_with(
    text: &str,
    mut lookup: impl FnMut(&str, u32) -> Option<String>,
) -> Option<String> {
    if !text.contains("loc:") {
        return None;
    }
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find("loc:") {
        out.push_str(&rest[..at]);
        let tail = &rest[at + 4..];
        let digits = tail.bytes().take_while(u8::is_ascii_digit).count();
        let after = &tail[digits..];
        if digits > 0
            && let Ok(id) = tail[..digits].parse::<u32>()
        {
            let (table, consumed_table) = if let Some(after_colon) = after.strip_prefix(':') {
                let name_len = after_colon
                    .bytes()
                    .take_while(|b| b.is_ascii_alphanumeric() || *b == b'_' || *b == b'.')
                    .count();
                let candidate = &after_colon[..name_len];
                if candidate.is_empty() || candidate == "u" || candidate == "l" {
                    ("scaleform", 0)
                } else {
                    (candidate, 1 + name_len)
                }
            } else {
                ("scaleform", 0)
            };
            if let Some(found) = lookup(table, id) {
                let mut consumed = consumed_table;
                if after[consumed..].starts_with(":u") {
                    out.push_str(&found.to_uppercase());
                    consumed += 2;
                } else if after[consumed..].starts_with(":l") {
                    out.push_str(&found.to_lowercase());
                    consumed += 2;
                } else {
                    out.push_str(&found);
                }
                rest = &after[consumed..];
                continue;
            }
        }
        out.push_str("loc:");
        rest = tail;
    }
    out.push_str(rest);
    Some(out)
}
