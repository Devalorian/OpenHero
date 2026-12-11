//! Ability and weapon sounds: from an effect script's sound names to Ogg
//! Vorbis bytes.
//!
//! An ability's effect scripts (`epp.…`) start effects. Some name a Wwise
//! event outright, through the `audio_ability_general_dummy` effect and its
//! `@audio` parameter (`Play_ability_jediknight_forceleap_force`). Others
//! name an effect file (`/resources/art/fx/fxspec/<name>.fxspec`) whose
//! sound list names the event in `_fxResourceName`
//! (`play_weapon_melee_righthand_swing_normal`).
//!
//! The events sit in the logic banks of `swtor_main_bnk_audiodata_1.tor`
//! (155 banks, 27,096 events). Their file names are not known, so the
//! archive is read whole, which takes about a second. One event leads to its
//! sounds like this, as read from Force Leap's and Vicious Slash's events:
//!
//! - An event (object kind 4) holds a count and its action ids.
//! - An action (kind 3) has its type in byte 1; type 4 plays, and bytes 2
//!   to 5 name what it plays.
//! - A random container (kind 5) picks one of its children each time. A
//!   switch container (kind 6) is played here as its first child, and a
//!   layer container (kind 9) plays all of them. Children are found as the
//!   ids of the bank's sounds and containers that the container's bytes
//!   hold.
//! - A sound (kind 2) holds its codec (`0x00040001`, Vorbis) at byte 0, its
//!   stream type at 4, its source id at 8, the id of the media bank that
//!   holds it at 12, and its offset and length in that bank at 16 and 20.
//!
//! The media banks are in `swtor_main_bnk_audio_1.tor` (10 banks) and the
//! area banks' archives (see [`MEDIA_ARCHIVES`]). A sound
//! not in a media bank is looked for in `/resources/bnk2/streamed/`.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use fmt_swtor::wwise;

use crate::music::fnv1_32;

/// Fallback logic bank archive names when directory discovery finds none.
pub const LOGIC_ARCHIVES: [&str; 3] = [
    "swtor_main_bnk_audiodata_1.tor",
    "swtor_main_bnk_location_1.tor",
    "swtor_main_bnk_zed_1.tor",
];
/// Fallback media bank archive names when directory discovery finds none.
pub const MEDIA_ARCHIVES: [&str; 4] = [
    "swtor_main_bnk_audio_1.tor",
    "swtor_main_bnk_location_1.tor",
    "swtor_main_bnk_location_b_1.tor",
    "swtor_main_bnk_zed_1.tor",
];

fn is_logic_bank_archive(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower.ends_with(".tor")
        && lower.contains("_bnk_")
        && !lower.contains("_streamed_")
        && !lower.contains("_audio_")
}

/// Archives whose banks may hold sounds. The logic banks of `_audiodata_`
/// count too: some carry their own sounds, such as the character creator's
/// style intros (`Play_guardian_intro`).
fn is_media_bank_archive(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower.ends_with(".tor") && lower.contains("_bnk_") && !lower.contains("_streamed_")
}

fn discover_archives(assets: &Path, predicate: fn(&str) -> bool, fallback: &[&str]) -> Vec<String> {
    let mut found: Vec<String> = std::fs::read_dir(assets)
        .ok()
        .into_iter()
        .flatten()
        .filter_map(|e| e.ok())
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|name| predicate(name))
        .collect();
    found.sort();
    if found.is_empty() {
        fallback.iter().map(|s| (*s).to_string()).collect()
    } else {
        found
    }
}

/// One sound's bytes, where they are.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct SoundRef {
    pub source: u32,
    pub media_bank: u32,
    pub stream_type: u32,
}

/// What a node of an event's tree does.
#[derive(Debug, Clone, PartialEq)]
enum Node {
    Sound(SoundRef),
    /// Plays one child, picked at random.
    OneOf(Vec<u32>),
    /// Switch container: follows its default/first branch directly so child
    /// random containers keep all of their variants.
    Switch(Option<u32>),
    /// Plays every child.
    All(Vec<u32>),
}

