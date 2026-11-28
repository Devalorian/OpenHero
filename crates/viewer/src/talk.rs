//! Conversations in the viewer: find one in the install, read the quests
//! it checks, and pick where it starts from the player's quest log.
//! Reports node numbers and speakers; no dialogue text is shown yet.

use crate::model::{Spawner, SpawnerKind};
use fmt_swtor::cnv::{CameraAction, CameraActionKind, Conversation};
use fmt_swtor::gom::fields::{Fields, Value};
use fmt_swtor::gom::{bucket, prototype};
use fmt_swtor::qst::Quest;
use fmt_swtor::stg;
use std::borrow::Cow;
use std::collections::HashMap;
use swtor_prep::camera::{self, CameraClip, CameraPose, Conventions, Easing, Placement};
use swtor_prep::conventions::{self, FramedCamera};
use swtor_prep::math::{Quat, Transform, V3};

/// Field ids in the spawner -> record -> conversation chain. These are
/// data-model ids, not names or viewer-specific paths.
const SPAWNED_FQN: u64 = 0x4000_0049_b78d_6eec;
const SPAWNED_ID: u64 = 0x4000_000a_731c_d8ba;
const SPAWNER_ROWS: u64 = 0x4000_0002_aa61_0ec0;
const ENCOUNTER_SPAWNERS: u64 = 0x4000_0003_d9a5_2ab9;
const NPC_CONVERSATION: u64 = 0x4000_03d2_f6bc_02c2;
const CONVERSATION_NAME: u64 = 0x4000_0000_24c9_7989;
const PLACEABLE_CONVERSATION: u64 = 0x4000_0000_f082_7b5d;
const PLACEABLE_PROGRAM: u64 = 0x4000_000a_4fa1_4a25;
const HYD_EVENTS: u64 = 0x4000_0001_e389_e2e3;
const HYD_ACTION: u64 = 0x4000_0001_e534_6fa0;
const HYD_ARGUMENT: u64 = 0x4000_0001_e534_6faf;
const HYD_EVENT_GROUPS: u64 = 0x4000_0001_e52e_3b17;
const HYD_GROUP_CONDITION: u64 = 0x4000_0001_e52e_4395;
const HYD_GROUP_ACTIONS: u64 = 0x4000_0001_e52e_42ef;
const HYD_GUARDS: [u64; 3] = [
    0x4000_0002_9e1f_7013,
    0x4000_0002_a918_9c1a,
    0x4000_0034_bc12_6750,
];

/// Prototype and bucket-object names, built once per area load. Name lookup
/// is a hash-table hit instead of a walk of every object for each spawner.
#[derive(Default)]
pub struct PrototypeCatalog {
    by_name: HashMap<String, u64>,
    /// Objects held inside `PBUK` buckets, by their full FQN. The bucket is
    /// read again on lookup; keeping only its hash and the record's slice
    /// avoids copying all of `global` into the catalog.
    bucket_names: HashMap<String, BucketRecord>,
    /// Every named bucket object by id, whatever its kind: a conversation's
    /// speakers and the quests it checks are found here, in this same walk,
    /// not by walking the install again when one opens.
    objects_by_id: HashMap<u64, BucketRecord>,
}

/// Where one field record sits inside its bucket: the bucket entry hash, the
/// record's compressed payload range, and its name. `data_at` is used for the
/// field stream's padding; `header_ids` is the record's id count.
#[derive(Clone, Copy)]
struct BucketRecord {
    bucket: u64,
    raw_at: u32,
    raw_len: u32,
    data_at: u16,
    header_ids: u16,
    name_at: u32,
    /// Names are short (`npc.location.ship.generic.c2n2`); a `u16` holds one.
    name_len: u16,
}

impl BucketRecord {
    fn bucket_bytes(self, install: &tor_vfs::Install) -> Result<Cow<'_, [u8]>, String> {
        install
            .read_hash(self.bucket)
            .ok_or_else(|| "bucket is not in the install".to_string())?
            .map_err(|e| e.to_string())
    }

    /// The record's name, from the bucket's own bytes.
    fn name_in(self, bytes: &[u8]) -> Result<String, String> {
        let start = self.name_at as usize;
        let end = start + self.name_len as usize;
        let name = bytes
            .get(start..end)
            .ok_or_else(|| "bucket record's name is outside its bucket".to_string())?;
        Ok(String::from_utf8_lossy(name).into_owned())
    }

    /// The record's decoded fields, from the bucket's own bytes.
    fn fields_in(self, bytes: &[u8]) -> Result<Fields, String> {
        let start = self.raw_at as usize;
        let end = start + self.raw_len as usize;
        let raw = bytes
            .get(start..end)
            .ok_or_else(|| "bucket record is outside its bucket".to_string())?;
        let node = fmt_swtor::gom::Node {
            id: 0,
            name: "",
            raw,
            compressed: true,
            layout: Some((self.data_at as usize, self.header_ids as usize)),
        };
        node.decode().map_err(|e| e.to_string())
    }

    fn fields(self, install: &tor_vfs::Install) -> Result<Fields, String> {
        self.fields_in(&self.bucket_bytes(install)?)
    }

    /// The record's name and decoded fields, from one read of its bucket.
    fn object(self, install: &tor_vfs::Install) -> Result<(String, Fields), String> {
        let bytes = self.bucket_bytes(install)?;
        Ok((self.name_in(&bytes)?, self.fields_in(&bytes)?))
    }
}

trait PrototypeSource {
    fn fields_by_name(&self, name: &str) -> Result<Fields, String>;
    fn fields_and_name_by_id(&self, id: u64) -> Result<(String, Fields), String>;

    fn fields_by_id(&self, id: u64) -> Result<Fields, String> {
        self.fields_and_name_by_id(id).map(|(_, fields)| fields)
    }
}

struct InstallSource<'a> {
    catalog: &'a PrototypeCatalog,
    install: &'a tor_vfs::Install,
}

impl PrototypeSource for InstallSource<'_> {
    fn fields_by_name(&self, name: &str) -> Result<Fields, String> {
        self.catalog.fields_by_name(self.install, name)
    }

    fn fields_and_name_by_id(&self, id: u64) -> Result<(String, Fields), String> {
        self.catalog.fields_and_name_by_id(self.install, id)
    }
}

impl PrototypeCatalog {
    pub fn new(install: &tor_vfs::Install) -> Self {
        let mut by_name = HashMap::new();
        let mut bucket_names = HashMap::new();
        let mut objects_by_id = HashMap::new();
        for (hash, _) in install.iter() {
            let Some(Ok(head)) = install.read_hash_prefix(*hash, 4) else {
                continue;
            };
            if &head[..] == prototype::MAGIC {
                let Some(Ok(bytes)) = install.read_hash(*hash) else {
                    continue;
                };
                let Ok(node) = prototype::read(&bytes) else {
                    continue;
                };
                by_name.entry(node.name.to_string()).or_insert(*hash);
                continue;
            }
            if &head[..] != bucket::MAGIC {
                continue;
            }
            let Some(Ok(bytes)) = install.read_hash(*hash) else {
                continue;
            };
            let Ok(nodes) = bucket::read(&bytes) else {
                continue;
            };
            let base = bytes.as_ptr() as usize;
            for node in nodes {
                let Some((data_at, header_ids)) = node.layout else {
                    continue;
                };
                let Ok(raw_at) = u32::try_from(node.raw.as_ptr() as usize - base) else {
                    continue;
                };
                let Ok(raw_len) = u32::try_from(node.raw.len()) else {
                    continue;
                };
                // The name sits in the record's header, before its payload.
                let Ok(name_at) = u32::try_from(node.name.as_ptr() as usize - base) else {
                    continue;
                };
                let Ok(name_len) = u16::try_from(node.name.len()) else {
                    continue;
                };
                let record = BucketRecord {
                    bucket: *hash,
                    raw_at,
                    raw_len,
                    data_at: data_at as u16,
                    header_ids: header_ids as u16,
                    name_at,
                    name_len,
                };
                // Every named object is here by id, whatever its kind, so a
                // conversation's speakers and the quests it checks are a
                // lookup rather than another walk of the install.
                objects_by_id.entry(node.id).or_insert(record);
                // These are the records asked for by name: the spawner chain,
                // `hyd` placeable programs, `cnv` (some conversations are in
                // buckets, not prototypes) and `stg` (a conversation's stage).
                if !matches!(
                    node.kind(),
                    "npc" | "npp" | "plc" | "spn" | "enc" | "hyd" | "cnv" | "stg"
                ) {
                    continue;
                }
                bucket_names.entry(node.name.to_string()).or_insert(record);
            }
        }
        Self {
            by_name,
            bucket_names,
            objects_by_id,
        }
    }

