//! SWTOR's revive window: `ui_hud`'s `DeathWindow`, which loads
//! `bwaui_death` ("YOU HAVE BEEN DEFEATED", "How do you want to be
//! revived?") when the game turns it on.
//!
//! The game drives it with two calls: `onChangedDeathWindowEnabled(shown)`,
//! and `onChangedDeathWindowButtons(n, label, line, enabled, ability,
//! upsell tooltip, upsell args...)` for each of its six buttons (an empty
//! label hides one). A button sends `cmdRevivePlayer(ability)` back. The two
//! offered here are the player's own revive abilities, named from the
//! install: `abl.player.revive_at_medcenter` and `abl.player.revive`.

use bevy::prelude::*;
use flash_hud::Value;

use super::Overlay;

/// The ability behind "Return to Medcenter".
pub(super) const MEDCENTER: &str = "abl.player.revive_at_medcenter";
/// The ability behind "Field Revive": where the player fell.
pub(super) const HERE: &str = "abl.player.revive";
/// The window's button slots (`DeathWindow.NUM_BUTTONS`).
const BUTTONS: usize = 6;
/// The buttons are sent again this often while the window is open, so they
/// fill in once its movie has loaded.
const RESEND_SECS: f32 = 0.5;

/// The revive choice a `cmdRevivePlayer` ability names.
pub(super) fn choice(ability: &str) -> Option<sim::defeat::Choice> {
    if ability.eq_ignore_ascii_case(MEDCENTER) {
        Some(sim::defeat::Choice::MedicalCenter)
    } else if ability.eq_ignore_ascii_case(HERE) {
        Some(sim::defeat::Choice::Here)
    } else {
        None
    }
}

/// The two buttons' labels from the install's string tables, falling back
/// to the same English names when the records can't be read.
fn labels(
    install: Option<&viewer::SharedInstall>,
    catalog: Option<&viewer::SharedCatalog>,
) -> [String; 2] {
    let fallback = ["Return to Medcenter", "Field Revive"];
    let mut out = fallback.map(String::from);
    let (Some(install), Some(catalog)) = (install, catalog) else {
        return out;
    };
    for (slot, name) in [MEDCENTER, HERE].iter().enumerate() {
        let Ok(fields) = catalog.0.fields_by_name(&install.0, name) else {
            continue;
        };
        let ability = swtor_world::abilities::Ability::from_record(name, &fields);
        let Some(name_ref) = ability.name_ref.clone() else {
            continue;
        };
        let names = swtor_world::abilities::english_names(&install.0, &[(ability.id, name_ref)]);
        if let Some(found) = names.get(&ability.id).filter(|n| !n.trim().is_empty()) {
            out[slot] = found.clone();
        }
    }
    out
}

/// Shows the revive window while the player is defeated, fills its two
/// buttons, and hides it again once they are back.
pub(super) fn sync(
    overlay: Option<ResMut<Overlay>>,
    game: Res<crate::Game>,
    time: Res<Time>,
    install: Option<Res<viewer::SharedInstall>>,
    catalog: Option<Res<viewer::SharedCatalog>>,
    mut names: Local<Option<[String; 2]>>,
    mut resend: Local<f32>,
) {
    let Some(mut o) = overlay else { return };
    if !o.shown {
        return;
    }
    let defeated = game.defeat.is_some();
    if defeated != o.death_window_open {
        o.death_window_open = defeated;
        o.thread
            .invoke("onChangedDeathWindowEnabled", vec![Value::Bool(defeated)]);
        *resend = 0.0;
    }
    if !defeated {
        return;
    }
    *resend -= time.delta_secs();
    if *resend > 0.0 {
        return;
    }
    *resend = RESEND_SECS;
    let names = names.get_or_insert_with(|| labels(install.as_deref(), catalog.as_deref()));
    for slot in 0..BUTTONS {
        let (label, ability) = match slot {
            0 => (names[0].as_str(), MEDCENTER),
            1 => (names[1].as_str(), HERE),
            _ => ("", ""),
        };
        o.thread.invoke(
            "onChangedDeathWindowButtons",
            vec![
                Value::Number((slot + 1) as f64),
                Value::String(label.into()),
                Value::String(String::new()),
                Value::Bool(true),
                Value::String(ability.into()),
                Value::Null,
            ],
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_button_names_its_revive() {
        assert_eq!(choice(MEDCENTER), Some(sim::defeat::Choice::MedicalCenter));
        assert_eq!(choice(HERE), Some(sim::defeat::Choice::Here));
        assert_eq!(choice("abl.player.something_else"), None);
    }
}