/// The events of the logic banks, and the media banks' sounds.
pub struct SoundBanks {
    /// Event id to the ids its play actions name.
    events: HashMap<u32, Vec<u32>>,
    nodes: HashMap<u32, Node>,
    media: Vec<memmap2::Mmap>,
    /// Media bank id to its archive (an index into `media`) and entry, and
    /// that bank's sound ids to where their bytes are, read when first
    /// needed.
    media_entries: HashMap<u32, (usize, tor_vfs::myp::Entry)>,
    #[allow(clippy::type_complexity)]
    media_index: std::sync::Mutex<HashMap<u32, HashMap<u32, (usize, usize)>>>,
    /// Bounded cache of recently decompressed media `.bnk` files so repeated
    /// sound lookups do not re-inflate the same multi-MB bank from `.tor`.
    #[allow(clippy::type_complexity)]
    media_bytes: std::sync::Mutex<(
        std::collections::VecDeque<u32>,
        HashMap<u32, std::sync::Arc<[u8]>>,
    )>,
}

const MAX_CACHED_MEDIA_BANKS: usize = 16;

impl SoundBanks {
    /// Reads every logic bank's events and the media banks' list.
    pub fn load(install_root: &Path) -> Result<Self, String> {
        let assets = install_root.join("Assets");
        let mut out = SoundBanks {
            events: HashMap::new(),
            nodes: HashMap::new(),
            media: vec![],
            media_entries: HashMap::new(),
            media_index: Default::default(),
            media_bytes: Default::default(),
        };
        let logic_archives = discover_archives(&assets, is_logic_bank_archive, &LOGIC_ARCHIVES);
        for name in &logic_archives {
            let path = assets.join(name);
            let Ok(bytes) = tor_vfs::myp::map(&path) else {
                continue;
            };
            let entries = tor_vfs::myp::entries(&bytes).map_err(|e| format!("{name}: {e}"))?;
            let workers = std::thread::available_parallelism()
                .map(|n| n.get().min(8))
                .unwrap_or(4);
            let chunk_size = entries.len().div_ceil(workers).max(1);
            let prio = tor_vfs::priority::Inherit::here();
            #[allow(clippy::type_complexity)]
            let parts: Vec<(HashMap<u32, Vec<u32>>, HashMap<u32, Node>)> =
                std::thread::scope(|s| {
                    let mut handles = Vec::new();
                    for chunk in entries.chunks(chunk_size) {
                        let bytes = &bytes;
                        handles.push(s.spawn(move || {
                            tor_vfs::priority::inherit(prio);
                            let mut local = SoundBanks {
                                events: HashMap::new(),
                                nodes: HashMap::new(),
                                media: vec![],
                                media_entries: HashMap::new(),
                                media_index: Default::default(),
                                media_bytes: Default::default(),
                            };
                            for e in chunk {
                                if !is_bank(bytes, e) {
                                    continue;
                                }
                                if let Ok(data) = tor_vfs::myp::read(bytes, e) {
                                    local.add_logic_bank(&data);
                                }
                            }
                            (local.events, local.nodes)
                        }));
                    }
                    handles.into_iter().filter_map(|h| h.join().ok()).collect()
                });
            for (events, nodes) in parts {
                for (id, list) in events {
                    out.events.entry(id).or_default().extend(list);
                }
                out.nodes.extend(nodes);
            }
        }
        let media_archives = discover_archives(&assets, is_media_bank_archive, &MEDIA_ARCHIVES);
        for name in &media_archives {
            let path: PathBuf = assets.join(name);
            let Ok(media) = tor_vfs::myp::map(&path) else {
                continue;
            };
            let Ok(entries) = tor_vfs::myp::entries(&media) else {
                continue;
            };
            let at = out.media.len();
            for e in entries {
                if !is_bank(&media, &e) {
                    continue;
                }
                // The bank id is the second word of the header chunk.
                if let Ok(head) = tor_vfs::myp::read_prefix(&media, &e, 16)
                    && head.len() >= 16
                {
                    let id = u32::from_le_bytes(head[12..16].try_into().unwrap());
                    out.media_entries.entry(id).or_insert((at, e));
                }
            }
            out.media.push(media);
        }
        if out.media.is_empty() {
            return Err("no media bank archive could be opened".into());
        }
        Ok(out)
    }

    /// How many events were read.
    pub fn event_count(&self) -> usize {
        self.events.len()
    }