    /// A record by name, decoded.
    pub fn fields_by_name(&self, install: &tor_vfs::Install, name: &str) -> Result<Fields, String> {
        if let Some(hash) = self.by_name.get(name) {
            let bytes = install
                .read_hash(*hash)
                .ok_or_else(|| format!("object {name} is not in the install"))?
                .map_err(|e| e.to_string())?;
            return prototype::read(&bytes)
                .map_err(|e| e.to_string())?
                .decode()
                .map_err(|e| e.to_string());
        }
        self.bucket_names
            .get(name)
            .ok_or_else(|| format!("no object named {name}"))?
            .fields(install)
    }

    /// A record and its name, by id: from the catalog's buckets, else from
    /// the prototypes the install keeps by id.
    pub fn fields_and_name_by_id(
        &self,
        install: &tor_vfs::Install,
        id: u64,
    ) -> Result<(String, Fields), String> {
        if let Some(record) = self.objects_by_id.get(&id) {
            return record.object(install);
        }
        let path = format!("/resources/systemgenerated/prototypes/{id}.node");
        let bytes = install
            .read(&path)
            .ok_or_else(|| format!("object {id:#018x} is not in the install"))?
            .map_err(|e| e.to_string())?;
        let node = prototype::read(&bytes).map_err(|e| e.to_string())?;
        let name = node.name.to_string();
        let fields = node.decode().map_err(|e| e.to_string())?;
        Ok((name, fields))
    }

    /// The record a spawner's data names, after any encounter slot.
    pub fn spawner_record(
        &self,
        install: &tor_vfs::Install,
        spawner: &Spawner,
    ) -> Result<Fields, String> {
        let source = InstallSource {
            catalog: self,
            install,
        };
        spawner_fields_from(&source, spawner)
    }

    /// The name of an object the catalog indexed, by id.
    pub fn name_by_id(&self, install: &tor_vfs::Install, id: u64) -> Option<String> {
        let record = *self.objects_by_id.get(&id)?;
        record.name_in(&record.bucket_bytes(install).ok()?).ok()
    }

    /// The records whose last name part is `wanted`, sorted and without
    /// duplicates: for a short name on the command line, where the full
    /// FQN is what the install keys on.
    pub fn names_ending_with(&self, wanted: &str) -> Vec<String> {
        let wanted = wanted.trim().to_ascii_lowercase();
        if wanted.is_empty() {
            return vec![];
        }
        let matches = |name: &&String| {
            let lower = name.to_ascii_lowercase();
            lower == wanted
                || lower
                    .strip_suffix(&wanted)
                    .is_some_and(|head| head.ends_with('.'))
        };
        let mut out: Vec<String> = self
            .by_name
            .keys()
            .chain(self.bucket_names.keys())
            .filter(matches)
            .cloned()
            .collect();
        out.sort();
        out.dedup();
        out
    }

    /// A conversation by name (`cnv....`) or by 16-hex-digit id.
    pub fn find_conversation(
        &self,
        install: &tor_vfs::Install,
        spec: &str,
    ) -> Result<(String, Conversation), String> {
        let source = InstallSource {
            catalog: self,
            install,
        };
        find_conversation_from(&source, spec)
    }

    /// A stage object (`stg.…`) by its name, or by the part of one, with its
    /// marks read. The catalog already holds every stage's name from its one
    /// walk of the install, so this reads that record alone.
    pub fn stage(&self, install: &tor_vfs::Install, want: &str) -> Option<(String, stg::Stage)> {
        let name = if self.by_name.contains_key(want) || self.bucket_names.contains_key(want) {
            want
        } else {
            let found = self
                .by_name
                .keys()
                .chain(self.bucket_names.keys())
                .filter(|name| name.starts_with("stg.") && name.contains(want))
                .min()?;
            found.as_str()
        };
        let stage = stg::read(&self.fields_by_name(install, name).ok()?);
        (!stage.is_empty()).then(|| (name.to_string(), stage))
    }

    /// The objects among `wanted` a conversation names: their names, the
    /// string references their on-screen names come from, and the quests among
    /// them. Every one was indexed by the catalog's own walk, so this reads the
    /// buckets that hold them and nothing else.
    pub fn objects(&self, install: &tor_vfs::Install, wanted: &[u64]) -> Objects {
        let mut out = Objects::default();
        // One read per bucket, however many of its objects are wanted.
        let mut buckets: HashMap<u64, Option<Cow<'_, [u8]>>> = HashMap::new();
        for id in wanted {
            let Some(record) = self.objects_by_id.get(id) else {
                continue;
            };
            let bytes = buckets
                .entry(record.bucket)
                .or_insert_with(|| install.read_hash(record.bucket).and_then(Result::ok));
            let Some(bytes) = bytes.as_ref() else {
                continue;
            };
            let (Ok(name), Ok(fields)) = (record.name_in(bytes), record.fields_in(bytes)) else {
                continue;
            };
            if name.starts_with("qst.")
                && let Some(quest) = fmt_swtor::qst::read(&fields)
            {
                out.quests.insert(*id, quest);
            }
            if let Some(display) = fmt_swtor::cnv::string_ref(&fields.fields) {
                out.display.insert(*id, display);
            }
            out.names.insert(*id, name);
        }
        out
    }

    /// The conversation spec a spawner's data links to. Spawner rows name an
    /// NPC or placeable record directly; encounter paths first select a row
    /// from the encounter's slot map. No name matching is involved.
    pub fn conversation_spec_for_spawner(
        &self,
        install: &tor_vfs::Install,
        spawner: &Spawner,
    ) -> Result<String, String> {
        let source = InstallSource {
            catalog: self,
            install,
        };
        conversation_spec_for_spawner_from(&source, spawner)
    }

    /// The conversation a spawner links to, decoded.
    pub fn conversation_for_spawner(
        &self,
        install: &tor_vfs::Install,
        spawner: &Spawner,
    ) -> Result<(String, Conversation), String> {
        let source = InstallSource {
            catalog: self,
            install,
        };
        conversation_for_spawner_from(&source, spawner)
    }
}

fn find_conversation_from(
    source: &dyn PrototypeSource,
    spec: &str,
) -> Result<(String, Conversation), String> {
    let decode = |fields: Fields, name: &str| {
        fmt_swtor::cnv::read(&fields)
            .map(|c| (name.to_string(), c))
            .ok_or_else(|| "not a conversation".to_string())
    };
    if spec.len() == 16
        && let Ok(id) = u64::from_str_radix(spec, 16)
    {
        let (name, fields) = source.fields_and_name_by_id(id)?;
        return decode(fields, &name);
    }
    let fields = source.fields_by_name(spec)?;
    decode(fields, spec)
}

fn fields_by_spawner_name(source: &dyn PrototypeSource, name: &str) -> Result<Fields, String> {
    source.fields_by_name(name).or_else(|error| {
        let leaf = name.rsplit(['.', ':']).next().unwrap_or(name);
        if leaf == name {
            Err(error)
        } else {
            source.fields_by_name(leaf)
        }
    })
}

fn spawner_fields_from(source: &dyn PrototypeSource, spawner: &Spawner) -> Result<Fields, String> {
    let Some(encounter) = &spawner.encounter else {
        return fields_by_spawner_name(source, &spawner.fqn);
    };
    let encounter_fields = fields_by_spawner_name(source, &encounter.fqn)?;
    let Some(map) = field(&encounter_fields, ENCOUNTER_SPAWNERS) else {
        // Some placeable paths name a spawner record directly rather
        // than an encounter record with a slot map.
        if field(&encounter_fields, SPAWNER_ROWS).is_some() {
            return Ok(encounter_fields);
        }
        return Err(format!("encounter {} has no spawner map", encounter.fqn));
    };
    let Some(fqn) = map_value(map, &encounter.slot).and_then(as_text) else {
        if field(&encounter_fields, SPAWNER_ROWS).is_some() {
            return Ok(encounter_fields);
        }
        return Err(format!(
            "encounter {} has no spawner for slot {}",
            encounter.fqn, encounter.slot
        ));
    };
    if fqn.is_empty() {
        return Err(format!(
            "encounter {} has an empty spawner for slot {}",
            encounter.fqn, encounter.slot
        ));
    }
    fields_by_spawner_name(source, fqn)
}

