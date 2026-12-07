//! What an ability plays on the bodies involved, read from the install.
//!
//! The chain has three links, and each one is the game's own data:
//!
//! 1. The ability record names its effect scripts (`epp.…`,
//!    [`fmt_swtor::gom::epp::ability_scripts`]).
//! 2. Each script asks the caster to play an action, and asks the target to
//!    play a reaction on one of the script's triggers
//!    ([`fmt_swtor::gom::epp`]).
//! 3. The body type's action table turns each action name into a clip and
//!    its flags ([`fmt_swtor::aam`]). Humanoids share one table,
//!    [`HUMANOID_ACTIONS`].
//!
//! An action whose table entry names a network state but no clip is
//! reported with its state, because the networks are not read yet.

use fmt_swtor::aam::{self, Action, ActionTable};
use fmt_swtor::gom::epp::{self, Who};

use crate::catalog::PrototypeCatalog;

/// The action table every humanoid body type uses. Each body type's
/// character spec names it (`AnimMetadataFqn=anim\humanoid\am_humanoid.xml`).
pub const HUMANOID_ACTIONS: &str = "/resources/anim/humanoid/am_humanoid.xml";

/// Reads an action table from the install.
pub fn table(install: &tor_vfs::Install, path: &str) -> Result<ActionTable, String> {
    let bytes = match install.read(path) {
        Some(Ok(bytes)) => bytes,
        Some(Err(e)) => return Err(format!("{path}: {e}")),
        None => return Err(format!("{path}: not in the install")),
    };
    aam::read(&bytes).map_err(|e| format!("{path}: {e}"))
}

/// Reads and merges the action tables named by a body type's character
/// specification (`AnimMetadataFqn`), falling back to [`HUMANOID_ACTIONS`]
/// when the spec is missing or names no readable action table.
pub fn table_for_body(install: &tor_vfs::Install, body_type: &str) -> Result<ActionTable, String> {
    let paths = crate::clips::character_spec(install, body_type)
        .map(|s| s.anim_metadata_paths())
        .unwrap_or_default();
    let mut merged: Option<ActionTable> = None;
    for path in &paths {
        if let Ok(next) = table(install, path) {
            match &mut merged {
                None => merged = Some(next),
                Some(base) => merge_tables(base, next),
            }
        }
    }
    match merged {
        Some(t) => Ok(t),
        None => table(install, HUMANOID_ACTIONS),
    }
}

fn merge_tables(base: &mut ActionTable, extra: ActionTable) {
    base.actions.extend(extra.actions);
    for evt in extra.events {
        if !base.events.iter().any(|e| e.id == evt.id) {
            base.events.push(evt);
        }
    }
    for net in extra.networks {
        if !base.networks.contains(&net) {
            base.networks.push(net);
        }
    }
}

/// One action an ability's script plays, joined to the table.
#[derive(Debug, Clone, PartialEq)]
pub struct Played {
    /// The action's name, as the script writes it.
    pub action: String,
    pub who: Who,
    /// True for an overlay reaction such as damage.
    pub overlay: bool,
    /// The script trigger that starts it, or `None` at the start.
    pub trigger: Option<u32>,
    /// The table's entry, when the table has one.
    pub entry: Option<Action>,
}

impl Played {
    /// The clip the action plays, when the table names one.
    pub fn clip(&self) -> Option<&str> {
        self.entry.as_ref().and_then(|e| e.clip.as_deref())
    }
}

/// One script and what it plays.
#[derive(Debug, Clone, PartialEq)]
pub struct ScriptPlays {
    pub script: String,
    /// What went wrong reading the script, if anything.
    pub error: Option<String>,
    pub played: Vec<Played>,
    /// The effects it starts: particles, and sounds named by Wwise event.
    pub effects: Vec<epp::PlayFx>,
    /// Per-step conditions (`effAppearanceConditions`), keyed by 1-based step.
    pub step_conditions: Vec<(usize, Vec<epp::StepCondition>)>,
    /// Explicit `StopFX` commands referencing a handle name.
    pub stop_effects: Vec<epp::StopFx>,
    /// `SetHitNote` commands that fire animation/hit notes mid-script.
    pub hit_notes: Vec<epp::HitNote>,
    /// `CameraShake` commands from the script.
    pub camera_shakes: Vec<epp::CameraShake>,
    /// Weapon draw/stow/toggle commands from the script.
    pub weapon_events: Vec<epp::WeaponEvent>,
    /// Combat grunt and bark voice cues from the script.
    pub voice_cues: Vec<epp::VoiceCue>,
    /// Weighted random rolls (`ROLL`) from the script.
    pub rolls: Vec<epp::RollCmd>,
    /// Steps guaranteed to fire if their trigger never arrives (`TRIGGERS_GUARANTEED`).
    pub guaranteed_steps: Vec<usize>,
}

