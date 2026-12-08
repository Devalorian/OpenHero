//! Interface control definitions (`<createControlType>`) and GUI profiles
//! (`<GUIProfile>`) from `swtor_main_gamedata_1.tor`.

use crate::mat::{Element, MatError, read_xml_bytes};

/// A parsed `<createControlType>` interface control definition.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ControlType {
    pub class: Option<String>,
    pub inherit_from: Option<String>,
    pub tree_path: Option<String>,
    pub dock_mode: Option<String>,
    pub scrollable: Option<String>,
    pub root: Element,
}

/// A parsed `<GUIProfile>` interface layout profile.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct GuiProfile {
    pub name: Option<String>,
    pub root: Element,
}

/// Reads a `<createControlType>` XML file.
pub fn read_control_type(bytes: &[u8]) -> Result<ControlType, MatError> {
    let root = read_xml_bytes(bytes)?;
    if !root.name.eq_ignore_ascii_case("createControlType") {
        return Err(MatError(format!(
            "`<{}>` is not a createControlType",
            root.name
        )));
    }
    Ok(ControlType {
        class: root.attribute("class").map(str::to_string),
        inherit_from: root.attribute("inheritFrom").map(str::to_string),
        tree_path: root.attribute("treePath").map(str::to_string),
        dock_mode: root.attribute("dockMode").map(str::to_string),
        scrollable: root.attribute("scrollable").map(str::to_string),
        root,
    })
}

/// Reads a `<GUIProfile>` XML file.
pub fn read_gui_profile(bytes: &[u8]) -> Result<GuiProfile, MatError> {
    let root = read_xml_bytes(bytes)?;
    if !root.name.eq_ignore_ascii_case("GUIProfile") {
        return Err(MatError(format!("`<{}>` is not a GUIProfile", root.name)));
    }
    Ok(GuiProfile {
        name: root.attribute("name").map(str::to_string),
        root,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_control_type_and_gui_profile() {
        let ctrl = read_control_type(
            br#"<createControlType class="myPanel" inheritFrom="_panel" treePath="CleanEngine" dockMode="FILL" />"#,
        )
        .unwrap();
        assert_eq!(ctrl.class.as_deref(), Some("myPanel"));
        assert_eq!(ctrl.inherit_from.as_deref(), Some("_panel"));

        let prof =
            read_gui_profile(br#"<GUIProfile name="Default"><window /></GUIProfile>"#).unwrap();
        assert_eq!(prof.name.as_deref(), Some("Default"));
    }
}
