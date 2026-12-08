//! Area map notes (`<v><k>mapNotes</k>` XML files).
//!
//! Each area's map-note file stores a double-escaped `<v>` map of note IDs to
//! `<node><f name='...'>...</f></node>` records.

use crate::mat::{MatError, read_xml, read_xml_bytes};

/// A single map note or marker placed on an area map.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct MapNote {
    pub id: u64,
    pub position: Option<[f32; 3]>,
    pub rotation: Option<[f32; 3]>,
    pub map_tags: Vec<String>,
    pub parent_map_tag: Option<String>,
    pub template_fqn: Option<String>,
    pub show_ghosted: bool,
    pub show_offmap_arrow: bool,
    pub show_quest_breadcrumb_only: bool,
    pub do_not_breadcrumb: bool,
    pub ignore_fow: bool,
}

fn parse_vec3(s: &str) -> Option<[f32; 3]> {
    let trimmed = s.trim().trim_start_matches('(').trim_end_matches(')');
    let nums: Vec<f32> = trimmed
        .split(',')
        .filter_map(|p| p.trim().parse::<f32>().ok())
        .collect();
    match nums.as_slice() {
        [x, y, z] => Some([*x, *y, *z]),
        _ => None,
    }
}

/// Reads map notes from a `<v><k>mapNotes</k>` XML file.
pub fn read(bytes: &[u8]) -> Result<Vec<MapNote>, MatError> {
    let root = read_xml_bytes(bytes)?;
    if !root.name.eq_ignore_ascii_case("v") {
        return Err(MatError(format!(
            "`<{}>` is not a mapNotes `<v>`",
            root.name
        )));
    }
    let is_map_notes = root
        .children
        .iter()
        .any(|c| c.name == "k" && c.text.trim() == "mapNotes");
    if !is_map_notes {
        return Err(MatError("`<v>` does not contain key `mapNotes`".into()));
    }
    let Some(outer_e) = root.child("e") else {
        return Ok(Vec::new());
    };
    let inner_xml = outer_e.text.trim();
    if inner_xml.is_empty() {
        return Ok(Vec::new());
    }
    let inner = read_xml(inner_xml)?;
    let mut notes = Vec::new();
    let mut pending_id: Option<u64> = None;
    for child in &inner.children {
        if child.name == "k" {
            pending_id = child.text.trim().parse().ok();
        } else if child.name == "e"
            && let Some(id) = pending_id.take()
        {
            let node_text = child.text.trim();
            if node_text.is_empty() {
                continue;
            }
            let node = read_xml(node_text)?;
            let mut note = MapNote {
                id,
                ..Default::default()
            };
            for f in &node.children {
                if f.name != "f" {
                    continue;
                }
                let Some(fname) = f.attribute("name") else {
                    continue;
                };
                let val = f.text.trim();
                match fname {
                    "mpnPosition" => note.position = parse_vec3(val),
                    "mpnRotation" => note.rotation = parse_vec3(val),
                    "ParentMapTag" => note.parent_map_tag = Some(val.to_string()),
                    "mpnTemplateFQN" => note.template_fqn = Some(val.to_string()),
                    "ShowGhosted" => note.show_ghosted = val.eq_ignore_ascii_case("true"),
                    "ShowOffmapArrow" => note.show_offmap_arrow = val.eq_ignore_ascii_case("true"),
                    "ShowQuestBreadcrumbOnly" => {
                        note.show_quest_breadcrumb_only = val.eq_ignore_ascii_case("true")
                    }
                    "DoNotBreadcrumb" => note.do_not_breadcrumb = val.eq_ignore_ascii_case("true"),
                    "mpnIgnoreFoW" => note.ignore_fow = val.eq_ignore_ascii_case("true"),
                    "mpnMapTags" => {
                        for tag_el in &f.children {
                            if tag_el.name == "k" {
                                note.map_tags.push(tag_el.text.trim().to_string());
                            }
                        }
                    }
                    _ => {}
                }
            }
            notes.push(note);
        }
    }
    Ok(notes)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"<v><k>mapNotes</k><e>&lt;v&gt;&lt;k&gt;4611686303517404039&lt;/k&gt;&lt;e&gt;&amp;lt;node&amp;gt;&amp;lt;f name=&amp;apos;mpnPosition&amp;apos;&amp;gt;(-16.0,40.7,-9.45)&amp;lt;/f&amp;gt;&amp;lt;f name=&amp;apos;mpnRotation&amp;apos;&amp;gt;(0.0,0.0,0.0)&amp;lt;/f&amp;gt;&amp;lt;f name=&amp;apos;mpnMapTags&amp;apos;&amp;gt;&amp;lt;k&amp;gt;Prison_Hall_01&amp;lt;/k&amp;gt;&amp;lt;e&amp;gt;true&amp;lt;/e&amp;gt;&amp;lt;/f&amp;gt;&amp;lt;f name=&amp;apos;ParentMapTag&amp;apos;&amp;gt;Prison_Room_01&amp;lt;/f&amp;gt;&amp;lt;f name=&amp;apos;mpnTemplateFQN&amp;apos;&amp;gt;\server\mpn\link.mpn&amp;lt;/f&amp;gt;&amp;lt;/node&amp;gt;&lt;/e&gt;&lt;/v&gt;</e></v>"#;

    #[test]
    fn parses_double_escaped_map_notes() {
        let notes = read(SAMPLE.as_bytes()).unwrap();
        assert_eq!(notes.len(), 1);
        assert_eq!(notes[0].id, 4611686303517404039);
        assert_eq!(notes[0].position, Some([-16.0, 40.7, -9.45]));
        assert_eq!(notes[0].map_tags, vec!["Prison_Hall_01".to_string()]);
        assert_eq!(notes[0].parent_map_tag.as_deref(), Some("Prison_Room_01"));
    }
}