fn conversation_spec_for_spawner_from(
    source: &dyn PrototypeSource,
    spawner: &Spawner,
) -> Result<String, String> {
    let spawner_fields = spawner_fields_from(source, spawner)?;
    let rows = field(&spawner_fields, SPAWNER_ROWS)
        .map(rows)
        .ok_or_else(|| "spawner has no spawn rows".to_string())?;
    let prefix = match spawner.kind {
        SpawnerKind::Creature => "npc.",
        SpawnerKind::Placeable => "plc.",
    };
    let mut problems = vec![];
    let mut dynamic = None;
    for row in rows {
        let Some(record_name) = object_field(row, SPAWNED_FQN)
            .and_then(as_text)
            .filter(|name| name.starts_with(prefix))
        else {
            continue;
        };
        let record_id = object_field(row, SPAWNED_ID).and_then(as_id);
        let record = match record_id {
            Some(id) if id != 0 => source
                .fields_by_id(id)
                .or_else(|_| source.fields_by_name(record_name)),
            _ => source.fields_by_name(record_name),
        };
        match record {
            Ok(record) => {
                let spec = match spawner.kind {
                    SpawnerKind::Creature => conversation_specs(&record).into_iter().next(),
                    SpawnerKind::Placeable => match placeable_conversation_from(source, &record) {
                        PlaceableConversation::Single(spec) => Some(spec),
                        PlaceableConversation::Dynamic { candidates } => {
                            dynamic.get_or_insert(candidates);
                            None
                        }
                        PlaceableConversation::None => None,
                    },
                };
                if let Some(spec) = spec {
                    return Ok(spec);
                }
            }
            Err(problem) => problems.push(problem),
        }
    }
    Err(if !problems.is_empty() {
        problems.join("; ")
    } else if let Some(candidates) = dynamic {
        let noun = if candidates.len() == 1 {
            "choice"
        } else {
            "choices"
        };
        format!(
            "dynamic conversation: {} conditional Play Conversation {noun} ({}); \
             game-state selection required",
            candidates.len(),
            candidates.join(", ")
        )
    } else {
        format!("no {prefix} conversation link in the spawner rows")
    })
}

/// A single placeable link, the distinct conditional conversations that
/// need game state to choose one, or no conversation-bearing program at all.
enum PlaceableConversation {
    Single(String),
    Dynamic { candidates: Vec<String> },
    None,
}

fn placeable_conversation_from(
    source: &dyn PrototypeSource,
    record: &Fields,
) -> PlaceableConversation {
    if let Some(spec) = field(record, PLACEABLE_CONVERSATION)
        .and_then(spec_from_value)
        .filter(|spec| !spec.is_empty())
    {
        return PlaceableConversation::Single(spec);
    }
    let Some(program) = field(record, PLACEABLE_PROGRAM)
        .and_then(as_id)
        .filter(|id| *id != 0)
    else {
        return PlaceableConversation::None;
    };
    let Ok(program) = source.fields_by_id(program) else {
        return PlaceableConversation::None;
    };
    let Some(events) = field(&program, HYD_EVENTS) else {
        return PlaceableConversation::None;
    };
    let Some(on_use) = map_value(events, "On Use") else {
        return PlaceableConversation::None;
    };
    let mut all_actions = vec![];
    actions_below(on_use, &mut all_actions);
    let all_specs = action_specs(all_actions);
    if all_specs.is_empty() {
        return PlaceableConversation::None;
    }
    let mut unguarded = vec![];
    unguarded_actions(on_use, &mut unguarded);
    let unguarded_specs = action_specs(unguarded);
    match unguarded_specs.as_slice() {
        [spec] => PlaceableConversation::Single(spec.clone()),
        _ => PlaceableConversation::Dynamic {
            candidates: all_specs,
        },
    }
}

fn action_specs<'a>(actions: impl IntoIterator<Item = &'a Value>) -> Vec<String> {
    let mut specs: Vec<String> = actions
        .into_iter()
        .filter(|action| {
            object_field(action, HYD_ACTION).and_then(as_text) == Some("Play Conversation")
        })
        .filter_map(|action| object_field(action, HYD_ARGUMENT).and_then(as_text))
        .filter(|spec| !spec.is_empty())
        .map(str::to_string)
        .collect();
    specs.sort();
    specs.dedup();
    specs
}

fn conversation_for_spawner_from(
    source: &dyn PrototypeSource,
    spawner: &Spawner,
) -> Result<(String, Conversation), String> {
    let spec = conversation_spec_for_spawner_from(source, spawner)?;
    find_conversation_from(source, &spec)
}

/// A conversation by name (`cnv....`) or by 16-hex-digit id.
pub fn find_conversation(
    install: &tor_vfs::Install,
    spec: &str,
) -> Result<(String, Conversation), String> {
    PrototypeCatalog::new(install).find_conversation(install, spec)
}

fn field(fields: &Fields, id: u64) -> Option<&Value> {
    fields.fields.iter().find(|f| f.id == id).map(|f| &f.value)
}

fn object_field(value: &Value, id: u64) -> Option<&Value> {
    match value {
        Value::Object(fields) => fields.iter().find(|f| f.id == id).map(|f| &f.value),
        Value::Map(entries) => entries
            .iter()
            .find_map(|(key, value)| (as_id(key) == Some(id)).then_some(value)),
        _ => None,
    }
}

fn map_value<'a>(value: &'a Value, wanted: &str) -> Option<&'a Value> {
    match value {
        Value::Map(entries) => entries.iter().find_map(|(key, value)| {
            as_text(key)
                .is_some_and(|text| text.eq_ignore_ascii_case(wanted))
                .then_some(value)
        }),
        Value::Object(fields) => {
            let id = wanted.parse::<u64>().ok()?;
            fields.iter().find(|f| f.id == id).map(|f| &f.value)
        }
        _ => None,
    }
}

fn as_id(value: &Value) -> Option<u64> {
    match value {
        Value::Ref(id) | Value::Ref2(id) => Some(*id),
        Value::Int(id) | Value::Enum(id) => u64::try_from(*id).ok(),
        _ => None,
    }
}

fn as_text(value: &Value) -> Option<&str> {
    match value {
        Value::Str(text) => Some(text),
        _ => None,
    }
}

fn spec_from_value(value: &Value) -> Option<String> {
    if let Some(id) = as_id(value).filter(|id| *id != 0) {
        return Some(format!("{id:016x}"));
    }
    as_text(value)
        .filter(|text| !text.is_empty())
        .map(str::to_string)
}

fn rows(value: &Value) -> Vec<&Value> {
    match value {
        Value::List(items) => items.iter().collect(),
        Value::Map(entries) => entries.iter().map(|(_, value)| value).collect(),
        Value::Object(fields) => fields.iter().map(|field| &field.value).collect(),
        _ => vec![],
    }
}

fn conversation_specs(fields: &Fields) -> Vec<String> {
    let mut specs = vec![];
    if let Some(spec) = field(fields, NPC_CONVERSATION).and_then(spec_from_value) {
        specs.push(spec);
    }
    if let Some(name) = field(fields, CONVERSATION_NAME)
        .and_then(as_text)
        .filter(|name| !name.is_empty())
    {
        specs.push(name.to_string());
    }
    specs
}

fn unguarded_actions<'a>(value: &'a Value, out: &mut Vec<&'a Value>) {
    let Some(groups) = object_field(value, HYD_EVENT_GROUPS) else {
        actions_below(value, out);
        return;
    };
    for group in rows(groups) {
        let guarded = object_field(group, HYD_GROUP_CONDITION).is_some_and(|condition| {
            HYD_GUARDS
                .iter()
                .any(|id| object_field(condition, *id).is_some_and(|v| !rows(v).is_empty()))
        });
        if guarded {
            continue;
        }
        if let Some(actions) = object_field(group, HYD_GROUP_ACTIONS) {
            actions_below(actions, out);
        }
    }
}

fn actions_below<'a>(value: &'a Value, out: &mut Vec<&'a Value>) {
    if object_field(value, HYD_ACTION).is_some() {
        out.push(value);
        return;
    }
    match value {
        Value::List(items) => {
            for item in items {
                actions_below(item, out);
            }
        }
        Value::Object(fields) => {
            for field in fields {
                actions_below(&field.value, out);
            }
        }
        Value::Map(entries) => {
            for (_, value) in entries {
                actions_below(value, out);
            }
        }
        _ => {}
    }
}

/// What a conversation's objects resolve to: its speakers' names and the
/// quests its nodes check, from [`PrototypeCatalog::objects`].
#[derive(Debug, Default)]
pub struct Objects {
    pub quests: HashMap<u64, Quest>,
    /// Internal names (`npc.companion...`).
    pub names: HashMap<u64, String>,
    /// On-screen names, as string references (table, id).
    pub display: HashMap<u64, (String, u64)>,
}

/// Every quest a conversation's nodes check, without repeats.
pub fn quests_checked(c: &Conversation) -> Vec<u64> {
    let mut out: Vec<u64> = c
        .nodes
        .iter()
        .flat_map(|n| n.quests.iter().map(|q| q.quest))
        .collect();
    out.sort_unstable();
    out.dedup();
    out
}

/// Where the conversation starts for a player with this quest log.
pub fn start(
    c: &Conversation,
    quests: &HashMap<u64, Quest>,
    log: &sim::quests::Log,
) -> Option<i64> {
    c.start(&|q| {
        let step = log.step(q)?;
        Some(
            quests
                .get(&q)
                .map(|quest| quest.states_at(step))
                .unwrap_or_default(),
        )
    })
    .map(|n| n.id)
}