    fn add_logic_bank(&mut self, data: &[u8]) {
        let Ok(bank) = wwise::read_bank(data) else {
            return;
        };
        let kinds: HashMap<u32, u32> = bank.objects.iter().map(|o| (o.id, o.kind)).collect();
        let mut plays: HashMap<u32, u32> = HashMap::new();
        for o in bank.objects_of(3) {
            let s = &data[o.offset..o.offset + o.len];
            if s.len() >= 6 && s[1] == 0x04 {
                plays.insert(o.id, u32::from_le_bytes(s[2..6].try_into().unwrap()));
            }
        }
        for o in bank.objects_of(4) {
            let s = &data[o.offset..o.offset + o.len];
            if s.len() < 4 {
                continue;
            }
            let count = u32::from_le_bytes(s[0..4].try_into().unwrap()) as usize;
            let targets: Vec<u32> = (0..count)
                .filter_map(|i| s.get(4 + i * 4..8 + i * 4))
                .filter_map(|w| {
                    plays
                        .get(&u32::from_le_bytes(w.try_into().unwrap()))
                        .copied()
                })
                .collect();
            if !targets.is_empty() {
                self.events.entry(o.id).or_insert(targets);
            }
        }
        for o in &bank.objects {
            let s = &data[o.offset..o.offset + o.len];
            let node = match o.kind {
                2 if s.len() >= 16 => Node::Sound(SoundRef {
                    stream_type: u32::from_le_bytes(s[4..8].try_into().unwrap()),
                    source: u32::from_le_bytes(s[8..12].try_into().unwrap()),
                    media_bank: u32::from_le_bytes(s[12..16].try_into().unwrap()),
                }),
                5 | 6 | 9 => {
                    let mut children = vec![];
                    for pos in 0..s.len().saturating_sub(3) {
                        let v = u32::from_le_bytes(s[pos..pos + 4].try_into().unwrap());
                        if v != o.id
                            && matches!(kinds.get(&v), Some(2 | 5 | 6 | 9))
                            && !children.contains(&v)
                        {
                            children.push(v);
                        }
                    }
                    match o.kind {
                        5 => Node::OneOf(children),
                        6 => Node::Switch(children.into_iter().next()),
                        _ => Node::All(children),
                    }
                }
                _ => continue,
            };
            self.nodes.entry(o.id).or_insert(node);
        }
    }

    /// Every set of choices an event plays: each inner list is one sound
    /// to play, of which one is picked at random.
    pub fn event(&self, name: &str) -> Vec<Vec<SoundRef>> {
        let Some(targets) = self.events.get(&fnv1_32(name)) else {
            return vec![];
        };
        let mut out = vec![];
        for t in targets {
            self.walk(*t, 0, &mut out);
        }
        out
    }

    fn walk(&self, id: u32, depth: usize, out: &mut Vec<Vec<SoundRef>>) {
        if depth > 8 {
            return;
        }
        match self.nodes.get(&id) {
            Some(Node::Sound(s)) => out.push(vec![*s]),
            Some(Node::OneOf(children)) => {
                // Each child that is a single sound or a nested random
                // container contributes all of its choices; a multi-layer
                // child is flattened to its first sound.
                let mut choices = vec![];
                for c in children {
                    let mut inner = vec![];
                    self.walk(*c, depth + 1, &mut inner);
                    if inner.len() == 1 {
                        for s in inner.into_iter().flatten() {
                            if !choices.contains(&s) {
                                choices.push(s);
                            }
                        }
                    } else if let Some(first) = inner.into_iter().flatten().next()
                        && !choices.contains(&first)
                    {
                        choices.push(first);
                    }
                }
                if !choices.is_empty() {
                    out.push(choices);
                }
            }
            Some(Node::Switch(Some(branch))) => {
                self.walk(*branch, depth + 1, out);
            }
            Some(Node::Switch(None)) => {}
            Some(Node::All(children)) => {
                for c in children {
                    self.walk(*c, depth + 1, out);
                }
            }
            None => {}
        }
    }

    /// A sound's bytes as Ogg Vorbis.
    pub fn ogg(&self, install: &tor_vfs::Install, s: SoundRef) -> Result<Vec<u8>, String> {
        if let Some(wem) = self.media_wem(s)? {
            return wwise::to_ogg(&wem);
        }
        let path = format!("/resources/bnk2/streamed/{}.wem", s.source);
        match install.read(&path) {
            Some(Ok(wem)) => wwise::to_ogg(&wem),
            Some(Err(e)) => Err(format!("{path}: {e}")),
            None => Err(format!(
                "sound {} is in no media bank and not streamed",
                s.source
            )),
        }
    }