/// What each of `scripts` plays, resolved through `table`. `weapon` picks
/// between copies of an action that differ by weapon (`Saber`, `Pistol`).
pub fn plays(
    install: &tor_vfs::Install,
    catalog: &PrototypeCatalog,
    scripts: &[String],
    table: &ActionTable,
    weapon: Option<&str>,
) -> Vec<ScriptPlays> {
    scripts
        .iter()
        .map(|name| match catalog.fields_by_name(install, name) {
            Ok(fields) => {
                let script = epp::read(&fields.fields);
                ScriptPlays {
                    script: name.clone(),
                    error: None,
                    played: join(&script, table, weapon),
                    effects: script.effects,
                    step_conditions: script.step_conditions,
                    stop_effects: script.stop_effects,
                    hit_notes: script.hit_notes,
                    camera_shakes: script.camera_shakes,
                    weapon_events: script.weapon_events,
                    voice_cues: script.voice_cues,
                    rolls: script.rolls,
                    guaranteed_steps: script.guaranteed_steps,
                }
            }
            Err(e) => ScriptPlays {
                script: name.clone(),
                error: Some(e),
                played: vec![],
                effects: vec![],
                step_conditions: vec![],
                stop_effects: vec![],
                hit_notes: vec![],
                camera_shakes: vec![],
                weapon_events: vec![],
                voice_cues: vec![],
                rolls: vec![],
                guaranteed_steps: vec![],
            },
        })
        .collect()
}

/// Resolves an action's Morpheme state path (such as
/// `CombatSaber|Action|Special|Attack|Sp1`) against the `.mph` networks listed
/// in `table.networks` under `body_folder` (for example
/// `"/resources/anim/humanoid/bmanew"`). Returns the `.jba` clip names carried
/// by the matching network's clip chunk, if any network defines that state.
static NETWORK_CACHE: std::sync::Mutex<
    Option<std::collections::HashMap<String, Option<std::sync::Arc<fmt_swtor::mph::Network>>>>,
> = std::sync::Mutex::new(None);

fn cached_network(
    install: &tor_vfs::Install,
    path: &str,
) -> Option<std::sync::Arc<fmt_swtor::mph::Network>> {
    if let Ok(guard) = NETWORK_CACHE.lock()
        && let Some(map) = guard.as_ref()
        && let Some(hit) = map.get(path)
    {
        return hit.clone();
    }
    let parsed = install
        .read(path)
        .and_then(Result::ok)
        .and_then(|bytes| fmt_swtor::mph::read(&bytes).ok())
        .map(std::sync::Arc::new);
    if let Ok(mut guard) = NETWORK_CACHE.lock() {
        guard
            .get_or_insert_with(std::collections::HashMap::new)
            .insert(path.to_string(), parsed.clone());
    }
    parsed
}

pub fn resolve_network_clips(
    install: &tor_vfs::Install,
    body_folder: &str,
    table: &ActionTable,
    state: &str,
) -> Vec<String> {
    let folder = body_folder.trim_end_matches('/');
    let wanted = state.trim();
    if wanted.is_empty() {
        return Vec::new();
    }
    for net in &table.networks {
        let file = net.replace('\\', "/").to_ascii_lowercase();
        let path = format!("{folder}/{file}");
        let Some(parsed) = cached_network(install, &path) else {
            continue;
        };
        if parsed.has_state(wanted) {
            return parsed.clips.iter().map(|c| c.name.clone()).collect();
        }
    }
    Vec::new()
}

/// Joins a script's actions to the table's entries.
pub fn join(script: &epp::Script, table: &ActionTable, weapon: Option<&str>) -> Vec<Played> {
    script
        .actions
        .iter()
        .map(|a| Played {
            action: a.action.clone(),
            who: a.who,
            overlay: a.overlay,
            trigger: a.trigger,
            entry: table.find(&a.action, weapon).cloned(),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use fmt_swtor::gom::epp::PlayAction;

    #[test]
    fn joins_a_scripts_actions_to_their_clips() {
        let table = aam::read(
            b"<?xml version=\"1.0\"?><aam><actions>
                <action name=\"swing\" animName=\"test_swing\" fullBody=\"\" />
                <action name=\"Hurt\" ><sa path=\"Damage|Normal\" /></action>
              </actions></aam>",
        )
        .unwrap();
        let script = epp::Script {
            actions: vec![
                PlayAction {
                    action: "swing".into(),
                    overlay: false,
                    who: Who::Caster,
                    step: 1,
                    trigger: None,
                    float_87: None,
                    clip_end: None,
                    clip_speed: None,
                },
                PlayAction {
                    action: "hurt".into(),
                    overlay: true,
                    who: Who::Target,
                    step: 3,
                    trigger: Some(12),
                    float_87: None,
                    clip_end: None,
                    clip_speed: None,
                },
                PlayAction {
                    action: "missing".into(),
                    overlay: false,
                    who: Who::Caster,
                    step: 2,
                    trigger: None,
                    float_87: None,
                    clip_end: None,
                    clip_speed: None,
                },
            ],
            ..Default::default()
        };
        let played = join(&script, &table, None);
        assert_eq!(played[0].clip(), Some("test_swing"));
        assert!(played[0].entry.as_ref().unwrap().full_body);
        assert_eq!(played[1].clip(), None);
        assert_eq!(
            played[1].entry.as_ref().unwrap().state.as_deref(),
            Some("Damage|Normal")
        );
        assert_eq!(played[1].trigger, Some(12));
        assert!(played[2].entry.is_none());
    }
}