/// Playing a conversation: the node it is at and what can follow.
#[derive(Debug, Clone)]
pub struct Walk {
    pub conversation: Conversation,
    pub at: Option<i64>,
}

/// A reply as the wheel shows it: one line, short enough not to run into
/// the next wedge. SWTOR keeps a separate short option string
/// (`LocalizedOptionText`); the cnv reader does not decode that field yet,
/// so this trims the spoken line at a word boundary until it does.
pub fn wheel_text(line: &str) -> String {
    const MAX: usize = 32;
    let one_line = line.split_whitespace().collect::<Vec<_>>().join(" ");
    if one_line.chars().count() <= MAX {
        return one_line;
    }
    let mut cut: String = one_line.chars().take(MAX).collect();
    if let Some((at, _)) = cut.rsplit_once(' ') {
        cut.truncate(at.len());
    }
    let cut = cut.trim_end_matches([' ', ',', '.', ';', ':', '!', '?', '-']);
    format!("{cut}…")
}

impl Walk {
    pub fn new(conversation: Conversation, start: i64) -> Walk {
        Walk {
            conversation,
            at: Some(start),
        }
    }

    pub fn node(&self) -> Option<&fmt_swtor::cnv::Node> {
        self.conversation.node(self.at?)
    }

    /// The nodes that can follow the current one, through link nodes.
    /// Several, or any spoken by the player, are choices; one spoken by
    /// someone else is simply what comes next.
    pub fn options(&self) -> Vec<&fmt_swtor::cnv::Node> {
        let Some(n) = self.node() else { return vec![] };
        n.next
            .iter()
            .filter_map(|id| self.conversation.resolve(*id))
            .collect()
    }

    /// Whether the player must pick among [`Walk::options`]: several of
    /// them, or a single line of the player's own. A single silent player
    /// node (no line) is just passed through with Space.
    pub fn is_choice(&self) -> bool {
        let o = self.options();
        o.len() > 1 || o.iter().any(|n| n.speaker.is_none() && n.line.is_some())
    }

    /// Follow option `i` (0-based); the end of the conversation when there
    /// is none. False if `i` is not an option.
    pub fn pick(&mut self, i: usize) -> bool {
        let options = self.options();
        if options.is_empty() {
            self.at = None;
            return true;
        }
        match options.get(i) {
            Some(n) => {
                self.at = Some(n.id);
                true
            }
            None => false,
        }
    }

    pub fn ended(&self) -> bool {
        self.at.is_none()
    }

    /// What to show: the current node and its options, one line each.
    /// `line` gives a node's text if it may be shown, else a stand-in is
    /// shown (its line's number and length).
    pub fn panel(
        &self,
        speaker: &dyn Fn(Option<u64>) -> String,
        line: &dyn Fn(&fmt_swtor::cnv::Node) -> String,
    ) -> Vec<String> {
        let Some(n) = self.node() else {
            return vec!["(the conversation has ended: Esc to close)".into()];
        };
        let mut out = vec![format!(
            "[node {}] {}: {}",
            n.id,
            speaker(n.speaker),
            line(n)
        )];
        let options = self.options();
        if options.is_empty() {
            out.push("  Space: end".into());
        } else if self.is_choice() {
            for (i, o) in options.iter().enumerate() {
                out.push(format!("  {}: [node {}] {}", i + 1, o.id, line(o)));
            }
        } else {
            out.push("  Space: continue".into());
        }
        out
    }
}

/// Keys a second in a pan's clip.
pub const PAN_KEYS_PER_SECOND: f32 = 30.0;

/// A conversation's stage, placed in the area: its camera marks, their
/// angles read the stage's own way, relative to `origin`.
#[derive(Debug, Clone, PartialEq)]
pub struct Stage {
    /// The stage object's name (`stg.…`).
    pub name: String,
    /// Where the stage stands in the area, in game space (metres, Z up).
    pub origin: Transform,
    /// How the stage's marks are read: its axes, angle signs and field of
    /// view, settled from the stage's own data (`swtor_prep::conventions`).
    pub conventions: Conventions,
    /// The stage's camera marks, their angles as the stage's reading gives
    /// them.
    pub marks: Vec<FramedCamera>,
}

impl Stage {
    /// Mark `index` as a camera in the area.
    pub fn pose(&self, index: usize) -> CameraPose {
        camera::camera_pose(&self.origin, &self.marks[index].mark, &self.conventions)
    }

    /// The mark a line's instruction names (`CAM2`), by name.
    pub fn mark_named(&self, name: &str) -> Option<usize> {
        self.marks
            .iter()
            .position(|m| m.name.eq_ignore_ascii_case(name))
    }
}

/// One shot of a conversation: a cut to a mark, or a pan between two.
#[derive(Debug, Clone, PartialEq)]
pub enum Shot {
    /// The camera cut to a mark and holds it.
    Cut(CameraPose),
    /// The camera pans to a mark over the clip's length.
    Pan(CameraClip),
}

impl Shot {
    /// Where the camera stands and looks `seconds` into the shot. A pan's
    /// keys are blended as the clip the game plays; past its end it holds
    /// its last key.
    pub fn pose_at(&self, seconds: f32) -> CameraPose {
        match self {
            Shot::Cut(pose) => *pose,
            Shot::Pan(clip) => {
                let t = seconds.clamp(0.0, clip.length.max(0.0));
                let (eye, rotation) = blend(&clip.positions, &clip.orientations, t);
                CameraPose {
                    eye,
                    rotation,
                    field_of_view: clip.field_of_view,
                }
            }
        }
    }
}

/// The eye and turn of a clip at `seconds`: the keys either side of it,
/// blended in a straight line and the short way round.
fn blend(
    positions: &[(f32, [f32; 3])],
    orientations: &[(f32, [f32; 4])],
    seconds: f32,
) -> (V3, Quat) {
    if positions.is_empty() {
        return (V3::ZERO, Quat::IDENTITY);
    }
    let key = |i: usize| {
        let (at, position) = positions[i];
        let rotation = orientations.get(i).map_or(Quat::IDENTITY, |(_, q)| Quat {
            x: q[0],
            y: q[1],
            z: q[2],
            w: q[3],
        });
        (at, V3::from_array(position), rotation)
    };
    let last = positions.len() - 1;
    let i = positions
        .iter()
        .rposition(|(at, _)| *at <= seconds)
        .unwrap_or(0)
        .min(last);
    if i == last {
        let (_, eye, rotation) = key(last);
        return (eye, rotation);
    }
    let (t0, a, qa) = key(i);
    let (t1, b, qb) = key(i + 1);
    let span = (t1 - t0).max(1e-6);
    let f = ((seconds - t0) / span).clamp(0.0, 1.0);
    (a.lerp(b, f), qa.slerp(qb, f))
}

/// Films a conversation from its stage: the mark the camera last cut or
/// panned to, and how many pans it has made.
#[derive(Debug, Clone)]
pub struct Camera {
    pub stage: Stage,
    /// The mark the camera is on, an index into `stage.marks`.
    pub mark: Option<usize>,
    /// Pans made so far, which number the clips they make.
    pub pans: usize,
}

impl Camera {
    pub fn new(stage: Stage) -> Camera {
        Camera {
            stage,
            mark: None,
            pans: 0,
        }
    }

    /// The shot a line's instructions give, from the mark the camera is on,
    /// and what it did. A cut is immediate; a pan goes from the mark the
    /// camera is on to the one named, over the instruction's seconds. A pan
    /// with no earlier mark has nothing to start from, so it cuts to its own
    /// mark instead: a conversation's first instruction can only be a cut.
    pub fn shot_for(&mut self, actions: &[CameraAction]) -> Option<(Shot, String)> {
        let mut out = None;
        for action in actions {
            let Some(index) = action.mark_name().and_then(|n| self.stage.mark_named(n)) else {
                continue;
            };
            let name = self.stage.marks[index].name.clone();
            if action.kind == CameraActionKind::Set {
                self.mark = Some(index);
                let pose = self.stage.pose(index);
                out = Some((Shot::Cut(pose), format!("cut to {name}")));
                continue;
            }
            let (Some(from), Some(seconds)) = (self.mark, action.seconds) else {
                self.mark = Some(index);
                let pose = self.stage.pose(index);
                out = Some((
                    Shot::Cut(pose),
                    format!("cut to {name} (no mark to pan from)"),
                ));
                continue;
            };
            let clip = camera::move_between(
                self.pans,
                &self.stage.origin,
                &self.stage.marks[from].mark,
                &self.stage.marks[index].mark,
                &self.stage.conventions,
                seconds,
                Easing::Smooth,
                PAN_KEYS_PER_SECOND,
            );
            let from_name = self.stage.marks[from].name.clone();
            self.mark = Some(index);
            match clip {
                Some(clip) => {
                    self.pans += 1;
                    out = Some((
                        Shot::Pan(clip),
                        format!("pan {from_name} -> {name} over {seconds:.2} s"),
                    ));
                }
                None => {
                    let pose = self.stage.pose(index);
                    out = Some((
                        Shot::Cut(pose),
                        format!("cut to {name} (past the last clip number)"),
                    ));
                }
            }
        }
        out
    }
}

