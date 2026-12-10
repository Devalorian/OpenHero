//! The run's settings the game changes while it runs (`OPENHERO_AREA`,
//! `OPENHERO_PLAYER`, `OPENHERO_CLASS`, ...): which area loads next, whose
//! look the player wears, which story starts. A run starts with them in its
//! environment; character select, the creator and the test menus change
//! them later, as the game moves between areas without restarting.
//!
//! Changing the process environment while other threads run is unsound
//! (another thread, or a C library, may read it at the same time), so the
//! environment is only read. What the game changes lives here, behind a
//! mutex, and [`var`] answers from it first.

use std::collections::HashMap;
use std::env::VarError;
use std::sync::Mutex;

/// Set when `OPENHERO_QUEST_STEP` came from `data/defaults.txt`, not from
/// the run's own environment: it then only starts missions the quest log
/// doesn't hold, and never moves one the player has.
pub const QUEST_STEP_FROM_DEFAULTS: &str = "OPENHERO_QUEST_STEP_FROM_DEFAULTS";

/// The values set while running; `None` for one taken away.
static CHANGED: Mutex<Option<HashMap<String, Option<String>>>> = Mutex::new(None);

/// A setting's value: as last [`set`] or [`remove`]d, else as the run's
/// environment has it. Answers as [`std::env::var`] does.
pub fn var(key: &str) -> Result<String, VarError> {
    if let Ok(changed) = CHANGED.lock()
        && let Some(value) = changed.as_ref().and_then(|map| map.get(key))
    {
        return value.clone().ok_or(VarError::NotPresent);
    }
    std::env::var(key)
}

/// Sets a setting for the rest of the run.
pub fn set(key: &str, value: impl AsRef<str>) {
    if let Ok(mut changed) = CHANGED.lock() {
        changed
            .get_or_insert_with(HashMap::new)
            .insert(key.to_string(), Some(value.as_ref().to_string()));
    }
}

/// Takes a setting away for the rest of the run, as if never set.
pub fn remove(key: &str) {
    if let Ok(mut changed) = CHANGED.lock() {
        changed
            .get_or_insert_with(HashMap::new)
            .insert(key.to_string(), None);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_change_answers_before_the_environment() {
        let key = "OPENHERO_RUN_ENV_TEST_KEY";
        assert!(var(key).is_err());
        set(key, "a");
        assert_eq!(var(key).as_deref(), Ok("a"));
        remove(key);
        assert_eq!(var(key), Err(VarError::NotPresent));
    }
}