    fn media_bank_bytes(&self, bank_id: u32) -> Result<Option<std::sync::Arc<[u8]>>, String> {
        {
            let guard = self.media_bytes.lock().map_err(|e| e.to_string())?;
            if let Some(cached) = guard.1.get(&bank_id) {
                return Ok(Some(cached.clone()));
            }
        }
        let Some((at, entry)) = self.media_entries.get(&bank_id) else {
            return Ok(None);
        };
        let media = &self.media[*at];
        let raw = tor_vfs::myp::read(media, entry).map_err(|e| e.to_string())?;
        let arc: std::sync::Arc<[u8]> = raw.into();
        let mut guard = self.media_bytes.lock().map_err(|e| e.to_string())?;
        if !guard.1.contains_key(&bank_id) {
            if guard.0.len() >= MAX_CACHED_MEDIA_BANKS
                && let Some(evict) = guard.0.pop_front()
            {
                guard.1.remove(&evict);
            }
            guard.0.push_back(bank_id);
            guard.1.insert(bank_id, arc.clone());
        }
        Ok(Some(arc))
    }

    fn media_wem(&self, s: SoundRef) -> Result<Option<Vec<u8>>, String> {
        let Some(data) = self.media_bank_bytes(s.media_bank)? else {
            return Ok(None);
        };
        let mut index = self.media_index.lock().map_err(|e| e.to_string())?;
        if let std::collections::hash_map::Entry::Vacant(e) = index.entry(s.media_bank) {
            let bank = wwise::read_bank(&data).map_err(|e| e.to_string())?;
            // The reader's offsets already count from the start of the file.
            let map: HashMap<u32, (usize, usize)> = bank
                .embedded
                .iter()
                .map(|e| (e.id, (e.offset, e.len)))
                .collect();
            e.insert(map);
        }
        let Some(&(at, len)) = index.get(&s.media_bank).and_then(|m| m.get(&s.source)) else {
            return Ok(None);
        };
        Ok(data.get(at..at + len).map(<[u8]>::to_vec))
    }
}

fn is_bank(bytes: &[u8], e: &tor_vfs::myp::Entry) -> bool {
    tor_vfs::myp::read_prefix(bytes, e, 4).is_ok_and(|h| &h[..] == b"BKHD")
}

/// The Wwise events an effect file's sound list names (`_fxResourceName` or
/// `_fxAudioStartEvent`).
pub fn fxspec_sounds(install: &tor_vfs::Install, fx: &str) -> Vec<String> {
    let path = format!(
        "/resources/art/fx/fxspec/{}.fxspec",
        fx.trim_start_matches('/')
    );
    let Some(Ok(bytes)) = install.read(&path) else {
        return vec![];
    };
    let Ok(xml) = fmt_swtor::fxspec::read_fxspec_xml(&bytes) else {
        return vec![];
    };
    let mut out = vec![];
    for s in &xml.sounds {
        if !s.when_to_start.is_empty() && !s.when_to_start.eq_ignore_ascii_case("ONFXSTART") {
            continue;
        }
        for resource in [s.resource.as_str(), s.audio_start_event.as_str()] {
            for part in resource.split(',').map(str::trim) {
                let is_event = part.len() > 5
                    && part[..5].eq_ignore_ascii_case("play_")
                    && !part.contains(['\\', '/', '.']);
                if is_event && !out.iter().any(|v: &String| v == part) {
                    out.push(part.to_string());
                }
            }
        }
    }
    out
}

/// When a script's sound plays, by its step's trigger. Trigger 12 is the
/// hit in every script read (Force Leap, Slash), 49 is Force Leap's landing
/// and 65 Slash's second hit. The rest, such as the swings on 18 and 64,
/// are played when the ability is used. This split is read from those two
/// scripts, not from a table of triggers.
pub fn plays_on_hit(trigger: Option<u32>) -> bool {
    matches!(trigger, Some(12 | 49 | 65))
}

/// True when an effect is a sound dummy: a name that starts with `audio_`.
///
/// A `PLAY_SOUND` command names `audio_ability_general_dummy` and puts its
/// event in the `@audio` parameter. Cutscenes place sound dummies too. The
/// effect graph never builds one: `fx::resolve_with_params` refuses every
/// name that starts with `audio_`, and there is no effect file to draw.
pub fn is_sound_dummy(fx: &str) -> bool {
    fx.rsplit('/').next().unwrap_or(fx).starts_with("audio_")
}

/// The events a sound dummy plays, read from its effect file's sound list.
///
/// A real effect returns nothing, because its graph starts its own sounds.
pub fn sound_dummy_events(install: &tor_vfs::Install, fx: &str) -> Vec<String> {
    caller_started_events(fx, None, || fxspec_sounds(install, fx))
}

/// Every event an effect can play, whoever starts it: the event its
/// `@audio` parameter names, and the events in its effect file's sound list.
/// For tools that list an effect's sounds, not for playing them.
pub fn all_effect_events(
    install: &tor_vfs::Install,
    fx: &fmt_swtor::gom::epp::PlayFx,
) -> Vec<String> {
    let mut out: Vec<String> = fx.sound().map(|e| vec![e.to_string()]).unwrap_or_default();
    for event in fxspec_sounds(install, &fx.fx) {
        if !out.iter().any(|v| v.eq_ignore_ascii_case(&event)) {
            out.push(event);
        }
    }
    out
}