/// A conversation's stage, placed in the area by the player's own actor
/// mark: the stage's actor mark for the player says where it stands, so
/// undoing that from the player's place gives the stage's origin.
pub fn stage(
    catalog: &PrototypeCatalog,
    install: &tor_vfs::Install,
    conversation: &Conversation,
    place: Placement,
) -> Result<Stage, String> {
    let want = conversation
        .stage
        .as_deref()
        .ok_or("the conversation names no stage")?;
    let (name, decoded) = catalog
        .stage(install, want)
        .ok_or_else(|| format!("no stage matching {want:?} (or no marks in one)"))?;
    let (conventions, findings) = conventions::stage_conventions(&decoded)
        .ok_or_else(|| format!("{name}: no camera framed an actor it has"))?;
    let best = findings
        .best()
        .ok_or_else(|| format!("{name}: no reading of its cameras"))?;
    let known = conventions::Stage::from_stage(&decoded);
    let player = known
        .actors
        .iter()
        .find(|(mark, _)| player_mark(mark))
        .map(|(_, mark)| *mark);
    let Some(player) = player else {
        return Err(format!("{name}: no player mark (PC1) to place it by"));
    };
    let origin = camera::stage_origin(&place, &player, &conventions);
    let marks = known
        .cameras
        .into_iter()
        .map(|camera_mark| FramedCamera {
            mark: conventions::reading_mark(&camera_mark.mark, best),
            ..camera_mark
        })
        .collect();
    Ok(Stage {
        name,
        origin,
        conventions,
        marks,
    })
}

/// Whether an actor mark is the player's: SWTOR stages name it `PC1` (or
/// `PLAYER`). [verify] against a stage whose shot is known.
fn player_mark(name: &str) -> bool {
    let name = name.trim().to_ascii_uppercase();
    name == "PLAYER" || name.starts_with("PC")
}

