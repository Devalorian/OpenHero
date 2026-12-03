//! Effect node definitions (`<nodeWClasses>` UTF-16LE XML).
//!
//! Each file holds a class list and marshalled node data (`<f name='...'>`
//! or nested elements) describing emitters, lights, sounds, models, and
//! attach bones for ability and world visual effects.

use std::collections::BTreeMap;

use crate::mat::{Element, MatError, read_xml_bytes};

/// A parsed `<nodeWClasses>` effect specification.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct FxNode {
    pub name: Option<String>,
    pub classes: Vec<String>,
    pub fields: BTreeMap<String, String>,
    pub resource_names: Vec<String>,
    pub attach_bones: Vec<String>,
}

fn collect_fields(el: &Element, out: &mut FxNode) {
    if el.name == "f"
        && let Some(name) = el.attribute("name")
    {
        let val = el.text.trim();
        out.fields.insert(name.to_string(), val.to_string());
        if name.eq_ignore_ascii_case("_fxResourceName") && !val.is_empty() {
            out.resource_names.push(val.to_string());
        } else if name.eq_ignore_ascii_case("_fxAttachBone") && !val.is_empty() {
            out.attach_bones.push(val.to_string());
        } else if name.eq_ignore_ascii_case("_fxName") && out.name.is_none() && !val.is_empty() {
            out.name = Some(val.to_string());
        }
    } else if el.name.starts_with('_') && !el.text.trim().is_empty() && el.children.is_empty() {
        let val = el.text.trim();
        out.fields.insert(el.name.clone(), val.to_string());
        if el.name.eq_ignore_ascii_case("_fxResourceName") {
            out.resource_names.push(val.to_string());
        } else if el.name.eq_ignore_ascii_case("_fxAttachBone") {
            out.attach_bones.push(val.to_string());
        } else if el.name.eq_ignore_ascii_case("_fxName") && out.name.is_none() {
            out.name = Some(val.to_string());
        }
    }
    for child in &el.children {
        collect_fields(child, out);
    }
}

/// Reads a `<nodeWClasses>` XML file from UTF-8 or UTF-16LE bytes.
pub fn read(bytes: &[u8]) -> Result<FxNode, MatError> {
    let root = read_xml_bytes(bytes)?;
    if !root.name.eq_ignore_ascii_case("nodeWClasses") {
        return Err(MatError(format!(
            "`<{}>` is not a nodeWClasses effect definition",
            root.name
        )));
    }
    let mut node = FxNode::default();
    for child in &root.children {
        if child.name.eq_ignore_ascii_case("classes")
            || child.name.eq_ignore_ascii_case("classList")
        {
            for c in &child.children {
                let text = c.text.trim();
                if !text.is_empty() {
                    node.classes.push(text.to_string());
                }
            }
        }
    }
    collect_fields(&root, &mut node);
    Ok(node)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "\
<nodeWClasses>
  <classList><c>FxSpec</c></classList>
  <marshalData>
    <f name='_fxName'>sp_poisonblade_01</f>
    <f name='_fxResourceName'>fx_poison_blade.prt</f>
    <f name='_fxAttachBone'>LeftWrist</f>
  </marshalData>
</nodeWClasses>";

    #[test]
    fn parses_node_w_classes() {
        let n = read(SAMPLE.as_bytes()).unwrap();
        assert_eq!(n.classes, vec!["FxSpec".to_string()]);
        assert_eq!(n.name.as_deref(), Some("sp_poisonblade_01"));
        assert_eq!(n.resource_names, vec!["fx_poison_blade.prt".to_string()]);
        assert_eq!(n.attach_bones, vec!["LeftWrist".to_string()]);
    }
}