/// The sound events an effect script's effect plays.
///
/// The effect graph starts the sounds of every effect it builds, and on such
/// an effect the `@audio` parameter is bound to the sound node that lists it,
/// so the graph starts that event as well. Only a sound dummy's event is
/// started by the caller, because the graph never builds a dummy. Starting a
/// real effect's sounds here too played each of them twice (audit item L7).
pub fn effect_sounds(install: &tor_vfs::Install, fx: &fmt_swtor::gom::epp::PlayFx) -> Vec<String> {
    caller_started_events(&fx.fx, fx.sound(), || fxspec_sounds(install, &fx.fx))
}

/// The events a caller starts itself for an effect: a sound dummy's `@audio`
/// event, or else the sound list of its effect file. Any other effect returns
/// nothing, because its graph starts its sounds.
fn caller_started_events(
    fx: &str,
    audio: Option<&str>,
    sound_list: impl FnOnce() -> Vec<String>,
) -> Vec<String> {
    if !is_sound_dummy(fx) {
        return vec![];
    }
    if let Some(event) = audio {
        return vec![event.to_string()];
    }
    // A `PLAY_SOUND` command with no event names nothing; the dummy's own
    // list is not the sound it asked for.
    if fx.rsplit('/').next().unwrap_or(fx) == fmt_swtor::gom::epp::SOUND_FX {
        return vec![];
    }
    sound_list()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_hit_triggers_play_on_the_hit() {
        assert!(plays_on_hit(Some(12)));
        assert!(!plays_on_hit(Some(18)));
        assert!(!plays_on_hit(None));
    }

    #[test]
    fn a_real_effect_leaves_its_sounds_to_the_effect_graph() {
        // The graph starts these, including the event `@audio` binds, so the
        // caller must not start them as well.
        assert!(
            caller_started_events("abilities/jedi_consular/force_slam", None, || vec![
                "Play_graph".into()
            ])
            .is_empty()
        );
        assert!(
            caller_started_events(
                "abilities/sith_inquisitor/lightning_drain",
                Some("Play_bound"),
                Vec::new
            )
            .is_empty()
        );
    }

    #[test]
    fn a_sound_dummy_plays_the_event_it_names() {
        assert_eq!(
            caller_started_events(
                "audio_ability_general_dummy",
                Some("Play_force_leap"),
                Vec::new
            ),
            vec!["Play_force_leap"]
        );
        // A `PLAY_SOUND` with no event names nothing at all.
        assert!(caller_started_events("audio_ability_general_dummy", None, Vec::new).is_empty());
        // A placed dummy carries its event in its own sound list.
        assert_eq!(
            caller_started_events("cinematics/audio_dummies/audio_holocall", None, || vec![
                "Play_holo".into()
            ]),
            vec!["Play_holo"]
        );
    }

    #[test]
    fn sound_dummies_are_the_effects_named_audio() {
        assert!(is_sound_dummy("audio_ability_general_dummy"));
        assert!(is_sound_dummy(
            "/resources/art/fx/fxspec/cinematics/audio_dummies/audio_holocall"
        ));
        assert!(!is_sound_dummy("abilities/jedi_consular/force_slam"));
        assert!(!is_sound_dummy("audio"));
        // The folder a file sits in does not make it a dummy; the name does,
        // and it is the same test `fx::resolve_with_params` makes.
        assert!(!is_sound_dummy("cinematics/audio_dummies/holocall"));
    }

    #[test]
    fn bank_archive_filters_classify_tor_names() {
        assert!(is_logic_bank_archive("swtor_main_bnk_audiodata_1.tor"));
        assert!(is_logic_bank_archive("swtor_main_bnk_location_2.tor"));
        assert!(!is_logic_bank_archive("swtor_main_bnk_audio_1.tor"));
        assert!(!is_logic_bank_archive("swtor_main_bnk_streamed_a_1.tor"));
        assert!(is_media_bank_archive("swtor_main_bnk_audio_1.tor"));
        assert!(is_media_bank_archive("swtor_main_bnk_location_b_1.tor"));
        assert!(is_media_bank_archive("swtor_main_bnk_audiodata_1.tor"));
        assert!(!is_media_bank_archive("swtor_main_bnk_streamed_a_1.tor"));
    }
}