#[cfg(test)]
mod tests {
    use super::*;
    use fmt_swtor::cnv::{Node, QuestCondition};
    use fmt_swtor::gom::fields::{Field, Fields, Value};
    use fmt_swtor::qst::{Branch, Step, Task};
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU64, Ordering};
    use tor_vfs::{Install, hash, myp};

    fn fields(values: Vec<(u64, Value)>) -> Fields {
        Fields {
            header_ids: vec![],
            class: 0,
            fields: values
                .into_iter()
                .map(|(id, value)| Field { id, kind: 0, value })
                .collect(),
        }
    }

    #[test]
    fn a_short_name_finds_records_by_its_last_part() {
        let mut catalog = PrototypeCatalog::default();
        for (name, hash) in [
            ("npc.companion.generic.c2n2", 1),
            ("npp.companion.generic.c2n2", 2),
            ("npc.companion.generic.c2n2_variant", 3),
        ] {
            catalog.by_name.insert(name.into(), hash);
        }
        assert_eq!(
            catalog.names_ending_with("c2n2"),
            ["npc.companion.generic.c2n2", "npp.companion.generic.c2n2"]
        );
        assert_eq!(catalog.names_ending_with(" C2N2 ").len(), 2);
        assert!(
            catalog.names_ending_with("c2").is_empty(),
            "the last part is matched whole, not as a prefix"
        );
    }

    #[test]
    fn spawn_rows_read_object_and_map_entries() {
        let object = Value::Object(vec![
            Field {
                id: SPAWNED_FQN,
                kind: 0,
                value: Value::Str("npc.crew".into()),
            },
            Field {
                id: SPAWNED_ID,
                kind: 0,
                value: Value::Ref(0xe000_0000_0000_00aa),
            },
        ]);
        let map = Value::Map(vec![(
            Value::Int(SPAWNED_FQN as i64),
            Value::Str("npc.other".into()),
        )]);
        assert_eq!(
            object_field(&object, SPAWNED_FQN).and_then(as_text),
            Some("npc.crew")
        );
        assert_eq!(
            object_field(&object, SPAWNED_ID).and_then(as_id),
            Some(0xe000_0000_0000_00aa)
        );
        assert_eq!(
            object_field(&map, SPAWNED_FQN).and_then(as_text),
            Some("npc.other")
        );
        assert_eq!(rows(&Value::List(vec![object, map])).len(), 2);
    }

    fn object(values: Vec<(u64, Value)>) -> Value {
        Value::Object(
            values
                .into_iter()
                .map(|(id, value)| Field { id, kind: 0, value })
                .collect(),
        )
    }

    struct FixtureSource {
        by_name: HashMap<String, Fields>,
        by_id: HashMap<u64, (String, Fields)>,
    }

    impl PrototypeSource for FixtureSource {
        fn fields_by_name(&self, name: &str) -> Result<Fields, String> {
            self.by_name
                .get(name)
                .cloned()
                .ok_or_else(|| format!("no fixture {name}"))
        }

        fn fields_and_name_by_id(&self, id: u64) -> Result<(String, Fields), String> {
            self.by_id
                .get(&id)
                .cloned()
                .ok_or_else(|| format!("no fixture id {id:#x}"))
        }
    }

    fn fixture_conversation() -> Fields {
        fields(vec![
            (
                fmt_swtor::cnv::NODES,
                Value::Map(vec![(
                    Value::Int(1),
                    Value::Object(vec![
                        Field {
                            id: fmt_swtor::cnv::NODE_ID,
                            kind: 0,
                            value: Value::Int(1),
                        },
                        Field {
                            id: fmt_swtor::cnv::NEXT,
                            kind: 0,
                            value: Value::List(vec![]),
                        },
                    ]),
                )]),
            ),
            (
                fmt_swtor::cnv::ROOT,
                Value::Object(vec![Field {
                    id: fmt_swtor::cnv::NEXT,
                    kind: 0,
                    value: Value::List(vec![Value::Int(1)]),
                }]),
            ),
        ])
    }

    fn spawner_row(record: &str, id: u64) -> Value {
        object(vec![
            (SPAWNED_FQN, Value::Str(record.into())),
            (SPAWNED_ID, Value::Ref(id)),
        ])
    }

    fn encounter_fields(slot: &str, spawner: &str) -> Fields {
        fields(vec![(
            ENCOUNTER_SPAWNERS,
            Value::Map(vec![(Value::Str(slot.into()), Value::Str(spawner.into()))]),
        )])
    }

    fn fixture() -> FixtureSource {
        let conversation = fixture_conversation();
        let npc_id = 0xe000_0000_0000_0101;
        let conversation_id = 0xe000_0000_0000_0201;
        let placeable_id = 0xe000_0000_0000_0102;
        let direct_placeable_id = 0xe000_0000_0000_0103;
        let program_id = 0xe000_0000_0000_0202;
        let action = object(vec![
            (HYD_ACTION, Value::Str("Play Conversation".into())),
            (HYD_ARGUMENT, Value::Str("cnv.ship.placeable".into())),
        ]);
        let program = fields(vec![(
            HYD_EVENTS,
            Value::Map(vec![(
                Value::Str("On Use".into()),
                object(vec![(
                    HYD_EVENT_GROUPS,
                    Value::List(vec![object(vec![(
                        HYD_GROUP_ACTIONS,
                        Value::List(vec![action]),
                    )])]),
                )]),
            )]),
        )]);
        let mut by_name = HashMap::new();
        by_name.insert(
            "enc.ship.crew".into(),
            encounter_fields("CREW", "spn.ship.crew"),
        );
        by_name.insert(
            "spn.ship.crew".into(),
            fields(vec![(
                SPAWNER_ROWS,
                Value::List(vec![spawner_row("npc.ship.crew", npc_id)]),
            )]),
        );
        by_name.insert(
            "enc.ship.placeable".into(),
            encounter_fields("SHOP", "spn.ship.placeable"),
        );
        by_name.insert(
            "spn.ship.placeable".into(),
            fields(vec![(
                SPAWNER_ROWS,
                Value::List(vec![spawner_row("plc.ship.placeable", placeable_id)]),
            )]),
        );
        by_name.insert("cnv.ship.placeable".into(), conversation.clone());
        by_name.insert(
            "enc.ship.direct".into(),
            encounter_fields("DIRECT", "spn.ship.direct"),
        );
        by_name.insert(
            "spn.ship.direct".into(),
            fields(vec![(
                SPAWNER_ROWS,
                Value::List(vec![spawner_row("plc.ship.direct", direct_placeable_id)]),
            )]),
        );
        by_name.insert("cnv.ship.direct".into(), conversation.clone());
        let mut by_id = HashMap::new();
        by_id.insert(
            npc_id,
            (
                "npc.ship.crew".into(),
                fields(vec![(NPC_CONVERSATION, Value::Ref(conversation_id))]),
            ),
        );
        by_id.insert(
            conversation_id,
            ("cnv.ship.crew".into(), conversation.clone()),
        );
        by_id.insert(
            placeable_id,
            (
                "plc.ship.placeable".into(),
                fields(vec![(PLACEABLE_PROGRAM, Value::Ref(program_id))]),
            ),
        );
        by_id.insert(program_id, ("hyd.ship.placeable".into(), program));
        by_id.insert(
            direct_placeable_id,
            (
                "plc.ship.direct".into(),
                fields(vec![(
                    PLACEABLE_CONVERSATION,
                    Value::Str("cnv.ship.direct".into()),
                )]),
            ),
        );
        FixtureSource { by_name, by_id }
    }

    struct TempDir(PathBuf);

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    static NEXT_TEMP: AtomicU64 = AtomicU64::new(0);

    fn temp_install(bucket: &[u8]) -> (TempDir, Install) {
        let path = std::env::temp_dir().join(format!(
            "openhero-talk-{}-{}",
            std::process::id(),
            NEXT_TEMP.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(path.join("Assets")).unwrap();
        let hash = hash::file_hash("/resources/test/bucket.pbuk");
        std::fs::write(
            path.join("Assets/test_1.tor"),
            myp::build(&[(hash, bucket, false)]),
        )
        .unwrap();
        let mut install = Install::open(&path).unwrap();
        install.set_override_dir(None);
        (TempDir(path), install)
    }

    /// A bucket's bytes around already-built records.
    fn bucket_of(records: &[Vec<u8>]) -> Vec<u8> {
        let mut bucket = b"PBUK".to_vec();
        bucket.extend(2u16.to_le_bytes());
        bucket.extend(5u16.to_le_bytes());
        bucket.extend(12u32.to_le_bytes());
        bucket.extend(b"DBLB");
        bucket.extend(2u32.to_le_bytes());
        bucket.extend(0u32.to_le_bytes());
        bucket.extend(0u32.to_le_bytes());
        bucket.extend(b"DBLB");
        bucket.extend(2u32.to_le_bytes());
        for record in records {
            bucket.extend(record);
            // Aligned from where the records start (36), as in real buckets.
            while !(bucket.len() - 36).is_multiple_of(8) {
                bucket.push(0);
            }
        }
        bucket.extend(0u32.to_le_bytes());
        bucket
    }

    /// One bucket record: its id, its name at 40, and its fields as the game
    /// stores them, from the record's data offset on.
    fn bucket_record(id: u64, name: &str, fields: &Fields) -> Vec<u8> {
        const NAME_AT: usize = 40;
        let data_at = NAME_AT + name.len() + 1;
        let mut record = vec![0; NAME_AT];
        record[8..16].copy_from_slice(&id.to_le_bytes());
        record[16..18].copy_from_slice(&15u16.to_le_bytes());
        record[18..20].copy_from_slice(&(data_at as u16).to_le_bytes());
        record[20..22].copy_from_slice(&(NAME_AT as u16).to_le_bytes());
        record.extend(name.as_bytes());
        record.push(0);
        let stream = field_stream(fields, data_at);
        record.extend(miniz_oxide::deflate::compress_to_vec_zlib(&stream, 6));
        let len = record.len() as u32;
        record[0..4].copy_from_slice(&len.to_le_bytes());
        record
    }

    /// A bucket with an empty, valid field stream per record. The point is
    /// the record's full name and id, not its decoded fields.
    fn empty_bucket(records: &[(u64, &str)]) -> Vec<u8> {
        let empty = Fields {
            header_ids: vec![],
            class: 0,
            fields: vec![],
        };
        let built: Vec<Vec<u8>> = records
            .iter()
            .map(|(id, name)| bucket_record(*id, name, &empty))
            .collect();
        bucket_of(&built)
    }

    /// A record's field stream as the game stores it: padding up to where the
    /// stream sits in its record, its class, its field count, then the fields
    /// with their ids as differences (none of these carry header ids).
    fn field_stream(fields: &Fields, data_at: usize) -> Vec<u8> {
        let mut out = vec![0; (8 - data_at % 8) % 8];
        number(&mut out, fields.class);
        stream_fields(&mut out, &fields.fields);
        out
    }

    /// The field count, then each field's id (a difference from the last),
    /// its type byte and its value. Ids go out in order, as the reader reads
    /// them.
    fn stream_fields(out: &mut Vec<u8>, fields: &[Field]) {
        let mut ordered: Vec<&Field> = fields.iter().collect();
        ordered.sort_by_key(|field| field.id);
        number(out, ordered.len() as i64);
        let mut previous = 0;
        for field in ordered {
            number(out, (field.id - previous) as i64);
            previous = field.id;
            out.push(kind_of(&field.value));
            stream_value(out, &field.value);
        }
    }

    /// The type byte the reader expects for a value.
    fn kind_of(value: &Value) -> u8 {
        match value {
            Value::Ref(_) => 1,
            Value::Int(_) => 2,
            Value::Bool(_) => 3,
            Value::Float(_) => 4,
            Value::Enum(_) => 5,
            Value::Str(_) => 6,
            Value::List(_) => 7,
            Value::Map(_) => 8,
            Value::Object(_) => 9,
            Value::Ref2(_) => 0x0f,
            Value::Vec3(_) => 0x12,
            Value::Time(_) => 0x14,
        }
    }

    /// A number as the stream stores it: one byte below 0xc0, else a lead byte
    /// and its big-endian magnitude.
    fn number(out: &mut Vec<u8>, n: i64) {
        let magnitude = n.unsigned_abs();
        let len = (64 - magnitude.leading_zeros() as usize).div_ceil(8);
        if n >= 0 && magnitude < 0xc0 {
            out.push(magnitude as u8);
            return;
        }
        out.push(if n < 0 { 0xbf + len } else { 0xc7 + len } as u8);
        out.extend_from_slice(&magnitude.to_be_bytes()[8 - len..]);
    }

    /// A value's bytes after its type byte (for list and map elements, whose
    /// type is written once for the whole shape).
    fn stream_value(out: &mut Vec<u8>, value: &Value) {
        match value {
            Value::Ref(id) | Value::Ref2(id) => number(out, *id as i64),
            Value::Int(i) | Value::Enum(i) | Value::Time(i) => number(out, *i),
            Value::Bool(b) => out.push(*b as u8),
            Value::Float(f) => out.extend_from_slice(&f.to_le_bytes()),
            Value::Vec3(v) => {
                for x in v {
                    out.extend_from_slice(&x.to_le_bytes());
                }
            }
            Value::Str(s) => {
                number(out, s.len() as i64);
                out.extend_from_slice(s.as_bytes());
            }
            Value::List(items) => {
                out.push(items.first().map_or(2, kind_of));
                number(out, items.len() as i64);
                number(out, items.len() as i64);
                for (i, item) in items.iter().enumerate() {
                    number(out, i as i64);
                    stream_value(out, item);
                }
            }
            Value::Map(entries) => {
                let (key, value) = match entries.first() {
                    Some((key, value)) => (kind_of(key), kind_of(value)),
                    None => (6, 2),
                };
                out.push(key);
                out.push(value);
                number(out, entries.len() as i64);
                number(out, entries.len() as i64);
                for (k, v) in entries {
                    if key == 6 {
                        out.push(0); // string keys carry a prefix byte
                    }
                    stream_value(out, k);
                    stream_value(out, v);
                }
            }
            Value::Object(fields) => {
                out.push(0); // marker byte
                stream_fields(out, fields);
            }
        }
    }

    #[test]
    fn prototype_catalog_indexes_full_names_and_ids_in_buckets() {
        let spn = "spn.location.ship.generic.c2n2";
        let npc = "npc.alliance.c2n2";
        let plc = "plc.generic.social.chair_rep_ship_01_sit_normal";
        let enc = "enc.location.ship.jedi_knight.enc_c2n2";
        let stg = "stg.location.ship.c2n2";
        let bucket = empty_bucket(&[(10, spn), (11, npc), (12, plc), (13, enc), (14, stg)]);
        let (_dir, install) = temp_install(&bucket);
        let catalog = PrototypeCatalog::new(&install);
        for name in [spn, npc, plc, enc, stg] {
            assert!(
                catalog.fields_by_name(&install, name).is_ok(),
                "missing bucket object {name}"
            );
        }
        assert_eq!(catalog.fields_and_name_by_id(&install, 11).unwrap().0, npc);
    }

    #[test]
    fn the_catalog_resolves_a_conversation_s_quests_and_speakers() {
        use fmt_swtor::cnv::{LINE, LINE_STRING, LINE_TABLE};
        use fmt_swtor::qst::{BRANCH_NUMBER, BRANCHES, STEPS};
        let quest_id = 21;
        let speaker_id = 22;
        let quest = fields(vec![(
            BRANCHES,
            Value::List(vec![object(vec![
                (BRANCH_NUMBER, Value::Int(5)),
                (STEPS, Value::List(vec![])),
            ])]),
        )]);
        let speaker = fields(vec![(
            LINE,
            Value::Map(vec![(
                Value::Str("npc".into()),
                object(vec![
                    (LINE_TABLE, Value::Str("str.npc".into())),
                    (LINE_STRING, Value::Int(7)),
                ]),
            )]),
        )]);
        let bucket = bucket_of(&[
            bucket_record(quest_id, "qst.location.ship.c2n2", &quest),
            bucket_record(speaker_id, "npc.alliance.c2n2", &speaker),
        ]);
        let (_dir, install) = temp_install(&bucket);
        let catalog = PrototypeCatalog::new(&install);
        let objects = catalog.objects(&install, &[quest_id, speaker_id, 999]);
        assert_eq!(objects.names[&quest_id], "qst.location.ship.c2n2");
        assert_eq!(objects.names[&speaker_id], "npc.alliance.c2n2");
        assert!(!objects.names.contains_key(&999), "an id no bucket holds");
        assert_eq!(objects.display[&speaker_id], ("str.npc".to_string(), 7));
        assert_eq!(objects.quests[&quest_id].branches.len(), 1);
        assert_eq!(objects.quests[&quest_id].branches[0].number, 5);
        assert_eq!(
            catalog.name_by_id(&install, speaker_id).as_deref(),
            Some("npc.alliance.c2n2")
        );
    }

    #[test]
    fn a_full_spawner_fqn_reaches_its_npc_conversation() {
        let npc_id = 0xe000_0000_0000_0101;
        let conversation_id = 0xe000_0000_0000_0201;
        let mut by_name = HashMap::new();
        by_name.insert(
            "spn.location.ship.generic.c2n2".into(),
            fields(vec![(
                SPAWNER_ROWS,
                Value::List(vec![spawner_row("npc.alliance.c2n2", npc_id)]),
            )]),
        );
        by_name.insert(
            "npc.alliance.c2n2".into(),
            fields(vec![(NPC_CONVERSATION, Value::Ref(conversation_id))]),
        );
        let source = FixtureSource {
            by_name,
            by_id: HashMap::new(),
        };
        let spawner = Spawner {
            name: "c2n2".into(),
            path: "\\spn\\location\\ship\\generic\\c2n2.spn_c".into(),
            fqn: "spn.location.ship.generic.c2n2".into(),
            kind: SpawnerKind::Creature,
            encounter: None,
            position: [0.0; 3],
            rotation: bevy::math::Quat::IDENTITY,
        };
        assert_eq!(
            conversation_spec_for_spawner_from(&source, &spawner).unwrap(),
            format!("{conversation_id:016x}")
        );
    }

    fn fixture_spawner(kind: SpawnerKind, encounter: &str, slot: &str) -> Spawner {
        Spawner {
            name: "fixture".into(),
            path: "\\fixture.spn".into(),
            fqn: encounter.into(),
            kind,
            encounter: Some(crate::model::EncounterSlot {
                fqn: encounter.into(),
                slot: slot.into(),
            }),
            position: [0.0; 3],
            rotation: bevy::math::Quat::IDENTITY,
        }
    }

    #[test]
    fn encounter_slot_chain_reaches_the_npc_conversation() {
        let source = fixture();
        let spawner = fixture_spawner(SpawnerKind::Creature, "enc.ship.crew", "CREW");
        let (name, conversation) = conversation_for_spawner_from(&source, &spawner).unwrap();
        assert_eq!(name, "cnv.ship.crew");
        assert_eq!(conversation.nodes.len(), 1);
    }

    #[test]
    fn encounter_slot_chain_reaches_a_placeable_hydra_conversation() {
        let source = fixture();
        let spawner = fixture_spawner(SpawnerKind::Placeable, "enc.ship.placeable", "SHOP");
        let (name, conversation) = conversation_for_spawner_from(&source, &spawner).unwrap();
        assert_eq!(name, "cnv.ship.placeable");
        assert_eq!(conversation.nodes.len(), 1);
    }

    #[test]
    fn encounter_slot_chain_reaches_a_placeable_direct_conversation() {
        let source = fixture();
        let spawner = fixture_spawner(SpawnerKind::Placeable, "enc.ship.direct", "DIRECT");
        let (name, conversation) = conversation_for_spawner_from(&source, &spawner).unwrap();
        assert_eq!(name, "cnv.ship.direct");
        assert_eq!(conversation.nodes.len(), 1);
    }

    #[test]
    fn a_guarded_placeable_conversation_is_reported_as_dynamic() {
        let placeable_id = 0xe000_0000_0000_0104;
        let program_id = 0xe000_0000_0000_0204;
        let guarded = |spec: &str| {
            let action = object(vec![
                (HYD_ACTION, Value::Str("Play Conversation".into())),
                (HYD_ARGUMENT, Value::Str(spec.into())),
            ]);
            object(vec![
                (
                    HYD_GROUP_CONDITION,
                    object(vec![(HYD_GUARDS[0], Value::List(vec![Value::Int(1)]))]),
                ),
                (HYD_GROUP_ACTIONS, Value::List(vec![action])),
            ])
        };
        let on_use = object(vec![(
            HYD_EVENT_GROUPS,
            Value::List(vec![
                guarded("cnv.ship.dynamic.a"),
                guarded("cnv.ship.dynamic.b"),
                guarded("cnv.ship.dynamic.a"),
            ]),
        )]);
        let program = fields(vec![(
            HYD_EVENTS,
            Value::Map(vec![(Value::Str("On Use".into()), on_use)]),
        )]);
        let mut by_name = HashMap::new();
        by_name.insert(
            "spn.ship.dynamic".into(),
            fields(vec![(
                SPAWNER_ROWS,
                Value::List(vec![spawner_row("plc.ship.dynamic", placeable_id)]),
            )]),
        );
        let mut by_id = HashMap::new();
        by_id.insert(
            placeable_id,
            (
                "plc.ship.dynamic".into(),
                fields(vec![(PLACEABLE_PROGRAM, Value::Ref(program_id))]),
            ),
        );
        by_id.insert(program_id, ("hyd.ship.dynamic".into(), program));
        let source = FixtureSource { by_name, by_id };
        let spawner = Spawner {
            name: "dynamic".into(),
            path: "\\spn\\ship\\dynamic.spn_p".into(),
            fqn: "spn.ship.dynamic".into(),
            kind: SpawnerKind::Placeable,
            encounter: None,
            position: [0.0; 3],
            rotation: bevy::math::Quat::IDENTITY,
        };
        let error = conversation_for_spawner_from(&source, &spawner).unwrap_err();
        assert!(
            error.contains("dynamic conversation: 2 conditional Play Conversation choices"),
            "unexpected error: {error}"
        );
        assert!(
            error.contains("cnv.ship.dynamic.a, cnv.ship.dynamic.b"),
            "unexpected error: {error}"
        );
        assert!(
            error.contains("game-state selection required"),
            "unexpected error: {error}"
        );
    }

    #[test]
    fn an_encounter_slot_with_no_mapping_is_an_error() {
        let source = fixture();
        let spawner = fixture_spawner(SpawnerKind::Creature, "enc.ship.crew", "MISSING");
        let error = conversation_spec_for_spawner_from(&source, &spawner).unwrap_err();
        assert!(
            error.contains("no spawner for slot MISSING"),
            "unexpected error: {error}"
        );
    }

    #[test]
    fn hydra_actions_find_a_conversation_and_skip_guarded_groups() {
        let action = object(vec![
            (HYD_ACTION, Value::Str("Play Conversation".into())),
            (HYD_ARGUMENT, Value::Str("cnv.ship.crew".into())),
        ]);
        let group = object(vec![(HYD_GROUP_ACTIONS, Value::List(vec![action.clone()]))]);
        let event = object(vec![(HYD_EVENT_GROUPS, Value::List(vec![group]))]);
        let mut found = vec![];
        unguarded_actions(&event, &mut found);
        assert_eq!(found.len(), 1);

        let guarded = object(vec![
            (
                HYD_GROUP_CONDITION,
                object(vec![(HYD_GUARDS[0], Value::List(vec![Value::Int(1)]))]),
            ),
            (HYD_GROUP_ACTIONS, Value::List(vec![action])),
        ]);
        let event = object(vec![(HYD_EVENT_GROUPS, Value::List(vec![guarded]))]);
        let mut found = vec![];
        unguarded_actions(&event, &mut found);
        assert!(found.is_empty());
    }

    #[test]
    fn a_conversation_link_wins_over_a_conversation_name() {
        let npc = fields(vec![
            (NPC_CONVERSATION, Value::Ref(0xe000_0000_0000_00bb)),
            (CONVERSATION_NAME, Value::Str("cnv.other.name".into())),
        ]);
        assert_eq!(
            conversation_specs(&npc),
            ["e0000000000000bb".to_string(), "cnv.other.name".to_string()]
        );
        let named = fields(vec![(
            CONVERSATION_NAME,
            Value::Str("cnv.ship.crew".into()),
        )]);
        assert_eq!(conversation_specs(&named), ["cnv.ship.crew".to_string()]);
    }

    #[test]
    fn the_log_picks_the_start() {
        let quest_id = 0xe000_0000_0000_00aa;
        let step = |number, state| Step {
            number,
            tasks: vec![Task {
                id: None,
                state: Some(state),
            }],
        };
        let quest = Quest {
            branches: vec![Branch {
                number: 1,
                steps: vec![step(1, 10), step(2, 20)],
            }],
        };
        let conv = Conversation {
            nodes: vec![
                Node {
                    id: 1,
                    plain_start: true,
                    ..Default::default()
                },
                Node {
                    id: 2,
                    quests: vec![QuestCondition {
                        quest: quest_id,
                        flag: None,
                        steps: vec![20],
                    }],
                    ..Default::default()
                },
            ],
            links: vec![],
            root: vec![1, 2],
            ..Default::default()
        };
        let quests = HashMap::from([(quest_id, quest)]);
        let mut log = sim::quests::Log::default();
        assert_eq!(quests_checked(&conv), [quest_id]);
        assert_eq!(
            start(&conv, &quests, &log),
            Some(1),
            "no quest: the plain start"
        );
        log.take(quest_id);
        assert_eq!(
            start(&conv, &quests, &log),
            Some(1),
            "step 1 is not the one"
        );
        log.set_step(quest_id, 2);
        assert_eq!(
            start(&conv, &quests, &log),
            Some(2),
            "step 2 opens the main node"
        );
    }

    fn talk() -> Conversation {
        let npc = Some(0xe000_0000_0000_0001);
        let node = |id, next: &[i64], speaker| Node {
            id,
            next: next.to_vec(),
            speaker,
            ..Default::default()
        };
        Conversation {
            // 1 (npc) -> choices 2, 3 (player); 2 -> 4 (npc); 3 -> link 9 -> 4.
            nodes: vec![
                node(1, &[2, 3], npc),
                node(2, &[4], None),
                node(3, &[9], None),
                node(4, &[], npc),
            ],
            links: vec![(9, 4)],
            root: vec![1],
            ..Default::default()
        }
    }

    #[test]
    fn wheel_text_stays_short_and_whole_worded() {
        assert_eq!(wheel_text("I should go."), "I should go.");
        assert_eq!(
            wheel_text("Welcome back, traveller. The engines are warm."),
            "Welcome back, traveller. The…"
        );
        assert_eq!(wheel_text("one\n  two"), "one two");
        assert!(wheel_text(&"word ".repeat(20)).ends_with('…'));
    }

    #[test]
    fn walking_through_choices_and_links() {
        let mut w = Walk::new(talk(), 1);
        assert!(w.is_choice());
        assert_eq!(w.options().iter().map(|n| n.id).collect::<Vec<_>>(), [2, 3]);
        assert!(!w.pick(5), "no fifth option");
        assert!(w.pick(1));
        assert_eq!(w.at, Some(3));
        // The player's line leads, through link 9, to node 4.
        assert!(!w.is_choice());
        assert!(w.pick(0));
        assert_eq!(w.at, Some(4));
        assert!(w.options().is_empty());
        assert!(w.pick(0));
        assert!(w.ended());
    }

    #[test]
    fn the_panel_shows_nodes_and_choices() {
        let w = Walk::new(talk(), 1);
        let speaker = |s: Option<u64>| {
            if s.is_some() {
                "npc".into()
            } else {
                "you".into()
            }
        };
        let line = |n: &Node| format!("line of node {}", n.id);
        assert_eq!(
            w.panel(&speaker, &line),
            [
                "[node 1] npc: line of node 1",
                "  1: [node 2] line of node 2",
                "  2: [node 3] line of node 3",
            ]
        );
    }

    #[test]
    fn a_silent_player_node_is_not_a_choice() {
        let npc = Some(0xe000_0000_0000_0001);
        let conv = Conversation {
            nodes: vec![
                Node {
                    id: 1,
                    next: vec![2],
                    speaker: npc,
                    ..Default::default()
                },
                // The player's turn, but nothing to say: no line.
                Node {
                    id: 2,
                    next: vec![3],
                    speaker: None,
                    ..Default::default()
                },
                Node {
                    id: 3,
                    speaker: None,
                    line: Some(("str.cnv.t".into(), 1)),
                    ..Default::default()
                },
            ],
            links: vec![],
            root: vec![1],
            ..Default::default()
        };
        let mut w = Walk::new(conv, 1);
        assert!(!w.is_choice(), "one silent player node: Space continues");
        assert!(w.pick(0));
        assert!(
            w.is_choice(),
            "one spoken player line: still the player's to pick"
        );
    }

    /// A stage with two camera marks, for filming without an install.
    fn two_cameras() -> Stage {
        use swtor_prep::camera::CameraMark;
        let mark = |name: &str, position: [f32; 3], yaw: f32| FramedCamera {
            name: name.into(),
            mark: CameraMark {
                position: V3::from_array(position),
                angles: [0.0, yaw, 0.0],
                field_of_view: 20.0,
            },
            frames: vec![],
        };
        Stage {
            name: "stg.test".into(),
            origin: Transform::IDENTITY,
            conventions: Conventions::GUESS,
            marks: vec![
                mark("CAM1", [0.0, 0.0, 1.6], 0.0),
                mark("CAM2", [2.0, 0.0, 1.6], 90.0),
            ],
        }
    }

    fn instruction(
        kind: CameraActionKind,
        mark: &str,
        seconds: Option<f32>,
    ) -> CameraAction {
        CameraAction {
            field: 1,
            kind,
            mark: Some(mark.into()),
            mark_ref: None,
            seconds,
            numbers: vec![],
        }
    }

    #[test]
    fn a_line_cuts_to_its_mark_then_pans_from_it() {
        let mut camera = Camera::new(two_cameras());
        let (shot, what) = camera
            .shot_for(&[instruction(CameraActionKind::Set, "CAM1", None)])
            .expect("a cut");
        assert!(matches!(shot, Shot::Cut(_)), "{what}");
        assert_eq!(camera.mark, Some(0));
        let (shot, what) = camera
            .shot_for(&[instruction(CameraActionKind::Move, "CAM2", Some(2.0))])
            .expect("a pan");
        let Shot::Pan(_) = &shot else {
            panic!("a move pans: {what}")
        };
        assert_eq!(camera.mark, Some(1));
        assert_eq!(camera.pans, 1);
        // Halfway through a smooth pan of two seconds, the eye is halfway
        // between the two marks (smoothstep(0.5) is 0.5).
        let from = camera.stage.pose(0);
        let to = camera.stage.pose(1);
        let mid = shot.pose_at(1.0);
        let half = from.eye.lerp(to.eye, 0.5);
        assert!(
            swtor_prep::math::close_v3(mid.eye, half, 1e-3),
            "{:?} vs {:?}",
            mid.eye,
            half
        );
        // Past its end the pan holds its last key.
        let end = shot.pose_at(9.0);
        assert!(swtor_prep::math::close_v3(end.eye, to.eye, 1e-3));
    }

    #[test]
    fn a_pan_with_no_mark_to_start_from_cuts() {
        let mut camera = Camera::new(two_cameras());
        let (shot, what) = camera
            .shot_for(&[instruction(CameraActionKind::Move, "CAM2", Some(1.0))])
            .expect("a shot");
        assert!(matches!(shot, Shot::Cut(_)), "{what}");
        assert_eq!(camera.mark, Some(1));
        assert_eq!(camera.pans, 0, "no clip was made");
    }

    #[test]
    fn an_instruction_naming_no_mark_of_the_stage_has_no_shot() {
        let mut camera = Camera::new(two_cameras());
        assert!(
            camera
                .shot_for(&[instruction(CameraActionKind::Set, "CAM9", None)])
                .is_none()
        );
        assert_eq!(camera.mark, None);
    }

    #[test]
    fn the_player_mark_is_the_pc_one() {
        assert!(player_mark("PC1"));
        assert!(player_mark("player"));
        assert!(!player_mark("NPC1"));
        assert!(!player_mark("CAM1"));
    }
}
