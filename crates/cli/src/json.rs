//! Just enough JSON to print a report a script can read: no dependency, no
//! pretty printing, every string escaped, and only ASCII in the output.

use std::collections::BTreeSet;

/// `s` as a JSON string.
pub fn str(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// A JSON array of strings, in order.
pub fn list(items: &BTreeSet<String>) -> String {
    let parts: Vec<String> = items.iter().map(|i| str(i)).collect();
    format!("[{}]", parts.join(","))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strings_are_escaped() {
        assert_eq!(str("plain"), r#""plain""#);
        assert_eq!(str(r"a\b"), r#""a\\b""#);
        assert_eq!(str("say \"hi\""), r#""say \"hi\"""#);
        assert_eq!(str("line\nbreak"), r#""line\nbreak""#);
        assert_eq!(str("\u{1}"), r#""\u0001""#);
    }

    #[test]
    fn a_set_is_an_array_in_order() {
        let set = BTreeSet::from(["b".to_string(), "a".to_string()]);
        assert_eq!(list(&set), r#"["a","b"]"#);
        assert_eq!(list(&BTreeSet::new()), "[]");
    }
}
