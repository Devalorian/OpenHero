//! Ability effect script XML files (`<Appearance>`).
//!
//! These 20,655 files are the XML representation of `epp` ability effect
//! scripts, naming caster/target animations, clip start/end times, animation
//! network inputs, FX specs, and attach bones.

use crate::mat::{MatError, read_xml_bytes};

/// A single `<AppearanceAction>` inside a `<SubAppearance>`.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct AppearanceAction {
    pub caster_anim: Option<String>,
    pub target_anim: Option<String>,
    pub caster_clip_start: Option<f32>,
    pub caster_clip_end: Option<f32>,
    pub target_clip_start: Option<f32>,
    pub target_clip_end: Option<f32>,
    pub caster_inputs: Vec<(String, String)>,
    pub target_inputs: Vec<(String, String)>,
    pub fx_spec: Option<String>,
    pub caster_bone: Option<String>,
    pub target_bone: Option<String>,
    pub dynamic_data: Option<String>,
    pub is_looping: bool,
    pub interrupting: bool,
}

/// A `<SubAppearance>` block (often specialized per body type).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct SubAppearance {
    pub comment: Option<String>,
    pub actions: Vec<AppearanceAction>,
}

/// Parsed `<Appearance>` ability effect script.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct AppearanceXml {
    pub id: Option<String>,
    pub guid: Option<u64>,
    pub asset_version: Option<u32>,
    pub sub_appearances: Vec<SubAppearance>,
}

fn parse_inputs(raw: Option<&str>) -> Vec<(String, String)> {
    let Some(raw) = raw else {
        return Vec::new();
    };
    raw.split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .filter_map(|pair| {
            pair.split_once('=')
                .map(|(k, v)| (k.trim().to_string(), v.trim().to_string()))
        })
        .collect()
}

/// Reads an `<Appearance>` XML file from UTF-8 or UTF-16LE bytes.
pub fn read(bytes: &[u8]) -> Result<AppearanceXml, MatError> {
    let root = read_xml_bytes(bytes)?;
    if !root.name.eq_ignore_ascii_case("Appearance") {
        return Err(MatError(format!(
            "`<{}>` is not an Appearance script",
            root.name
        )));
    }
    let mut app = AppearanceXml {
        id: root.attribute("Id").map(str::to_string),
        guid: root.attribute("GUID").and_then(|s| s.trim().parse().ok()),
        asset_version: root
            .attribute("assetVersion")
            .and_then(|s| s.trim().parse().ok()),
        sub_appearances: Vec::new(),
    };
    let Some(sub_list) = root.child("SubAppearanceList") else {
        return Ok(app);
    };
    for sub_el in &sub_list.children {
        if !sub_el.name.eq_ignore_ascii_case("SubAppearance") {
            continue;
        }
        let mut sub = SubAppearance {
            comment: sub_el.child_text("Comment").map(str::to_string),
            actions: Vec::new(),
        };
        if let Some(action_list) = sub_el.child("AppearanceActionList") {
            for act_el in &action_list.children {
                if !act_el.name.eq_ignore_ascii_case("AppearanceAction") {
                    continue;
                }
                sub.actions.push(AppearanceAction {
                    caster_anim: act_el.child_text("casterAnim").map(str::to_string),
                    target_anim: act_el.child_text("targetAnim").map(str::to_string),
                    caster_clip_start: act_el
                        .child_text("casterClipStart")
                        .and_then(|s| s.trim().parse().ok()),
                    caster_clip_end: act_el
                        .child_text("casterClipEnd")
                        .and_then(|s| s.trim().parse().ok()),
                    target_clip_start: act_el
                        .child_text("targetClipStart")
                        .and_then(|s| s.trim().parse().ok()),
                    target_clip_end: act_el
                        .child_text("targetClipEnd")
                        .and_then(|s| s.trim().parse().ok()),
                    caster_inputs: parse_inputs(act_el.child_text("casterInputs")),
                    target_inputs: parse_inputs(act_el.child_text("targetInputs")),
                    fx_spec: act_el.child_text("fxSpecString").map(str::to_string),
                    caster_bone: act_el.child_text("casterBone").map(str::to_string),
                    target_bone: act_el.child_text("targetBone").map(str::to_string),
                    dynamic_data: act_el.child_text("dynamicData").map(str::to_string),
                    is_looping: act_el
                        .child_text("isLoopingStr")
                        .is_some_and(|s| s.eq_ignore_ascii_case("true")),
                    interrupting: act_el
                        .child_text("interrupting")
                        .is_some_and(|s| s.eq_ignore_ascii_case("true")),
                });
            }
        }
        app.sub_appearances.push(sub);
    }
    Ok(app)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "\
<Appearance Id=\"epp.agent.acid_blade.cast_instant\" GUID=\"2739673738772480\" assetVersion=\"2\">
  <SubAppearanceList>
    <SubAppearance>
      <AppearanceActionList>
        <AppearanceAction>
          <casterAnim>cb_absorption_field</casterAnim>
          <casterClipStart>0.3</casterClipStart>
          <casterClipEnd>0.34</casterClipEnd>
          <casterInputs>SniperMode=on</casterInputs>
          <fxSpecString>abilities/spy/sp_poisonblade_01</fxSpecString>
          <casterBone>LeftWrist</casterBone>
        </AppearanceAction>
      </AppearanceActionList>
    </SubAppearance>
  </SubAppearanceList>
</Appearance>";

    #[test]
    fn parses_appearance_xml() {
        let a = read(SAMPLE.as_bytes()).unwrap();
        assert_eq!(a.id.as_deref(), Some("epp.agent.acid_blade.cast_instant"));
        assert_eq!(a.guid, Some(2739673738772480));
        let act = &a.sub_appearances[0].actions[0];
        assert_eq!(act.caster_anim.as_deref(), Some("cb_absorption_field"));
        assert_eq!(act.caster_clip_start, Some(0.3));
        assert_eq!(
            act.caster_inputs,
            vec![("SniperMode".to_string(), "on".to_string())]
        );
        assert_eq!(act.caster_bone.as_deref(), Some("LeftWrist"));
    }
}
