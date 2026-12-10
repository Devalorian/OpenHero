//! Ability metadata, kit/weapon loading, background asset builders, and FX audio.

use super::*;

/// The on-screen names of the abilities the armory read, by id, so the log
/// and the bar can name a real ability.
pub(crate) static ABILITY_NAMES: std::sync::Mutex<
    Option<std::collections::HashMap<AbilityId, String>>,
> = std::sync::Mutex::new(None);

/// The game's own English name for each ability read, filled once by
/// [`arm`]. A name missing here falls back to the record name, tidied.
pub(crate) static GAME_NAMES: std::sync::Mutex<
    Option<std::collections::HashMap<AbilityId, String>>,
> = std::sync::Mutex::new(None);
/// Incremented whenever `GAME_NAMES`, `GAME_DESCRIPTIONS`, `ABILITY_ICONS`, or
/// `GAME_DESC_TOKENS` is updated so `flash_feed`'s bar cache invalidates cleanly
/// once background ability loading finishes.
pub(crate) static ABILITY_META_EPOCH: std::sync::atomic::AtomicU64 =
    std::sync::atomic::AtomicU64::new(0);

/// The game's own English tooltip description for each ability read, filled
/// once by [`arm`] from `str.abl` variant 1.
pub(crate) static GAME_DESCRIPTIONS: std::sync::Mutex<
    Option<std::collections::HashMap<AbilityId, String>>,
> = std::sync::Mutex::new(None);

/// Each read ability's icon, a file name in `/resources/gfx/icons/`, filled
/// by [`add_kit`] for the SWTOR HUD's bar.
pub(crate) static ABILITY_ICONS: std::sync::Mutex<
    Option<std::collections::HashMap<AbilityId, String>>,
> = std::sync::Mutex::new(None);

/// Parsed `ablDescriptionTokens` per ability, filled by [`add_kit`].
pub(crate) static GAME_DESC_TOKENS: std::sync::Mutex<
    Option<std::collections::HashMap<AbilityId, Vec<swtor_world::abilities::DescriptionToken>>>,
> = std::sync::Mutex::new(None);

pub(crate) fn desc_tokens_of(id: AbilityId) -> Vec<swtor_world::abilities::DescriptionToken> {
    GAME_DESC_TOKENS
        .lock()
        .ok()
        .and_then(|map| map.as_ref().and_then(|m| m.get(&id).cloned()))
        .unwrap_or_default()
}

pub(crate) fn icon_of(id: AbilityId) -> Option<String> {
    ABILITY_ICONS
        .lock()
        .ok()
        .and_then(|icons| icons.as_ref().and_then(|i| i.get(&id).cloned()))
}

pub(crate) fn game_name(id: AbilityId) -> Option<String> {
    GAME_NAMES
        .lock()
        .ok()
        .and_then(|names| names.as_ref().and_then(|n| n.get(&id).cloned()))
}

pub(crate) fn game_description(id: AbilityId) -> String {
    GAME_DESCRIPTIONS
        .lock()
        .ok()
        .and_then(|descs| descs.as_ref().and_then(|d| d.get(&id).cloned()))
        .unwrap_or_default()
}

pub(crate) fn remember_name(id: AbilityId, label: String) {
    if let Ok(mut names) = ABILITY_NAMES.lock() {
        names.get_or_insert_with(Default::default).insert(id, label);
    }
    // The effect text and bar caches keep what they formatted, so a new name
    // has to invalidate them.
    ABILITY_META_EPOCH.fetch_add(1, std::sync::atomic::Ordering::Release);
}

/// An effect's name, tooltip and icon, formatted once per ability and kept
/// until the ability tables change, so the per-frame HUD feed hands out
/// references instead of formatting text and locking the tables again.
#[derive(Clone)]
pub(crate) struct EffectText {
    pub(crate) name: std::sync::Arc<str>,
    pub(crate) description: std::sync::Arc<str>,
    pub(crate) icon: std::sync::Arc<str>,
}

thread_local! {
    static EFFECT_TEXT: std::cell::RefCell<(u64, std::collections::HashMap<u64, EffectText>)> =
        std::cell::RefCell::new((u64::MAX, std::collections::HashMap::new()));
}

pub(crate) fn effect_text(id: AbilityId) -> EffectText {
    EFFECT_TEXT.with(|cell| {
        let mut cache = cell.borrow_mut();
        let epoch = ABILITY_META_EPOCH.load(std::sync::atomic::Ordering::Acquire);
        if cache.0 != epoch {
            cache.1.clear();
            cache.0 = epoch;
        }
        cache
            .1
            .entry(id.0)
            .or_insert_with(|| EffectText {
                name: name_of(id).into(),
                description: game_description(id).into(),
                icon: icon_of(id).unwrap_or_default().into(),
            })
            .clone()
    })
}

pub(crate) fn name_of(a: AbilityId) -> String {
    if let Some(name) = ABILITY_NAMES
        .lock()
        .ok()
        .and_then(|names| names.as_ref().and_then(|n| n.get(&a).cloned()))
    {
        return name;
    }
    DEMO_SLOTS
        .iter()
        .chain(&[BASIC_ATTACK, FOE_SLASH, FOE_HEAVY, FOE_BOLT, FOE_ZAP])
        .find(|n| ability(n) == a)
        .map_or_else(|| format!("{:x}", a.0), |n| n.to_string())
}

/// Names, tooltips and icons for a kit's buffs and debuffs, from the
/// install's string tables: the HUD's effect trays and the combat log read
/// them by the aura's id as they do an ability's.
pub(crate) fn register_aura_texts(
    install: &tor_vfs::Install,
    texts: &[swtor_world::auras::AuraText],
) {
    if texts.is_empty() {
        return;
    }
    let lang = active_lang();
    let name_refs: Vec<_> = texts
        .iter()
        .filter_map(|t| t.name.clone().map(|r| (t.id, r)))
        .collect();
    let desc_refs: Vec<_> = texts
        .iter()
        .filter_map(|t| t.description.clone().map(|r| (t.id, r)))
        .collect();
    let names = swtor_world::abilities::localized_names(install, &lang, &name_refs);
    let descs = swtor_world::abilities::localized_names(install, &lang, &desc_refs);
    for t in texts {
        remember_name(
            t.id,
            names
                .get(&t.id)
                .cloned()
                .unwrap_or_else(|| t.fallback.clone()),
        );
    }
    if let Ok(mut d) = GAME_DESCRIPTIONS.lock() {
        d.get_or_insert_with(Default::default).extend(descs);
    }
    if let Ok(mut icons) = ABILITY_ICONS.lock() {
        let icons = icons.get_or_insert_with(Default::default);
        for t in texts {
            if let Some(icon) = &t.icon {
                icons.insert(t.id, icon.clone());
            }
        }
    }
    ABILITY_META_EPOCH.fetch_add(1, std::sync::atomic::Ordering::Release);
}

/// Asks for the player's weapon and ability bar to be rebuilt for the
/// loadout the options screen chose.
#[derive(Resource)]
pub(crate) struct LoadoutRequest;

/// Asks for the player's body model to be swapped to `g.menu.player`.
#[derive(Resource)]
pub(crate) struct PlayerModelRequest;

/// Asks for the viewer to restart in the Bounty Hunter ship test area.
#[derive(Resource)]
pub(crate) struct TestAreaRequest;

/// Active install language for localized ability names and descriptions
/// (`OPENHERO_LANG`, defaulting to `"en-us"`).
pub(crate) fn active_lang() -> String {
    std::env::var("OPENHERO_LANG")
        .ok()
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "en-us".to_string())
}

/// The abilities read from the install for this fight: the player's kit for
/// each class and discipline, keyed by the class's settings name and the
/// discipline's, and the kit, rank and pull radius of each record the
/// practice foes fight as.
#[derive(Resource)]
pub(crate) struct Armory {
    /// The player's kits, built the first time a loadout asks for one.
    /// Reading every class and discipline took 1.8 s of the launch, and a
    /// player only ever has one bar.
    pub(crate) player: std::sync::Mutex<
        std::collections::HashMap<
            (&'static str, String, u8),
            std::sync::Arc<swtor_world::arsenal::Kit>,
        >,
    >,
    pub(crate) foes: std::collections::HashMap<String, (swtor_world::arsenal::NpcFight, i32)>,
    pub(crate) practice: swtor_world::arsenal::Practice,
    /// What an enemy placed later needs for its kit and clips.
    pub(crate) tables: swtor_world::combat::Tables,
    pub(crate) keys: swtor_world::combat::Keys,
    pub(crate) actions: Option<fmt_swtor::aam::ActionTable>,
    /// The catalog with the ability names indexed, which the generic NPC
    /// attacks are looked up by.
    pub(crate) catalog: std::sync::Arc<swtor_world::catalog::PrototypeCatalog>,
    /// Authoritative NPC faction attitude table from `chrFactionPackagesPrototype`.
    pub(crate) factions: fmt_swtor::gom::known::FactionTable,
    /// Cached combat specs for live area enemies, keyed by `(npc_fqn, empire_player)`.
    /// `None` means the record is friendly/non-hostile or has no playable combat kit.
    pub(crate) area_enemies: std::sync::Mutex<
        std::collections::HashMap<(String, bool), Option<std::sync::Arc<AreaEnemySpec>>>,
    >,
    /// Cached encounter facts, keyed by `enc.*` FQN: the pull delay in
    /// milliseconds, and whether its units respawn (a world mob encounter).
    pub(crate) encounter_delays:
        std::sync::Mutex<std::collections::HashMap<String, (Option<u64>, bool)>>,
    /// Cached attitude of an NPC record to the player's side, keyed like
    /// `area_enemies`: (hostile, aggressive).
    pub(crate) attitudes: std::sync::Mutex<std::collections::HashMap<(String, bool), (bool, bool)>>,
}

/// Whether the player is on the Empire's side: their origin story's
/// (`OPENHERO_CLASS`, the character played), not their combat style's, so a
/// Jedi Knight fighting in a Sith style is still a Republic character the
/// Jedi do not attack. With no character, the class loadout decides.
fn empire_player(loadout: &str) -> bool {
    let origin = viewer::run_env::var("OPENHERO_CLASS").ok();
    let side = origin.as_deref().and_then(|class| match class {
        "jedi_consular" => Some("republic"),
        "sith_inquisitor" | "agent" | "imperial_agent" => Some("empire"),
        other => fmt_swtor::cnv::class_faction(other),
    });
    match side {
        Some(side) => side == "empire",
        None => swtor_world::arsenal::class_kit(loadout).is_empire(),
    }
}

/// Cached combat specification for one live area enemy `npc.*` record.
pub(crate) struct AreaEnemySpec {
    pub(crate) fight: swtor_world::arsenal::NpcFight,
    pub(crate) aggro_cm: i32,
    pub(crate) reach_cm: i32,
}

/// Placed area NPC entities awaiting hostility check and `Brain::swtor` wiring.
#[derive(Resource, Default)]
pub(crate) struct PendingAreaEnemies {
    pub(crate) queue: Vec<(Entity, viewer::model::Spawner)>,
    pub(crate) encounter_groups: std::collections::HashMap<u64, u32>,
    pub(crate) next_group: u32,
    pub(crate) armed_count: usize,
    pub(crate) logged_summary: bool,
    /// Placed NPCs a mission has the player defeat that stand peaceful
    /// until then (their faction is friendly), with the names a kill task
    /// may give them (spawner, encounter, NPC record): Callef, who talks
    /// first. [`wake_mission_targets`] arms one when its task comes up.
    pub(crate) dormant: Vec<(Entity, viewer::model::Spawner, [String; 3])>,
    /// Queued again by [`wake_mission_targets`]: armed as a mission's
    /// target whatever their faction, and set on the player at once.
    pub(crate) forced: std::collections::HashSet<Entity>,
}

impl PendingAreaEnemies {
    pub(crate) fn group_for(&mut self, encounter_instance: Option<u64>) -> Option<u32> {
        let inst = encounter_instance?;
        if let Some(&group) = self.encounter_groups.get(&inst) {
            return Some(group);
        }
        self.next_group = self.next_group.saturating_add(1).max(1);
        let group = self.next_group;
        self.encounter_groups.insert(inst, group);
        Some(group)
    }
}

impl Armory {
    /// The player's kit for a class and discipline, read the first time one is
    /// asked for: its abilities, the string table's names for them, and the
    /// clips their own effect scripts name. `None` when it was built before.
    fn player_kit(
        &self,
        install: &tor_vfs::Install,
        class: swtor_world::arsenal::ClassKit,
        discipline: &str,
        level: u8,
    ) -> Option<std::sync::Arc<swtor_world::arsenal::Kit>> {
        let key = (class.class, discipline.to_string(), level);
        if let Ok(kits) = self.player.lock()
            && let Some(kit) = kits.get(&key)
        {
            return Some(kit.clone());
        }
        let source = swtor_world::catalog::InstallSource {
            catalog: &self.catalog,
            install,
        };
        let kit = std::sync::Arc::new(swtor_world::arsenal::player_kit(
            &source,
            &self.tables,
            &self.keys,
            class,
            Some(discipline),
            level,
        ));
        register_aura_texts(install, &kit.aura_texts);
        let refs: Vec<_> = kit.name_refs.to_vec();
        let lang = active_lang();
        if let Ok(mut names) = GAME_NAMES.lock() {
            names.get_or_insert_with(Default::default).extend(
                swtor_world::abilities::localized_names(install, &lang, &refs),
            );
        }
        if let Ok(mut descs) = GAME_DESCRIPTIONS.lock() {
            descs.get_or_insert_with(Default::default).extend(
                swtor_world::abilities::localized_descriptions(install, &lang, &refs),
            );
        }
        ABILITY_META_EPOCH.fetch_add(1, std::sync::atomic::Ordering::Release);
        if let Some(table) = &self.actions {
            register_kit_clips(
                install,
                &self.catalog,
                &source,
                table,
                &kit,
                weapon_of(class),
            );
        }
        if let Ok(mut kits) = self.player.lock() {
            kits.insert(key, kit.clone());
        }
        Some(kit)
    }
}

/// The action table's weapon value for a class's kit (`Saber`, `DualSaber`,
/// `Polearm`, `Rifle`, `BFG`, `Pistol`, `DualPistol`).
pub(crate) fn weapon_of(class: swtor_world::arsenal::ClassKit) -> &'static str {
    use swtor_world::arsenal::Weapon;
    match class.weapon {
        Weapon::Lightsaber => "Saber",
        Weapon::DualLightsabers => "DualSaber",
        Weapon::DoubleBladedLightsaber => "Polearm",
        Weapon::BlasterRifle | Weapon::SniperRifle => "Rifle",
        Weapon::AssaultCannon => "BFG",
        Weapon::BlasterPistol => "Pistol",
        Weapon::DualBlasterPistols => "DualPistol",
    }
}

/// Registers each of a kit's abilities' own clips, and a channel's length, for
/// the body driver. Answers how many named a clip.
pub(crate) fn register_kit_clips(
    install: &tor_vfs::Install,
    catalog: &swtor_world::catalog::PrototypeCatalog,
    source: &swtor_world::catalog::InstallSource,
    table: &fmt_swtor::aam::ActionTable,
    kit: &swtor_world::arsenal::Kit,
    weapon: &str,
) -> usize {
    let mut named = 0;
    for (def, name) in &kit.abilities {
        let (clips, fx_use, fx_hit) =
            ability_clips_and_fx(install, catalog, source, table, name, weapon);
        if !clips.is_empty() {
            named += 1;
        }
        if std::env::var("OPENHERO_DRIVER_LOG").is_ok() {
            let names: Vec<&str> = clips.iter().map(|(n, _)| n.as_str()).collect();
            println!("ability clips {name} ({weapon}): {}", names.join(", "));
        }
        viewer_bodies::driven::set_ability_clips(def.id, clips);
        // Extract `PlayStunAnim` and knockdown actions from the ability's `epp`
        // scripts so stuns and knockdowns play their authored SWTOR animations.
        if let Ok(rec_fields) = catalog.fields_by_name(install, name) {
            let scripts = swtor_world::abilities::Ability::from_record(name, &rec_fields)
                .with_effects(source)
                .scripts;
            'script_scan: for script_name in &scripts {
                let Ok(sfields) = catalog.fields_by_name(install, script_name) else {
                    continue;
                };
                let parsed = fmt_swtor::gom::epp::read(&sfields.fields);
                for act in &parsed.actions {
                    let low = act.action.to_ascii_lowercase();
                    if low.contains("knockdown") || low.contains("knock_down") {
                        viewer_bodies::driven::set_ability_knockdown(def.id);
                    }
                    if let Some(kind) =
                        swtor_world::clipset::IncapKind::from_action_name(&act.action)
                    {
                        viewer_bodies::driven::set_ability_stun(def.id, kind);
                        break 'script_scan;
                    }
                }
            }
        }
        let fx_total = fx_use.len() + fx_hit.len();
        if fx_total > 0 && std::env::var("OPENHERO_FX_LOG").is_ok() {
            println!(
                "ability fx {name}: {} use, {} hit",
                fx_use.len(),
                fx_hit.len()
            );
        }
        viewer_bodies::fx::set_ability_fx(def.id, false, fx_use);
        viewer_bodies::fx::set_ability_fx(def.id, true, fx_hit);
        register_script_plans(install, catalog, source, def.id, name, weapon);
        match def.activation {
            Some(swtor_prep::combat::Activation::Channel { interval, ticks }) => {
                let dur = (interval as f32 * ticks.max(1) as f32) / 1000.0;
                let int_s = (interval as f32) / 1000.0;
                viewer_bodies::driven::set_ability_channel(def.id, dur);
                viewer_bodies::fx::set_ability_channel(def.id, dur, int_s);
            }
            Some(swtor_prep::combat::Activation::Cast { ms }) if ms > 0 => {
                viewer_bodies::fx::set_ability_cast(def.id, ms as f32 / 1000.0);
            }
            _ => {
                let aura_ms = def
                    .guard
                    .map(|g| g.ms)
                    .or_else(|| def.debuff.map(|(_, ms)| ms))
                    .or_else(|| def.slow.map(|(_, ms)| ms))
                    .unwrap_or(def.stun);
                if aura_ms > 0 {
                    viewer_bodies::fx::set_ability_buff_duration(def.id, aura_ms as f32 / 1000.0);
                }
            }
        }
    }
    named
}

/// A file from `data/combat`, found in the working folder or beside the
/// program.
pub(crate) fn combat_setting(name: &str) -> Option<String> {
    let path = swtor_world::preset::beside_program(std::path::PathBuf::from(format!(
        "data/combat/{name}"
    )));
    std::fs::read_to_string(path).ok()
}

#[derive(Resource, Clone)]
pub(crate) struct ParsedAreaCache(pub(crate) std::sync::Arc<swtor_world::areas::ParsedArea>);

/// Named times inside one loading step, printed as one `perf:` line at its
/// end. A step whose total is surprising then says which phase grew, instead
/// of leaving it inside the total.
pub(crate) struct Marks {
    pub(crate) started: std::time::Instant,
    pub(crate) last: std::time::Instant,
    pub(crate) parts: Vec<(&'static str, f64)>,
}

impl Marks {
    pub(crate) fn new() -> Self {
        let now = std::time::Instant::now();
        Self {
            started: now,
            last: now,
            parts: Vec::new(),
        }
    }

    /// Records the time since the previous mark under this name.
    pub(crate) fn mark(&mut self, name: &'static str) {
        let now = std::time::Instant::now();
        self.parts
            .push((name, now.duration_since(self.last).as_secs_f64() * 1000.0));
        self.last = now;
    }

    pub(crate) fn line(&self, what: &str) -> String {
        let parts: Vec<String> = self
            .parts
            .iter()
            .map(|(name, ms)| format!("{name} {ms:.0} ms"))
            .collect();
        format!(
            "perf: {what} took {:.0} ms in all ({})",
            self.started.elapsed().as_secs_f64() * 1000.0,
            parts.join(", ")
        )
    }
}

pub(crate) fn open_or_shared_install(
    commands: &mut Commands,
    shared: Option<&viewer::SharedInstall>,
) -> Option<std::sync::Arc<tor_vfs::Install>> {
    if let Some(shared) = shared {
        return Some(shared.0.clone());
    }
    let started = std::time::Instant::now();
    let root = tor_vfs::Install::find()?;
    let install = std::sync::Arc::new(tor_vfs::Install::open(&root).ok()?);
    info!(
        "perf: Install::open took {:.1} ms",
        started.elapsed().as_secs_f64() * 1000.0
    );
    commands.insert_resource(viewer::SharedInstall(install.clone()));
    Some(install)
}

/// Logs how long each step of an area's start-up took (marks 0..5 between
/// `load_animations`, `load_area_play` + `arm`, `prepare_missions`, `setup`
/// and `show_model`).
pub(crate) fn perf_mark<const N: usize>(
    mut last: Local<Option<std::time::Instant>>,
    mut since: bevy::ecs::system::ResMut<StartupClock>,
) {
    let _ = &mut last;
    let now = std::time::Instant::now();
    if N > 0
        && let Some(t) = since.0
    {
        let step = [
            "",
            "load_animations",
            "load_area_play + arm",
            "prepare_missions",
            "setup",
            "show_model",
        ][N];
        info!(
            "perf: start-up step {step} took {:.0} ms",
            (now - t).as_secs_f64() * 1000.0
        );
    }
    since.0 = Some(now);
}

/// When the last start-up step ended (`perf_mark`).
#[derive(Resource, Default)]
pub(crate) struct StartupClock(pub(crate) Option<std::time::Instant>);

/// The record catalog being built on a worker (`start_catalog_build`). While
/// it is present, an area's start-up waits for it with the loading screen
/// drawing, instead of building it again on the main thread.
#[derive(Resource)]
pub(crate) struct CatalogBuild(
    pub(crate) bevy::tasks::Task<std::sync::Arc<swtor_world::catalog::PrototypeCatalog>>,
);

pub(crate) fn start_catalog_build(
    commands: &mut Commands,
    install: std::sync::Arc<tor_vfs::Install>,
) {
    let task = bevy::tasks::AsyncComputeTaskPool::get().spawn(async move {
        let started = std::time::Instant::now();
        let catalog = std::sync::Arc::new(swtor_world::catalog::PrototypeCatalog::with_abilities(
            &install,
        ));
        info!(
            "perf: PrototypeCatalog::with_abilities took {:.1} ms (on a worker)",
            started.elapsed().as_secs_f64() * 1000.0
        );
        catalog
    });
    commands.insert_resource(CatalogBuild(task));
}

pub(crate) type ClipsTask =
    bevy::tasks::Task<Option<(Result<viewer_bodies::PreparedClips, String>, Vec<String>)>>;

/// The run's clips being read on a worker (`viewer_bodies::prepare_clips`).
#[derive(Resource)]
pub(crate) struct ClipsBuild(pub(crate) ClipsTask);

/// Hands the clips to `load_animations` once their worker is done.
pub(crate) fn finish_clips_build(mut commands: Commands, build: Option<ResMut<ClipsBuild>>) {
    let Some(mut build) = build else { return };
    if let Some(answer) = bevy::tasks::block_on(bevy::tasks::poll_once(&mut build.0)) {
        info!("perf: ClipsBuild finished on worker");
        commands.insert_resource(viewer_bodies::PreparedAnimations(answer));
        commands.remove_resource::<ClipsBuild>();
    }
}

/// Ability sounds read on a worker: the banks, each ability's sound sets,
/// and every sound file's Ogg bytes (or `None` where it could not be read).
pub(crate) struct SoundsRead {
    pub(crate) banks: swtor_world::sfx::SoundBanks,
    pub(crate) abilities: Vec<(
        play::AbilityId,
        Vec<Vec<swtor_world::sfx::SoundRef>>,
        Vec<Vec<swtor_world::sfx::SoundRef>>,
    )>,
    pub(crate) combat_events: Vec<(String, Vec<swtor_world::sfx::SoundRef>)>,
    pub(crate) files: Vec<(swtor_world::sfx::SoundRef, Option<Vec<u8>>)>,
    pub(crate) started: std::time::Instant,
}

#[derive(Resource)]
pub(crate) struct SoundsBuild(pub(crate) bevy::tasks::Task<Result<SoundsRead, String>>);

/// The abilities whose sounds are read once the area is up.
#[derive(Resource)]
pub(crate) struct PendingSounds {
    pub(crate) install: std::sync::Arc<tor_vfs::Install>,
    pub(crate) catalog: std::sync::Arc<swtor_world::catalog::PrototypeCatalog>,
    pub(crate) wanted: Vec<(play::AbilityId, String)>,
}

/// Starts the sound worker when no area is loading.
pub(crate) fn start_pending_sounds(
    mut commands: Commands,
    pending: Option<Res<PendingSounds>>,
    loading: (
        Option<Res<AreaLoad>>,
        Option<Res<PendingAreaBuild>>,
        Option<Res<RevealArea>>,
    ),
) {
    let Some(pending) = pending else { return };
    if loading.0.is_some() || loading.1.is_some() || loading.2.is_some() {
        return;
    }
    start_sounds_build(
        &mut commands,
        pending.install.clone(),
        pending.catalog.clone(),
        pending.wanted.clone(),
    );
    commands.remove_resource::<PendingSounds>();
}

pub(crate) fn start_sounds_build(
    commands: &mut Commands,
    install: std::sync::Arc<tor_vfs::Install>,
    catalog: std::sync::Arc<swtor_world::catalog::PrototypeCatalog>,
    wanted: Vec<(play::AbilityId, String)>,
) {
    let task = bevy::tasks::AsyncComputeTaskPool::get().spawn(async move {
        let started = std::time::Instant::now();
        let banks = swtor_world::sfx::SoundBanks::load(&install.root)?;
        let source = swtor_world::catalog::InstallSource {
            catalog: &catalog,
            install: &install,
        };
        let mut abilities = Vec::new();
        let mut seen_ability = std::collections::HashSet::new();
        let mut seen_file = std::collections::HashSet::new();
        let mut files = Vec::new();
        for (id, name) in wanted {
            if !seen_ability.insert(id) {
                continue;
            }
            let (used, hit) = ability_sounds(&install, &catalog, &source, &name, &banks);
            for s in used.iter().chain(hit.iter()).flatten() {
                if seen_file.insert(*s) {
                    files.push((*s, banks.ogg(&install, *s).ok()));
                }
            }
            abilities.push((id, used, hit));
        }
        // Preload verified built-in combat and footstep Wwise events (up to 16
        // variants each) so clashes, deflections, saber ignite/hum/extinguish,
        // bodyfalls, and footsteps have full SWTOR variation with zero decode hitch.
        let mut combat_events = Vec::new();
        for &ev_name in swtor_world::combat_audio::ALL_COMBAT_EVENTS {
            let mut refs = Vec::new();
            for s in banks.event(ev_name).into_iter().flatten().take(16) {
                if !refs.contains(&s) {
                    refs.push(s);
                }
                if seen_file.insert(s) {
                    files.push((s, banks.ogg(&install, s).ok()));
                }
            }
            if !refs.is_empty() {
                combat_events.push((ev_name.to_ascii_lowercase(), refs));
            }
        }
        Ok(SoundsRead {
            banks,
            abilities,
            combat_events,
            files,
            started,
        })
    });
    commands.insert_resource(SoundsBuild(task));
}

/// Turns the worker's sound files into audio sources and gives each ability
/// its sounds, once the worker is done.
pub(crate) fn finish_sounds_build(
    mut commands: Commands,
    build: Option<ResMut<SoundsBuild>>,
    mut sounds: ResMut<viewer_music::sfx::AbilitySounds>,
    mut audio: ResMut<Assets<AudioSource>>,
    mut game: ResMut<Game>,
) {
    let _slow = SlowSystem::new("finish_sounds_build");
    let Some(mut build) = build else { return };
    let Some(answer) = bevy::tasks::block_on(bevy::tasks::poll_once(&mut build.0)) else {
        return;
    };
    commands.remove_resource::<SoundsBuild>();
    let read = match answer {
        Ok(read) => read,
        Err(error) => return game.log.push(format!("sounds: {error}")),
    };
    for (s, ogg) in read.files {
        if sounds.files.contains_key(&s) {
            continue;
        }
        let handle = match ogg {
            Some(ogg) => Some(audio.add(AudioSource { bytes: ogg.into() })),
            None => {
                sounds.failed += 1;
                None
            }
        };
        sounds.files.insert(s, handle);
    }
    for (id, used, hit) in read.abilities {
        if sounds.by_ability.contains_key(&id) {
            continue;
        }
        let to_handles = |sets: Vec<Vec<swtor_world::sfx::SoundRef>>| {
            sets.into_iter()
                .map(|set| {
                    set.into_iter()
                        .filter_map(|s| sounds.files.get(&s).cloned().flatten())
                        .collect::<Vec<_>>()
                })
                .filter(|c| !c.is_empty())
                .collect::<Vec<_>>()
        };
        let entry = (to_handles(used), to_handles(hit));
        sounds.by_ability.insert(id, entry);
    }
    for (ev_key, refs) in read.combat_events {
        let handles: Vec<Handle<AudioSource>> = refs
            .into_iter()
            .filter_map(|s| sounds.files.get(&s).cloned().flatten())
            .collect();
        if !handles.is_empty() {
            sounds.by_event.insert(ev_key, handles);
        }
    }
    let voiced = sounds
        .by_ability
        .values()
        .filter(|(u, h)| !u.is_empty() || !h.is_empty())
        .count();
    let line = format!(
        "sounds: {voiced} abilities have sounds, {} sound files read in {:.1} s on a worker{}",
        sounds.files.values().filter(|h| h.is_some()).count(),
        read.started.elapsed().as_secs_f32(),
        if sounds.failed > 0 {
            format!(", {} could not be read", sounds.failed)
        } else {
            String::new()
        }
    );
    println!("{line}");
    game.log.push(line);
    commands.insert_resource(viewer_music::sfx::SfxBanks(std::sync::Arc::new(read.banks)));
}

/// Each of an area's spawners' conversation (as `area_spawners_from` lists
/// them), looked up on a worker during the loading screen: the walk took
/// seconds of `show_area`'s frame.
#[derive(Resource)]
pub(crate) struct SpawnerWalk {
    pub(crate) area_id: String,
    pub(crate) conversations: Vec<Option<String>>,
    /// Each spawner's on-screen NPC name, in the same order.
    pub(crate) screen_names: Vec<Option<String>>,
    /// The creature spawners' heads, resolved on the worker too.
    pub(crate) heads: std::sync::Arc<viewer::appearance::Heads>,
    /// The music bank and the area's zone music (by the area's name), read
    /// on the worker too; the build takes them.
    pub(crate) music: std::sync::Mutex<Option<PrefetchedMusic>>,
}

/// The music bank and an area's zone music, read on a worker.
pub(crate) struct PrefetchedMusic {
    pub(crate) area_name: String,
    pub(crate) bank: Result<swtor_world::music::MusicBank, String>,
    pub(crate) zone: Option<swtor_world::music::ZoneMusic>,
}

/// The on-screen names of the NPCs `spawners` place, in order: each string
/// table they use read once.
pub(crate) fn screen_names(
    catalog: &swtor_world::catalog::PrototypeCatalog,
    install: &tor_vfs::Install,
    spawners: &[viewer::model::Spawner],
) -> Vec<Option<String>> {
    let refs: Vec<Option<(String, u64)>> = spawners
        .iter()
        .map(|s| catalog.screen_name_ref_for_spawner(install, s))
        .collect();
    let lang = viewer_talk::active_lang();
    let mut names = vec![None; refs.len()];
    let mut by_table: std::collections::HashMap<&str, Vec<(usize, u64)>> =
        std::collections::HashMap::new();
    for (at, r) in refs.iter().enumerate() {
        if let Some((table, id)) = r {
            by_table.entry(table.as_str()).or_default().push((at, *id));
        }
    }
    for (table, wanted) in by_table {
        let t = table.strip_prefix("str.").unwrap_or(table);
        let Some(Ok(bytes)) = install.read(&fmt_swtor::stb::path(&lang, t)) else {
            continue;
        };
        let Ok(entries) = fmt_swtor::stb::read(&bytes) else {
            continue;
        };
        for (at, id) in wanted {
            names[at] = fmt_swtor::stb::lookup(&entries, id)
                .first()
                .map(|e| e.text.to_string())
                .filter(|t| !t.trim().is_empty());
        }
    }
    names
}

#[derive(Resource)]
pub(crate) struct SpawnerWalkBuild(pub(crate) bevy::tasks::Task<SpawnerWalk>);

pub(crate) fn start_spawner_walk(
    mut commands: Commands,
    parsed: Option<Res<ParsedAreaCache>>,
    catalog: Option<Res<viewer::SharedCatalog>>,
    install: Option<Res<viewer::SharedInstall>>,
    area_play: Option<Res<AreaPlay>>,
    area_lighting: Option<Res<AreaLighting>>,
) {
    let (Some(parsed), Some(catalog), Some(install)) = (parsed, catalog, install) else {
        return;
    };
    let sky: Vec<String> = area_lighting
        .as_deref()
        .map(|l| l.sky_anchors.keys().cloned().collect())
        .unwrap_or_default();
    let (parsed, catalog, install) = (parsed.0.clone(), catalog.0.clone(), install.0.clone());
    // The looks of the NPCs by the arrival point, and their materials,
    // read on a worker too (`LookPrefetch`).
    if let Some(arrival) = area_play
        .as_deref()
        .and_then(|play| {
            play.area
                .arrival()
                .and_then(|p| p.points.first())
                .map(|p| p.position)
        })
        .filter(|_| std::env::var("OPENHERO_LOOKS").map_or(true, |v| v != "0"))
    {
        start_look_prefetch(
            &mut commands,
            parsed.clone(),
            catalog.clone(),
            install.clone(),
            Vec3::from(arrival) * viewer::model::GR2_TO_METRES,
        );
    }
    // The area's models and meshes, on a worker of their own.
    {
        let (parsed, catalog, install) = (parsed.clone(), catalog.clone(), install.clone());
        let task = bevy::tasks::AsyncComputeTaskPool::get()
            .spawn(async move { build_area_geometry(&parsed, &catalog, &install, sky) });
        commands.insert_resource(AreaGeometryBuild(task));
    }
    let area_name = area_play
        .as_deref()
        .map(|play| play.area.name.clone())
        .filter(|_| viewer_music::music_enabled());
    let task = bevy::tasks::AsyncComputeTaskPool::get().spawn(async move {
        let started = std::time::Instant::now();
        let spawners = swtor_world::spawners::area_spawners_from(&parsed).1;
        let conversations = spawners
            .iter()
            .map(|s| catalog.conversation_spec_for_spawner(&install, s).ok())
            .collect();
        let screen_names = screen_names(&catalog, &install, &spawners);
        let head_index = viewer::appearance::head_index(&install);
        let heads = std::sync::Arc::new(viewer::appearance::creature_heads(
            &install,
            &catalog,
            head_index.as_ref().ok(),
            &spawners,
        ));
        info!(
            "perf: spawner walk ({} spawners) took {:.0} ms on a worker",
            spawners.len(),
            started.elapsed().as_secs_f64() * 1000.0
        );
        // The bank is read and the zone's music found here (~35 ms of the
        // arrival's frame otherwise).
        let music = area_name.map(|area_name| {
            let bank = swtor_world::music::MusicBank::load(&install);
            let zone = bank.as_ref().ok().and_then(|bank| {
                swtor_world::music::zone_music_for_area(&install, &catalog, &area_name, bank)
            });
            PrefetchedMusic {
                area_name,
                bank,
                zone,
            }
        });
        SpawnerWalk {
            area_id: parsed.area_id.clone(),
            conversations,
            screen_names,
            heads,
            music: std::sync::Mutex::new(music),
        }
    });
    commands.insert_resource(SpawnerWalkBuild(task));
}

/// NPC looks read and their materials decoded on a worker for the creature
/// spawners within the NPC stream radius (and 10 m more) of the arrival
/// point: a superset of the ones `show_area` dresses up front.
#[derive(Resource)]
pub(crate) struct LookPrefetch {
    pub(crate) area_id: String,
    pub(crate) looks: std::collections::HashMap<String, Result<viewer_bodies::AreaLook, String>>,
    pub(crate) libraries: Vec<(swtor_world::materials::Library, usize)>,
    pub(crate) jobs: usize,
    /// The looks' heads and hands, painted on the worker.
    pub(crate) skins: Vec<viewer::materials::PreparedSkin>,
    /// The images for the libraries' maps, mips and all.
    pub(crate) images: Vec<((usize, bool), Image)>,
    /// The saved character's materials, skins and images, for the player.
    pub(crate) player: Option<viewer_bodies::PlayerPrefetch>,
}

#[derive(Resource)]
pub(crate) struct LookPrefetchBuild(pub(crate) bevy::tasks::Task<LookPrefetch>);

pub(crate) fn start_look_prefetch(
    commands: &mut Commands,
    parsed: std::sync::Arc<swtor_world::areas::ParsedArea>,
    catalog: std::sync::Arc<swtor_world::catalog::PrototypeCatalog>,
    install: std::sync::Arc<tor_vfs::Install>,
    arrival: Vec3,
) {
    let radius = npc_stream_radius() + 10.0;
    let task = bevy::tasks::AsyncComputeTaskPool::get().spawn(async move {
        let started = std::time::Instant::now();
        let spawners = swtor_world::spawners::area_spawners_from(&parsed).1;
        let near: Vec<&viewer::model::Spawner> = spawners
            .iter()
            .filter(|s| s.kind == viewer::model::SpawnerKind::Creature)
            .filter(|s| Vec3::from(s.position).distance_squared(arrival) <= radius * radius)
            .collect();
        let mut looks = std::collections::HashMap::new();
        for spawner in near {
            looks
                .entry(spawner.name.clone())
                .or_insert_with(|| viewer_bodies::read_area_look(&install, &catalog, spawner));
        }
        // The animation sets the arrival needs, each on a worker of its own:
        // the player's body type and the nearby NPCs'. Built once for the
        // run, they cost the loading screen rather than the arrival's frame.
        let mut body_types: Vec<String> = looks
            .values()
            .filter_map(|l| l.as_ref().ok())
            .map(|look| look.outfit.body_type.clone())
            .collect();
        body_types.extend(viewer_bodies::saved_player_body_type(&install));
        body_types.sort();
        body_types.dedup();
        viewer_bodies::prefetch_body_sets(install.clone(), body_types);
        let jobs: Vec<_> = looks
            .values()
            .filter_map(|l| l.as_ref().ok())
            .flat_map(|look| look.material_jobs())
            .collect();
        let libraries = viewer_bodies::decode_look_materials(&install, &jobs);
        // Their heads and hands painted, and their maps' images built, here
        // too, as the streamer's worker does for the NPCs it reads: painting a
        // head took about 300 ms of the arrival's frame.
        let skins: Vec<_> = looks
            .values()
            .filter_map(|l| l.as_ref().ok())
            .flat_map(|look| viewer_bodies::prepare_look_skins(&install, look))
            .collect();
        let maps: Vec<_> = libraries.iter().flat_map(|(lib, _)| lib.maps()).collect();
        let images = viewer::materials::prebuild_images(&maps);
        let player = viewer_bodies::prefetch_saved_player(&install, &catalog);
        info!(
            "perf: {} NPC looks and {} materials read in {:.0} ms on a worker",
            looks.len(),
            jobs.len(),
            started.elapsed().as_secs_f64() * 1000.0
        );
        LookPrefetch {
            area_id: parsed.area_id.clone(),
            looks,
            libraries,
            jobs: jobs.len(),
            skins,
            images,
            player,
        }
    });
    commands.insert_resource(LookPrefetchBuild(task));
}

pub(crate) fn finish_look_prefetch(
    mut commands: Commands,
    build: Option<ResMut<LookPrefetchBuild>>,
) {
    let Some(mut build) = build else { return };
    if let Some(done) = bevy::tasks::block_on(bevy::tasks::poll_once(&mut build.0)) {
        commands.insert_resource(done);
        commands.remove_resource::<LookPrefetchBuild>();
    }
}

pub(crate) fn finish_spawner_walk(mut commands: Commands, build: Option<ResMut<SpawnerWalkBuild>>) {
    let Some(mut build) = build else { return };
    if let Some(walk) = bevy::tasks::block_on(bevy::tasks::poll_once(&mut build.0)) {
        commands.insert_resource(walk);
        commands.remove_resource::<SpawnerWalkBuild>();
    }
}

/// An area's own models: the area, its placements, and the problems met.
pub(crate) type AreaModels = (
    fmt_swtor::area::Area,
    Vec<viewer::model::Placed>,
    Vec<String>,
);

/// The area's own models and its placeables' models, read, and every unique
/// model's meshes built (tangents and all), on a worker during the loading
/// screen. `show_area` takes them instead of building them in the arrival's
/// frame, which no frame then waits on.
#[derive(Resource, Default)]
pub(crate) struct AreaGeometry {
    pub(crate) area_id: String,
    pub(crate) models: Option<Result<AreaModels, String>>,
    pub(crate) placeables: Option<(Vec<viewer::model::Placed>, Vec<String>)>,
    /// Each unique model's meshes, by the model's address.
    pub(crate) submeshes: std::collections::HashMap<usize, Vec<viewer::model::ModelMesh>>,
    /// The area's spawners and its placeables' records, read here so the
    /// arrival's frame does not read them again.
    pub(crate) spawners: Option<Vec<viewer::model::Spawner>>,
    pub(crate) infos: Option<Vec<swtor_world::placeables::PlaceableInfo>>,
    /// The area's `.hms` terrain tiles, decoded.
    pub(crate) terrain: Option<TerrainTiles>,
    /// The terrain's material textures and layer arrays, decoded, when the
    /// area has terrain.
    pub(crate) terrain_pixels: Option<(
        crate::area_stream::TerrainMaterialPixels,
        Option<crate::area_stream::TerrainLayerPixels>,
    )>,
    /// The area's placed cutscene stages, read.
    pub(crate) stages: Option<Result<Vec<swtor_world::cutscene::PlacedStage>, String>>,
    /// The terrain tiles' meshes and splat weights, made.
    pub(crate) terrain_built: Option<Vec<crate::area_stream::BuiltTile>>,
    /// The placeables that travel a looping path, by where they stand.
    pub(crate) loops: Option<Vec<([f32; 3], swtor_world::placeables::PathLoop)>>,
    /// The placements' parts and what the player walks on, made from the
    /// area's models followed by its placeables', as `show_area` places them.
    pub(crate) walk: Option<WalkMade>,
}

/// The parts of an area's placements and its walking collision, made on the
/// loading screen's worker.
pub(crate) struct WalkMade {
    /// How many placements they were made from.
    pub(crate) placed: usize,
    /// The skybox rooms left out of the collision (lower case).
    pub(crate) sky: Vec<String>,
    pub(crate) parts: Vec<swtor_world::areas::PlacedPart>,
    pub(crate) collision: viewer::collision::Collision,
    /// Whether the terrain's tiles are in the collision too.
    pub(crate) with_terrain: bool,
}

/// What `swtor_world::terrain::area_tiles_from` reads.
pub(crate) type TerrainTiles = Result<
    (
        fmt_swtor::area::Area,
        Vec<swtor_world::terrain::PlacedTile>,
        Vec<String>,
    ),
    String,
>;

#[derive(Resource)]
pub(crate) struct AreaGeometryBuild(pub(crate) bevy::tasks::Task<AreaGeometry>);

fn build_area_geometry(
    parsed: &swtor_world::areas::ParsedArea,
    catalog: &swtor_world::catalog::PrototypeCatalog,
    install: &tor_vfs::Install,
    sky: Vec<String>,
) -> AreaGeometry {
    let started = std::time::Instant::now();
    let mut models = swtor_world::areas::area_models_from(install, parsed);
    let spawners = swtor_world::spawners::area_spawners_from(parsed).1;
    let source = swtor_world::catalog::InstallSource { catalog, install };
    let mut placeables = swtor_world::placeables::placeable_models(install, &source, &spawners);
    let infos = swtor_world::placeables::placeable_infos(&source, &spawners);
    // Each placeable's record is read to find a looping path (0.1-0.2 s of
    // the arrival's frame on Tython).
    let loops = swtor_world::placeables::placeable_loops(&source, &spawners, &parsed.area.paths);
    let terrain = swtor_world::terrain::area_tiles_from(parsed);
    let terrain_pixels = terrain
        .as_ref()
        .is_ok_and(|(_, tiles, _)| !tiles.is_empty())
        .then(|| {
            (
                crate::area_stream::terrain_material_pixels(install, &parsed.area_id),
                crate::area_stream::terrain_layer_pixels(install, &parsed.area_id),
            )
        });
    let stages = swtor_world::cutscene::area_stages(install, &parsed.area_id);
    // Half the cores, as the rest of this worker (the loading screen's own
    // frames slowed with all of them).
    let terrain_built = terrain.as_ref().ok().map(|(_, tiles, _)| {
        let workers = std::thread::available_parallelism()
            .map(|p| p.get())
            .unwrap_or(4);
        crate::area_stream::build_terrain_tiles(tiles, (workers / 2).max(1))
    });
    let mut seen = std::collections::HashSet::new();
    let unique: Vec<std::sync::Arc<fmt_swtor::gr2::Model>> = models
        .as_ref()
        .map(|(_, placed, _)| placed.iter())
        .into_iter()
        .flatten()
        .chain(placeables.0.iter())
        .filter(|p| seen.insert(std::sync::Arc::as_ptr(&p.model) as usize))
        .map(|p| p.model.clone())
        .collect();
    // Half the cores: the spawner walk, the looks and the loading screen
    // itself run beside it, and taking every core made the loading screen's
    // own frames slow.
    let workers = std::thread::available_parallelism()
        .map(|p| (p.get() / 2).max(1))
        .unwrap_or(2)
        .min(unique.len().max(1));
    let next = std::sync::atomic::AtomicUsize::new(0);
    let prio = tor_vfs::priority::Inherit::here();
    let submeshes = std::thread::scope(|scope| {
        let handles: Vec<_> = (0..workers)
            .map(|_| {
                scope.spawn(|| {
                    tor_vfs::priority::inherit(prio);
                    let mut out = Vec::new();
                    loop {
                        let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                        let Some(model) = unique.get(i) else { break };
                        out.push((
                            std::sync::Arc::as_ptr(model) as usize,
                            viewer::model::submeshes(model),
                        ));
                    }
                    out
                })
            })
            .collect();
        handles
            .into_iter()
            .flat_map(|h| h.join().unwrap_or_default())
            .collect::<std::collections::HashMap<_, _>>()
    });
    // The parts and walking collision `show_area` makes from the area's
    // models and then its placeables' (0.15-0.2 s of the arrival's frame).
    // The placeables join the area's placements for a moment, in the order
    // `show_area` puts them, and go back to their own list after.
    let walk = models.as_mut().ok().map(|(_, all, _)| {
        let own = all.len();
        all.append(&mut placeables.0);
        let parts = viewer::model::placed_parts(install, &all);
        let mut collision = crate::area_stream::walk_collision(&all, &parts, &|room| {
            sky.iter().any(|s| s.as_str() == room)
        });
        let mut with_terrain = false;
        if let Ok((_, tiles, _)) = &terrain
            && !tiles.is_empty()
        {
            collision.add_terrain_tiles(tiles);
            with_terrain = true;
        }
        let placed = all.len();
        placeables.0 = all.split_off(own);
        WalkMade {
            placed,
            sky: sky.clone(),
            parts,
            collision,
            with_terrain,
        }
    });
    info!(
        "perf: area geometry ({} placeables, {} unique models) read and built in {:.0} ms on a worker",
        placeables.0.len(),
        unique.len(),
        started.elapsed().as_secs_f64() * 1000.0
    );
    AreaGeometry {
        area_id: parsed.area_id.clone(),
        models: Some(models),
        placeables: Some(placeables),
        submeshes,
        spawners: Some(spawners),
        infos: Some(infos),
        terrain: Some(terrain),
        terrain_pixels,
        stages: Some(stages),
        terrain_built,
        loops: Some(loops),
        walk,
    }
}

pub(crate) fn finish_area_geometry(
    mut commands: Commands,
    build: Option<ResMut<AreaGeometryBuild>>,
) {
    let Some(mut build) = build else { return };
    if let Some(done) = bevy::tasks::block_on(bevy::tasks::poll_once(&mut build.0)) {
        commands.insert_resource(done);
        commands.remove_resource::<AreaGeometryBuild>();
    }
}

/// Hands the catalog to the run once its worker is done.
pub(crate) fn finish_catalog_build(mut commands: Commands, build: Option<ResMut<CatalogBuild>>) {
    let Some(mut build) = build else { return };
    if let Some(catalog) = bevy::tasks::block_on(bevy::tasks::poll_once(&mut build.0)) {
        commands.insert_resource(viewer::SharedCatalog(catalog));
        commands.remove_resource::<CatalogBuild>();
    }
}

pub(crate) fn build_or_shared_catalog(
    commands: &mut Commands,
    shared: Option<&viewer::SharedCatalog>,
    install: &tor_vfs::Install,
) -> std::sync::Arc<swtor_world::catalog::PrototypeCatalog> {
    if let Some(shared) = shared {
        return shared.0.clone();
    }
    let started = std::time::Instant::now();
    let catalog = std::sync::Arc::new(swtor_world::catalog::PrototypeCatalog::with_abilities(
        install,
    ));
    info!(
        "perf: PrototypeCatalog::with_abilities took {:.1} ms",
        started.elapsed().as_secs_f64() * 1000.0
    );
    commands.insert_resource(viewer::SharedCatalog(catalog.clone()));
    catalog
}

/// Reads the fight's abilities from the install (on a worker, see
/// [`ArmBuild`]): both player class kits and
/// the practice foes' records, then arms the player with the chosen loadout
/// and each practice foe with its record's own abilities and health. With
/// no install, the stand-in abilities stay.
pub(crate) fn prepare_arm(
    install: std::sync::Arc<tor_vfs::Install>,
    catalog: std::sync::Arc<swtor_world::catalog::PrototypeCatalog>,
    loadout: usize,
    discipline: String,
    player_level: Option<u8>,
) -> ArmPrep {
    let started = std::time::Instant::now();
    let mut log: Vec<String> = Vec::new();
    let source = swtor_world::catalog::InstallSource {
        catalog: &catalog,
        install: &install,
    };
    let (tables, problems) = swtor_world::combat::Tables::read(&source);
    for problem in problems {
        log.push(format!("abilities: {problem}"));
    }
    match tables.shield.first() {
        Some(row) => {
            let tiers: Vec<String> = tables
                .shield
                .tiers
                .iter()
                .map(|(tier, row)| format!("{tier}: {:.0}%", row.melee_absorb * 100.0))
                .collect();
            log.push(format!(
                "shields: a hit is avoided {:.0}% of the time against melee and ranged and {:.0}% against tech and Force, and a shielded one absorbs {} of it (tier: share)",
                row.melee_chance * 100.0,
                row.tech_chance * 100.0,
                tiers.join(", ")
            ));
        }
        None => log.push("shields: the install's shield table was not read".into()),
    }
    match (tables.rating.at(100), tables.rating.max()) {
        (Some(hundred), Some(last)) => log.push(format!(
            "ratings: an item rating of 100 buys {:.0} in a stat, {:.0} in bonus damage and {:.0} in bonus healing, and the install's curve ends at {:.0}, {:.0} and {:.0}",
            hundred.stat, hundred.damage, hundred.healing, last.stat, last.damage, last.healing
        )),
        _ => log.push("ratings: the install's rating curves were not read".into()),
    }
    let keys = combat_setting("standard_keys.txt")
        .and_then(|text| swtor_world::combat::Keys::parse(&text).ok())
        .unwrap_or_default();
    let practice =
        match combat_setting("practice.txt").map(|t| swtor_world::arsenal::Practice::parse(&t)) {
            Some(Ok(practice)) => practice,
            Some(Err(error)) => {
                log.push(format!("data/combat/practice.txt: {error}"));
                swtor_world::arsenal::Practice::default()
            }
            None => swtor_world::arsenal::Practice::default(),
        };
    let mut marks = Marks::new();
    marks.mark("tables");
    // The loadout the player has now, and its class. Every other class's kit
    // is built if the options screen asks for one (`Armory::player_kit`),
    // because reading them all cost 1.8 s of the launch.
    let class = kit_of(
        input::options::LOADOUTS[loadout.min(input::options::LOADOUTS.len() - 1)].0,
        &discipline,
    );
    marks.mark("player kits");
    let mut foes = std::collections::HashMap::new();
    for record in FOE_LOOKS_MELEE.iter().chain(FOE_LOOKS_RANGED.iter()) {
        match catalog.fields_by_name(&install, record) {
            Ok(fields) => {
                let fight =
                    swtor_world::arsenal::npc_fight(&source, &tables, &keys, &fields, &practice);
                let aggro = fmt_swtor::gom::known::Npc::from_fields(&fields)
                    .aggro_package
                    .as_deref()
                    .and_then(fmt_swtor::gom::known::aggro_radius_metres)
                    .unwrap_or(fmt_swtor::gom::known::STANDARD_AGGRO_RADIUS_METRES);
                for problem in &fight.kit.problems {
                    log.push(format!("abilities: {record}: {problem}"));
                }
                log.push(format!(
                    "abilities: {record}: level {}, {} health, armour {}%",
                    fight.level,
                    fight.max_hp / 100,
                    fight.armour as f32 / 10.0
                ));
                foes.insert(record.to_string(), (fight, (aggro * 100.0) as i32));
            }
            Err(error) => log.push(format!("abilities: {record}: {error}")),
        }
    }
    marks.mark("foe kits");
    for (fight, _) in foes.values() {
        register_aura_texts(&install, &fight.kit.aura_texts);
    }
    // The foes' abilities' names, from the game's string table. The player's
    // kit reads its own when it is built.
    let refs: Vec<_> = foes
        .values()
        .flat_map(|(fight, _)| fight.kit.name_refs.iter().cloned())
        .collect();
    let lang = active_lang();
    let named = swtor_world::abilities::localized_names(&install, &lang, &refs);
    if let Ok(mut names) = GAME_NAMES.lock() {
        names.get_or_insert_with(Default::default).extend(named);
    }
    let described = swtor_world::abilities::localized_descriptions(&install, &lang, &refs);
    if let Ok(mut descs) = GAME_DESCRIPTIONS.lock() {
        descs.get_or_insert_with(Default::default).extend(described);
    }
    ABILITY_META_EPOCH.fetch_add(1, std::sync::atomic::Ordering::Release);
    marks.mark("names");
    // Each of the foes' abilities' own clips, from its effect scripts. The
    // player's kit registers its own when it is built.
    let mut action_table = None;
    match swtor_world::actions::table(&install, swtor_world::actions::HUMANOID_ACTIONS) {
        Ok(table) => {
            for (record, (fight, _)) in &foes {
                let weapon = if FOE_LOOKS_RANGED.contains(&record.as_str()) {
                    "Rifle"
                } else {
                    "Saber"
                };
                register_kit_clips(&install, &catalog, &source, &table, &fight.kit, weapon);
            }
            action_table = Some(table);
        }
        Err(error) => log.push(format!("abilities: no action table: {error}")),
    }
    marks.mark("clips");
    // Every enemy record, for the spawner's list.
    let enemies = spawner::EnemyList {
        records: spawner::enemy_records(&catalog),
    };
    // Faction attitude table from `chrFactionPackagesPrototype`, used to tell
    // hostile area enemies apart from friendly NPCs.
    let factions = match catalog.fields_by_name(
        &install,
        fmt_swtor::gom::known::CHR_FACTION_PACKAGES_PROTOTYPE,
    ) {
        Ok(fields) => fmt_swtor::gom::known::FactionTable::from_fields(&fields),
        Err(error) => {
            log.push(format!("factions: {error}"));
            fmt_swtor::gom::known::FactionTable::default()
        }
    };
    let armory = Armory {
        player: std::sync::Mutex::new(std::collections::HashMap::new()),
        foes,
        practice,
        tables,
        keys,
        actions: action_table,
        catalog,
        factions,
        area_enemies: std::sync::Mutex::new(std::collections::HashMap::new()),
        encounter_delays: std::sync::Mutex::new(std::collections::HashMap::new()),
        attitudes: std::sync::Mutex::new(std::collections::HashMap::new()),
    };
    // The player's own kit, read now: the fight it is armed for starts before
    // any options screen is opened. An area arms the player at the
    // character's own level (`arm`), so that kit is the one read when the
    // loading screen says the level: read there, it was 0.7-1 s of the
    // loading screen's frame.
    let level = player_level.unwrap_or(armory.practice.level);
    let armed = armory.player_kit(&install, class, &discipline, level);
    marks.mark("player kit");

    // Each ability's sounds, from its effect scripts. Reading the sound files
    // of every class's kit cost 5 s of the launch, and only the kit in hand
    // and the foes can play one, so a loadout switch reads its sounds when it
    // arms them (`swap_loadout`).
    // The sound files are read and converted on a worker (`SoundsBuild`):
    // seconds of work the area does not wait for. They join the player's
    // abilities when ready.
    let mut wanted: Vec<(play::AbilityId, String)> = Vec::new();
    if let Some(kit) = &armed {
        wanted.extend(
            kit.abilities
                .iter()
                .map(|(def, name)| (def.id, name.clone())),
        );
    }
    for (fight, _) in armory.foes.values() {
        wanted.extend(
            fight
                .kit
                .abilities
                .iter()
                .map(|(def, name)| (def.id, name.clone())),
        );
    }
    // Started once the area is up (`start_pending_sounds`): run beside the
    // area's build, the reading competed with it for the disk and the cores
    // and slowed it by seconds.
    let sounds = PendingSounds {
        install: install.clone(),
        catalog: armory.catalog.clone(),
        wanted,
    };
    marks.mark("sounds");
    ArmPrep {
        armory,
        armed_count: armed.as_ref().map_or(0, |kit| kit.abilities.len()),
        enemies,
        sounds,
        log,
        marks: marks.line("arm"),
        started,
        install,
        loadout,
        discipline,
    }
}

/// What [`prepare_arm`] read, for [`arm`] to hand out.
pub(crate) struct ArmPrep {
    pub(crate) armory: Armory,
    pub(crate) armed_count: usize,
    pub(crate) enemies: spawner::EnemyList,
    pub(crate) sounds: PendingSounds,
    pub(crate) log: Vec<String>,
    pub(crate) marks: String,
    pub(crate) started: std::time::Instant,
    pub(crate) install: std::sync::Arc<tor_vfs::Install>,
    pub(crate) loadout: usize,
    pub(crate) discipline: String,
}

/// The fight's abilities being read on a worker while the loading screen is
/// up: done in [`arm`]'s frame, the reading froze the loading screen for
/// about a second (Korriban: 1.0 s, of it 0.6 s the player's kit).
#[derive(Resource)]
pub(crate) struct ArmBuild(pub(crate) bevy::tasks::Task<ArmPrep>);

/// [`ArmBuild`]'s answer, waiting for [`arm`].
#[derive(Resource)]
pub(crate) struct ArmReady(pub(crate) std::sync::Mutex<Option<ArmPrep>>);

/// Starts [`ArmBuild`] once an area is loading and the catalog is ready.
pub(crate) fn start_arm_build(
    mut commands: Commands,
    load: Option<Res<AreaLoad>>,
    build: Option<Res<ArmBuild>>,
    ready: Option<Res<ArmReady>>,
    shared_install: Option<Res<viewer::SharedInstall>>,
    shared_catalog: Option<Res<viewer::SharedCatalog>>,
    game: Res<Game>,
) {
    if load.is_none() || build.is_some() || ready.is_some() {
        return;
    }
    let (Some(install), Some(catalog)) = (shared_install, shared_catalog) else {
        return;
    };
    let (install, catalog) = (install.0.clone(), catalog.0.clone());
    let loadout = game.menu.gameplay.loadout;
    let discipline = game.menu.gameplay.discipline_key().to_string();
    let level = game.player_level;
    info!("perf: ArmBuild started (loadout={loadout}, discipline={discipline})");
    commands.insert_resource(ArmBuild(bevy::tasks::AsyncComputeTaskPool::get().spawn(
        async move { prepare_arm(install, catalog, loadout, discipline, Some(level)) },
    )));
}

/// Hands [`ArmBuild`]'s answer to [`arm`].
pub(crate) fn finish_arm_build(mut commands: Commands, build: Option<ResMut<ArmBuild>>) {
    let Some(mut build) = build else { return };
    if let Some(prep) = bevy::tasks::block_on(bevy::tasks::poll_once(&mut build.0)) {
        info!(
            "perf: ArmBuild finished in {:.1} ms",
            prep.started.elapsed().as_secs_f64() * 1000.0
        );
        commands.insert_resource(ArmReady(std::sync::Mutex::new(Some(prep))));
        commands.remove_resource::<ArmBuild>();
    }
}

/// Arms the player with the chosen loadout and each practice foe with its
/// record's own abilities and health, from [`ArmReady`] when the worker read
/// them, else reading them here. With no install, the stand-in abilities
/// stay.
pub(crate) fn arm(
    mut commands: Commands,
    shared_install: Option<Res<viewer::SharedInstall>>,
    shared_catalog: Option<Res<viewer::SharedCatalog>>,
    ready: Option<Res<ArmReady>>,
    mut game: ResMut<Game>,
    armed: Option<Res<Armory>>,
    area: Option<Res<viewer::AreaPlay>>,
) {
    let ready = ready.and_then(|r| r.0.lock().ok().and_then(|mut p| p.take()));
    commands.remove_resource::<ArmReady>();
    // A later area of the same run (`area_switch`): the abilities were read
    // once; the player takes them up again from the armory kept.
    if ready.is_none()
        && let (Some(armory), Some(install)) = (armed.as_deref(), shared_install.as_deref())
    {
        let loadout = game.menu.gameplay.loadout;
        let discipline = game.menu.gameplay.discipline_key().to_string();
        let level = area.is_some().then_some(game.player_level);
        arm_player(&mut game, armory, &install.0, loadout, &discipline, level);
        arm_foes(&mut game, armory);
        return;
    }
    let prep = match ready {
        Some(prep) => prep,
        None => {
            let Some(install) = open_or_shared_install(&mut commands, shared_install.as_deref())
            else {
                game.log
                    .push("abilities: no game install, so the stand-in abilities stay".into());
                return;
            };
            let catalog =
                build_or_shared_catalog(&mut commands, shared_catalog.as_deref(), &install);
            let loadout = game.menu.gameplay.loadout;
            let discipline = game.menu.gameplay.discipline_key().to_string();
            prepare_arm(install, catalog, loadout, discipline, None)
        }
    };
    let ArmPrep {
        armory,
        armed_count,
        enemies,
        sounds,
        log,
        marks,
        started,
        install,
        loadout,
        discipline,
    } = prep;
    game.log.extend(log);
    commands.insert_resource(enemies);
    commands.insert_resource(sounds);
    let level = area.is_some().then_some(game.player_level);
    arm_player(&mut game, &armory, &install, loadout, &discipline, level);
    arm_foes(&mut game, &armory);
    let line = format!(
        "abilities: {armed_count} player abilities and {} foe kits read in {:.1} s",
        armory.foes.len(),
        started.elapsed().as_secs_f32()
    );
    println!("{line}");
    game.log.push(line);
    info!("{marks}");
    commands.insert_resource(armory);
}

/// The clips an ability's effect scripts ask its caster to play: for each
/// action the caster plays on its whole body, the clip the action table
/// gives it, then the action's own name (see
/// `viewer_bodies::driven::set_ability_clips`). `weapon` is the action
/// table's weapon value (`Saber`, `Rifle`).
/// Finds the seconds into a caster animation clip when `trigger_id` fires,
/// using the humanoid `anim_library.mph` event track and `.jba` clip length.
/// Finds the seconds into a caster animation clip when `trigger_id` fires for
/// a specific actor body type (e.g. `"bmn"`, `"bfn"`, `"bma"`), synthesizing
/// built-in `*BEGIN` (`0`), `*END` (`1`), and `blendout` (`2`) notes when absent
/// from `anim_library.mph`.
pub(crate) fn clip_trigger_times_for_body(
    install: &tor_vfs::Install,
    body_type: &str,
    clip_candidates: &[String],
    trigger_id: u32,
) -> Vec<f32> {
    let folder = swtor_world::clips::body_folder(install, body_type)
        .or_else(|| swtor_world::clips::body_folder(install, "bmn"))
        .unwrap_or_else(|| "/resources/anim/humanoid/bmnnew".to_string());
    let Some(lib) = swtor_world::clips::library(install, &folder) else {
        return Vec::new();
    };
    for clip_name in clip_candidates {
        let jba_path = format!("{folder}/{}.jba", clip_name.trim_end_matches(".jba"));
        let length = install
            .read(&jba_path)
            .and_then(Result::ok)
            .and_then(|bytes| fmt_swtor::jba::read(&bytes).ok())
            .map(|c| c.length)
            .unwrap_or(1.0);
        if let Some(events) = lib.events_for(clip_name) {
            let fracs: Vec<f32> = events
                .iter()
                .filter(|ev| ev.id == trigger_id)
                .map(|ev| ev.start.clamp(0.0, 1.0))
                .collect();
            if !fracs.is_empty() {
                return fracs.into_iter().map(|f| f * length).collect();
            }
        }
        // Synthesize built-in AnimMetadataSpec clip event IDs (0=*BEGIN, 1=*END, 2=blendout).
        match trigger_id {
            0 => return vec![0.0],
            1 => return vec![length],
            2 => return vec![(length * 0.85).max(0.0)],
            _ => {}
        }
    }
    Vec::new()
}

pub(crate) fn clip_trigger_times(
    install: &tor_vfs::Install,
    clip_candidates: &[String],
    trigger_id: u32,
) -> Vec<f32> {
    clip_trigger_times_for_body(install, "bmn", clip_candidates, trigger_id)
}

pub(crate) fn clip_length(install: &tor_vfs::Install, clip_candidates: &[String]) -> Option<f32> {
    let folder = swtor_world::clips::body_folder(install, "bmn")
        .unwrap_or_else(|| "/resources/anim/humanoid/bmnnew".to_string());
    for clip_name in clip_candidates {
        let jba_path = format!("{folder}/{}.jba", clip_name.trim_end_matches(".jba"));
        if let Some(len) = install
            .read(&jba_path)
            .and_then(Result::ok)
            .and_then(|bytes| fmt_swtor::jba::read(&bytes).ok())
            .map(|c| c.length)
            .filter(|&l| l > 0.05)
        {
            return Some(len);
        }
    }
    None
}

/// The scripts of an ability that OpenHero plays, chosen by name. This is
/// the older choice by name, kept until the server-side conditions of the
/// effects (range, weapon, talents) are read; it picks one variant of a
/// script and drops scripts of passive skills.
pub(crate) fn legacy_kept_scripts(name: &str, weapon: &str, scripts: &[String]) -> Vec<String> {
    let name_lower = name.to_ascii_lowercase();
    let scripts_lower: Vec<String> = scripts
        .iter()
        .map(|s| s.to_ascii_lowercase())
        .collect();
    let has_mid_range = scripts_lower.iter().any(|s| s.contains("mid_range"));
    let has_non_double = scripts_lower.iter().any(|s| !s.ends_with("_double"));
    let has_double = scripts_lower.iter().any(|s| s.ends_with("_double"));
    let has_real = scripts_lower.iter().any(|s| s.ends_with("_real"));
    let has_charged = scripts_lower.iter().any(|s| !s.contains("no_charge"));
    let has_non_lod = scripts_lower.iter().any(|s| !s.contains("_lod"));
    let has_non_cell = scripts_lower.iter().any(|s| {
        !s.contains("armorpiercing")
            && !s.contains("plasmaclip")
            && !s.contains("ionclip")
            && !s.contains("combatsupport")
            && !s.contains("combat_support")
            && !s.contains("supercharged")
    });
    let has_non_dual_class = scripts_lower
        .iter()
        .any(|s| !s.contains("marauder") && !s.contains("sentinel"));
    let is_double_weapon = weapon.to_ascii_lowercase().contains("double")
        || weapon.to_ascii_lowercase().contains("2saber");
    let mut kept = Vec::new();
    for script in scripts {
        let s_lower = script.to_ascii_lowercase();
        if has_mid_range && (s_lower.contains("long_range") || s_lower.contains("short_range")) {
            continue;
        }
        if has_non_dual_class
            && !is_double_weapon
            && (s_lower.contains("marauder") || s_lower.contains("sentinel"))
        {
            continue;
        }
        if has_non_lod && s_lower.contains("_lod") {
            continue;
        }
        if has_non_cell
            && (s_lower.contains("armorpiercing")
                || s_lower.contains("plasmaclip")
                || s_lower.contains("ionclip")
                || s_lower.contains("combatsupport")
                || s_lower.contains("combat_support")
                || s_lower.contains("supercharged"))
        {
            continue;
        }
        if has_non_double && has_double {
            if is_double_weapon && !s_lower.ends_with("_double") && s_lower.contains("cast") {
                continue;
            }
            if !is_double_weapon && s_lower.ends_with("_double") {
                continue;
            }
        }
        if has_real && s_lower.ends_with("_burst") {
            continue;
        }
        if has_charged && s_lower.contains("no_charge") {
            continue;
        }
        let is_passive_proc = s_lower.contains(".skill.")
            || s_lower.contains("flash_grenade")
            || s_lower.contains("resonating_restitution")
            || s_lower.contains("forbidding_fervor")
            || s_lower.contains("enduring_bastion")
            || s_lower.ends_with(".channel_end")
            || (name_lower.contains("force_stun") && s_lower.contains("force_slow.debuff"));
        if is_passive_proc {
            continue;
        }
        kept.push(script.clone());
    }
    kept
}

/// Gives the effect runner an ability's scripts. With `OPENHERO_OLD_FX`
/// set, the ability plays its older use and hit lists instead.
pub(crate) fn register_script_plans(
    install: &tor_vfs::Install,
    catalog: &swtor_world::catalog::PrototypeCatalog,
    source: &swtor_world::catalog::InstallSource,
    id: AbilityId,
    name: &str,
    weapon: &str,
) {
    if std::env::var("OPENHERO_OLD_FX").is_ok() {
        return;
    }
    let plans = ability_script_plans(install, catalog, source, name, weapon);
    if std::env::var("OPENHERO_FX_LOG").is_ok() {
        let names: Vec<String> = plans
            .iter()
            .map(|p| format!("{} ({:?})", p.name, p.start))
            .collect();
        println!("ability scripts {name}: {}", names.join(", "));
    }
    viewer_bodies::fx::set_ability_scripts(id, plans);
}

/// Each script an ability plays, with every effect it can start resolved
/// once. The script runner decides at play time which steps run and when.
pub(crate) fn ability_script_plans(
    install: &tor_vfs::Install,
    catalog: &swtor_world::catalog::PrototypeCatalog,
    source: &swtor_world::catalog::InstallSource,
    name: &str,
    weapon: &str,
) -> Vec<swtor_world::appearance_script::ScriptPlan> {
    use fmt_swtor::gom::epp::{ActorRole, ProjectileTrajectory, Who};
    use swtor_world::appearance_script::{ScriptPlan, Start, weapon_slots};
    use swtor_world::fx::{AppearanceHold, AttachTarget, ResolvedFx};
    let Ok(fields) = catalog.fields_by_name(install, name) else {
        return Vec::new();
    };
    let ability = swtor_world::abilities::Ability::from_record(name, &fields).with_effects(source);
    let own_scripts = fmt_swtor::gom::epp::ability_scripts(&fields.fields);
    let role_default_bone = |role: Option<ActorRole>| -> Option<&'static str> {
        match role? {
            ActorRole::CasterPrimaryMelee => Some("fx_saber"),
            ActorRole::CasterSecondaryMelee => Some("leftweapon"),
            ActorRole::CasterPrimaryRanged => Some("fx_muzzle"),
            ActorRole::CasterSecondaryRanged => Some("leftweapon"),
            ActorRole::TargetPrimaryMelee => Some("fx_clash"),
            _ => None,
        }
    };
    let map_who = |w: Who| match w {
        Who::Caster => AttachTarget::Caster,
        Who::Target => AttachTarget::Target,
    };
    let mut plans = Vec::new();
    for script_name in legacy_kept_scripts(name, weapon, &ability.scripts) {
        let Ok(sf) = catalog.fields_by_name(install, &script_name) else {
            continue;
        };
        let script = fmt_swtor::gom::epp::read(&sf.fields);
        let activation = own_scripts
            .iter()
            .any(|s| s.eq_ignore_ascii_case(&script_name))
            || ability.appearances.iter().any(|a| {
                a.script.eq_ignore_ascii_case(&script_name)
                    && a.origin == swtor_world::abilities::AppearanceOrigin::Activation
            });
        let start = if activation { Start::Use } else { Start::Hit };
        let hold = AppearanceHold {
            known: true,
            animation: script.actions.iter().any(|p| p.who == Who::Caster && !p.overlay),
            projectile: script.effects.iter().any(|o| {
                o.projectile_speed.is_some_and(|s| s > 0.01)
                    || o.projectile_constant_time.is_some_and(|t| t > 0.0)
            }),
            buff: ability.appearances.iter().any(|a| {
                a.script.eq_ignore_ascii_case(&script_name)
                    && matches!(
                        a.origin,
                        swtor_world::abilities::AppearanceOrigin::AppearanceList {
                            on_apply: true,
                            ..
                        }
                    )
            }),
        };
        let rolled_bones: Vec<(String, i64)> = script
            .rolls
            .iter()
            .filter(|r| r.var_name.eq_ignore_ascii_case("varTargetBone"))
            .flat_map(|r| r.choices.iter().cloned())
            .collect();
        let mut effects = Vec::with_capacity(script.effects.len());
        for fx in &script.effects {
            let caster_bone = fx
                .caster_bone
                .as_deref()
                .or_else(|| role_default_bone(fx.fx_caster_role));
            let target_bone = if fx.projectile_trajectory == ProjectileTrajectory::Ground {
                Some("root")
            } else {
                fx.target_bone
                    .as_deref()
                    .or_else(|| role_default_bone(fx.fx_target_role))
            };
            // An effect slot the script leaves to the default follows the
            // body the script starts on (inferred).
            let default_on_target = start == Start::Hit;
            let resolved = swtor_world::fx::resolve_with_params(
                install,
                &fx.fx,
                default_on_target,
                &fx.params,
            )
            .or_else(|| {
                fx.projectile_speed.map(|spd| {
                    swtor_world::fx::resolve_projectile_fallback(
                        &fx.fx,
                        caster_bone.unwrap_or("fx_muzzle"),
                        target_bone.unwrap_or("vfx_aim01"),
                        spd,
                        fx.projectile_arc.unwrap_or(0.0),
                    )
                })
            });
            let Some(mut resolved) = resolved else {
                effects.push(None);
                continue;
            };
            resolved.is_looping = fx.is_looping;
            resolved.appearance_script = script_name.clone();
            resolved.appearance_hold = hold;
            if let Some(spd) = fx.projectile_speed.filter(|&s| s > 0.01) {
                resolved.attach_projectile_mover(
                    caster_bone.unwrap_or("fx_muzzle"),
                    target_bone.unwrap_or("vfx_aim01"),
                    spd,
                    fx.projectile_arc.unwrap_or(0.0),
                );
            }
            resolved.projectile_start_offset = (fx.projectile_start_offset * 10.0).clamp(0.0, 20.0);
            resolved.projectile_near_distance =
                (fx.projectile_near_distance.unwrap_or(0.0) * 10.0).clamp(0.0, 40.0);
            if fx.projectile_name.is_some() {
                resolved.projectile_name = fx.projectile_name.clone();
            }
            let fx_lower = fx.fx.to_ascii_lowercase();
            if fx_lower.contains("blaster")
                || resolved.emitters.iter().any(|e| {
                    let en = e.name.to_ascii_lowercase();
                    en.contains("blaster_bolt") || en.contains("blasterbolt")
                })
            {
                resolved.is_blaster_bolt = true;
            }
            if fx.projectile_trajectory == ProjectileTrajectory::Straight {
                for arc in &mut resolved.arcs {
                    arc.arc_size = 0.0;
                }
                for m in &mut resolved.models {
                    if let Some(arc) = &mut m.arc {
                        arc.arc_size = 0.0;
                    }
                }
            }
            let speed = fx.projectile_speed.filter(|&s| s > 0.01);
            resolved.dynamic_travel_speed = speed.map(|s| s * 10.0);
            resolved.fallback_travel_time = fx
                .projectile_constant_time
                .or_else(|| speed.map(|s| (12.0 / (s * 10.0)).clamp(0.12, 1.5)));
            resolved.implicit_bindings = fx.implicit_bindings.clone();
            resolved.apply_bone_overrides(caster_bone, target_bone);
            resolved.caster_override = fx.fx_caster.map(map_who);
            resolved.target_override = fx.fx_target.map(map_who);
            if fx.fx_target == Some(Who::Target) && target_bone.is_none() {
                resolved.rolled_target_bones = rolled_bones.clone();
            }
            effects.push(Some(std::sync::Arc::new(resolved)));
        }
        let actor_role_u8 = |r: Option<ActorRole>| -> u8 {
            match r {
                Some(ActorRole::Caster) => 3,
                Some(ActorRole::Target) => 4,
                _ => 2,
            }
        };
        let carrier = |label: &str| ResolvedFx {
            name: format!("{label}:{script_name}"),
            master_name: label.to_string(),
            master_timeout: 0.5,
            appearance_script: script_name.clone(),
            ..Default::default()
        };
        let voices = script
            .voice_cues
            .iter()
            .map(|vc| {
                let evt = if !vc.is_bark {
                    match vc.grunt_event {
                        Some(1) => "Play_voc_grunt_attack_normal".to_string(),
                        Some(2) => "Play_voc_grunt_attack_success".to_string(),
                        Some(9) => "Play_voc_grunt_pain_critical".to_string(),
                        Some(10) => "Play_voc_grunt_pain_light".to_string(),
                        Some(11) => "Play_voc_grunt_pain_normal".to_string(),
                        Some(14) => "Play_voc_grunt_attack_aggro".to_string(),
                        _ => return None,
                    }
                } else {
                    let cnv = vc.bark_cnv.as_deref()?.trim();
                    let line = vc.bark_line?;
                    if cnv.is_empty() || line <= 0 {
                        return None;
                    }
                    let short = cnv.rsplit('.').next().unwrap_or(cnv);
                    format!("Play_vo_{short}_{line}")
                };
                let always_play = vc.always_play_sound || vc.bark_broadcast_filter == Some(1);
                let mut f = carrier("voice");
                f.voice_cues.push((evt, 0.0, actor_role_u8(vc.actor), always_play));
                Some(std::sync::Arc::new(f))
            })
            .collect();
        let weapons = script
            .weapon_events
            .iter()
            .map(|we| {
                let mut f = carrier("weapon");
                f.weapon_events.push((we.kind, 0.0));
                Some(std::sync::Arc::new(f))
            })
            .collect();
        plans.push(ScriptPlan {
            name: script_name.clone(),
            start,
            script,
            effects,
            voices,
            weapons,
            caster_weapons: weapon_slots(weapon),
        });
    }
    plans
}

pub(crate) fn ability_clips_and_fx(
    install: &tor_vfs::Install,
    catalog: &swtor_world::catalog::PrototypeCatalog,
    source: &swtor_world::catalog::InstallSource,
    table: &fmt_swtor::aam::ActionTable,
    name: &str,
    weapon: &str,
) -> (
    Vec<(String, bool)>,
    Vec<swtor_world::fx::ResolvedFx>,
    Vec<swtor_world::fx::ResolvedFx>,
) {
    let Ok(fields) = catalog.fields_by_name(install, name) else {
        return (vec![], vec![], vec![]);
    };
    let ability = swtor_world::abilities::Ability::from_record(name, &fields).with_effects(source);
    let own_scripts = fmt_swtor::gom::epp::ability_scripts(&fields.fields);
    let mut out: Vec<(String, bool)> = vec![];
    let mut fx_use: Vec<swtor_world::fx::ResolvedFx> = Vec::new();
    let mut fx_hit: Vec<swtor_world::fx::ResolvedFx> = Vec::new();
    let mut seen_use: Vec<(
        String,
        Option<swtor_world::fx::AttachTarget>,
        Option<swtor_world::fx::AttachTarget>,
        Option<String>,
        Option<String>,
        f32,
    )> = Vec::new();
    let mut seen_hit: Vec<(
        String,
        Option<swtor_world::fx::AttachTarget>,
        Option<swtor_world::fx::AttachTarget>,
        Option<String>,
        Option<String>,
        f32,
    )> = Vec::new();
    let kept = legacy_kept_scripts(name, weapon, &ability.scripts);
    for script in
        swtor_world::actions::plays(install, catalog, &ability.scripts, table, Some(weapon))
    {
        let s_lower = script.script.to_ascii_lowercase();
        if !kept.iter().any(|k| k.eq_ignore_ascii_case(&script.script)) {
            continue;
        }
        // What this script's appearance waits on before it ends.
        let appearance_hold = swtor_world::fx::AppearanceHold {
            known: true,
            animation: script
                .played
                .iter()
                .any(|p| p.who == fmt_swtor::gom::epp::Who::Caster && !p.overlay),
            projectile: script.effects.iter().any(|o| {
                o.projectile_speed.is_some_and(|s| s > 0.01)
                    || o.projectile_constant_time.is_some_and(|t| t > 0.0)
            }),
            buff: ability.appearances.iter().any(|a| {
                a.script.eq_ignore_ascii_case(&script.script)
                    && matches!(
                        a.origin,
                        swtor_world::abilities::AppearanceOrigin::AppearanceList {
                            on_apply: true,
                            ..
                        }
                    )
            }),
        };
        let mut script_clips: Vec<String> = Vec::new();
        let name_lower = name.to_ascii_lowercase();
        let is_self_shield = s_lower.contains("force_armor")
            || s_lower.contains("static_barrier")
            || s_lower.contains("force_wall")
            || s_lower.contains("force_barrier")
            || s_lower.contains("saber_ward.buff")
            || s_lower.contains("evasion.cast_loop");
        let is_pbaoe_cast =
            name_lower.contains("jedi_knight.sweep") || name_lower.contains("sith_warrior.smash");
        let is_zero_dmg_interrupt = s_lower.contains("distraction");
        for played in script.played {
            if played.who != fmt_swtor::gom::epp::Who::Caster || played.overlay {
                continue;
            }
            let full = played
                .entry
                .as_ref()
                .is_some_and(|e| e.full_body || e.locked);
            let mut candidates = vec![
                played.clip().map(str::to_string),
                Some(played.action.clone()),
            ];
            candidates.extend(network_action_clips(&played.action).into_iter().map(Some));
            for candidate in candidates.into_iter().flatten() {
                if !script_clips.iter().any(|c| c == &candidate) {
                    script_clips.push(candidate.clone());
                }
                if !out.iter().any(|(n, _)| *n == candidate) {
                    out.push((candidate, full));
                }
            }
        }
        let weapon_lower = weapon.to_ascii_lowercase();
        let is_dual_wield = weapon_lower.contains("dual") || weapon_lower.contains("staff");
        let step_passes_raw = |step: usize| -> bool {
            let Some((_, conds)) = script.step_conditions.iter().find(|(s, _)| *s == step) else {
                return true;
            };
            for cond in conds {
                match cond.kind {
                    // IfDeathBlow(8), IfNotInCombat(14), IfInCover(15), IfStealthed(19), IfMounted(42)
                    8 | 14 | 15 | 19 | 42 => return false,
                    // IfEffResult(17): skip steps gated strictly on Miss(30), Parry(31),
                    // Deflect(53), Dodge(62), Immune(10), or Resisted(3).
                    17 if !cond.int_values.is_empty()
                        && !cond.int_values.iter().any(|&v| v == 1 || v == 32) =>
                    {
                        return false;
                    }
                    // IfNotEffResult(18): skip if it excludes effResultOk(1).
                    18 if cond.int_values.contains(&1) => return false,
                    _ => {}
                }
            }
            true
        };
        let step_passes = |step: usize| -> bool {
            if let Some((_, conds)) = script.step_conditions.iter().find(|(s, _)| *s == step)
                && conds.iter().any(|c| c.kind == 29)
                && step > 1
                && step_passes_raw(step - 1)
            {
                // Else(29): skip when the preceding sibling step passed.
                return false;
            }
            step_passes_raw(step)
        };
        let role_default_bone =
            |role: Option<fmt_swtor::gom::epp::ActorRole>| -> Option<&'static str> {
                use fmt_swtor::gom::epp::ActorRole;
                match role? {
                    ActorRole::CasterPrimaryMelee => Some("fx_saber"),
                    ActorRole::CasterSecondaryMelee => Some("leftweapon"),
                    ActorRole::CasterPrimaryRanged => Some("fx_muzzle"),
                    ActorRole::CasterSecondaryRanged => Some("leftweapon"),
                    ActorRole::TargetPrimaryMelee => Some("fx_clash"),
                    _ => None,
                }
            };
        let is_caster_script = s_lower.contains(".cast_instant")
            || s_lower.contains(".cast_loop")
            || s_lower.contains(".channel_")
            || s_lower.ends_with(".loop")
            || s_lower.contains(".loop_player")
            || s_lower.ends_with(".ground")
            || s_lower.ends_with(".aoe")
            || s_lower.contains(".gtaoe_reticle.")
            || s_lower.ends_with(".choke_start")
            || s_lower.ends_with("_cast")
            || s_lower.ends_with("_real")
            || s_lower.ends_with(".jet_engage");
        let landing = !is_caster_script
            && !own_scripts
                .iter()
                .any(|s| s.eq_ignore_ascii_case(&script.script));
        let script_proj_speed = script
            .effects
            .iter()
            .find_map(|o| o.projectile_speed.filter(|&s| s > 0.01));
        let mut script_proj_travel = script.effects.iter().find_map(|o| {
            o.projectile_constant_time.or_else(|| {
                o.projectile_speed
                    .filter(|&s| s > 0.01)
                    .map(|s| (12.0 / (s * 10.0)).clamp(0.15, 0.9))
            })
        });
        let mut cached_clip_len: Option<Option<f32>> = None;
        let mut cached_triggers: std::collections::HashMap<u32, Vec<f32>> =
            std::collections::HashMap::new();
        for fx in &script.effects {
            if !step_passes(fx.step) {
                continue;
            }
            if !is_dual_wield
                && matches!(
                    fx.fx_caster_role,
                    Some(
                        fmt_swtor::gom::epp::ActorRole::CasterSecondaryMelee
                            | fmt_swtor::gom::epp::ActorRole::CasterSecondaryRanged
                    )
                )
                || (!is_dual_wield
                    && matches!(
                        fx.fx_target_role,
                        Some(
                            fmt_swtor::gom::epp::ActorRole::CasterSecondaryMelee
                                | fmt_swtor::gom::epp::ActorRole::CasterSecondaryRanged
                        )
                    ))
            {
                continue;
            }
            let fx_lower = fx.fx.to_ascii_lowercase();
            if fx_lower.contains("target_reticle_gtaoe")
                || fx_lower.contains("ordnance_onslaught_rocketbackpack")
                || (s_lower.contains("force_lightning") && fx.fx.trim() == "250")
            {
                continue;
            }
            // Skip deflect/miss-only projectile-hit steps (e.g. Hammer Shot / Rapid Shots
            // step 11 `163` lightsaber clash & ricochet bolt) whose triggering deflect
            // projectile step was filtered out by `step_passes`.
            if fx.on_projectile_hit
                && (matches!(
                    fx.fx_caster_role,
                    Some(fmt_swtor::gom::epp::ActorRole::TargetPrimaryMelee)
                ) || matches!(
                    fx.fx_target_role,
                    Some(fmt_swtor::gom::epp::ActorRole::TargetPrimaryMelee)
                ) || fx.projectile_trajectory
                    == fmt_swtor::gom::epp::ProjectileTrajectory::Miss)
            {
                continue;
            }
            let is_channel_beam = (s_lower.contains(".channel_loop")
                || (s_lower.contains("sweeping_gunfire") && !s_lower.contains("impact")))
                && !fx.on_projectile_hit;
            let on_hit = if is_self_shield
                || is_zero_dmg_interrupt
                || (is_pbaoe_cast && fx_lower.contains("jk_guardian_leap_landing"))
            {
                false
            } else {
                landing
                    || fx.on_projectile_hit
                    || (!is_channel_beam && swtor_world::sfx::plays_on_hit(fx.trigger))
            };
            let (bucket, seen) = if on_hit {
                (&mut fx_hit, &mut seen_hit)
            } else {
                (&mut fx_use, &mut seen_use)
            };
            let Some(mut resolved) = swtor_world::fx::resolve_with_params(
                install, &fx.fx, on_hit, &fx.params,
            )
            .or_else(|| {
                fx.projectile_speed.map(|spd| {
                    swtor_world::fx::resolve_projectile_fallback(
                        &fx.fx,
                        fx.caster_bone
                            .as_deref()
                            .or_else(|| role_default_bone(fx.fx_caster_role))
                            .unwrap_or("fx_muzzle"),
                        fx.target_bone
                            .as_deref()
                            .or_else(|| role_default_bone(fx.fx_target_role))
                            .unwrap_or("vfx_aim01"),
                        spd,
                        fx.projectile_arc.unwrap_or(0.0),
                    )
                })
            }) else {
                continue;
            };
            resolved.is_looping = fx.is_looping;
            resolved.appearance_script = script.script.clone();
            resolved.appearance_hold = appearance_hold;
            if let Some(spd) = fx.projectile_speed.filter(|&s| s > 0.01).or_else(|| {
                (!resolved.arcs.is_empty())
                    .then_some(script_proj_speed)
                    .flatten()
            }) {
                let src_b = fx
                    .caster_bone
                    .as_deref()
                    .or_else(|| role_default_bone(fx.fx_caster_role))
                    .unwrap_or("fx_muzzle");
                let dst_b = fx
                    .target_bone
                    .as_deref()
                    .or_else(|| role_default_bone(fx.fx_target_role))
                    .unwrap_or("vfx_aim01");
                resolved.attach_projectile_mover(
                    src_b,
                    dst_b,
                    spd,
                    fx.projectile_arc.unwrap_or(0.0),
                );
                if let Some(arc) = resolved.arcs.first() {
                    script_proj_travel = Some(arc.duration);
                }
            }
            resolved.projectile_start_offset = (fx.projectile_start_offset * 10.0).clamp(0.0, 20.0);
            resolved.projectile_near_distance =
                (fx.projectile_near_distance.unwrap_or(0.0) * 10.0).clamp(0.0, 40.0);
            if fx.projectile_name.is_some() {
                resolved.projectile_name = fx.projectile_name.clone();
            }
            if fx_lower.contains("blaster")
                || resolved.emitters.iter().any(|e| {
                    let en = e.name.to_ascii_lowercase();
                    en.contains("blaster_bolt") || en.contains("blasterbolt")
                })
            {
                resolved.is_blaster_bolt = true;
            }
            if fx.projectile_trajectory == fmt_swtor::gom::epp::ProjectileTrajectory::Straight {
                for arc in &mut resolved.arcs {
                    arc.arc_size = 0.0;
                }
                for m in &mut resolved.models {
                    if let Some(arc) = &mut m.arc {
                        arc.arc_size = 0.0;
                    }
                }
            }
            let travel_time = fx.projectile_constant_time.or_else(|| {
                fx.projectile_speed
                    .filter(|&s| s > 0.01)
                    .map(|s| (12.0 / (s * 10.0)).clamp(0.12, 1.5))
            });
            resolved.dynamic_travel_speed =
                fx.projectile_speed.filter(|&s| s > 0.01).map(|s| s * 10.0);
            resolved.fallback_travel_time = travel_time;
            resolved.implicit_bindings = fx.implicit_bindings.clone();
            let eff_caster_bone = fx
                .caster_bone
                .as_deref()
                .or_else(|| role_default_bone(fx.fx_caster_role));
            let eff_target_bone =
                if fx.projectile_trajectory == fmt_swtor::gom::epp::ProjectileTrajectory::Ground {
                    Some("root")
                } else {
                    fx.target_bone
                        .as_deref()
                        .or_else(|| role_default_bone(fx.fx_target_role))
                };
            resolved.apply_bone_overrides(eff_caster_bone, eff_target_bone);
            let map_who = |w: fmt_swtor::gom::epp::Who| match w {
                fmt_swtor::gom::epp::Who::Caster => swtor_world::fx::AttachTarget::Caster,
                fmt_swtor::gom::epp::Who::Target => swtor_world::fx::AttachTarget::Target,
            };
            if is_self_shield || (is_pbaoe_cast && fx_lower.contains("jk_guardian_leap_landing")) {
                resolved.caster_override = Some(swtor_world::fx::AttachTarget::Caster);
                resolved.target_override = Some(swtor_world::fx::AttachTarget::Caster);
            } else {
                resolved.caster_override = fx.fx_caster.map(map_who);
                resolved.target_override = fx.fx_target.map(map_who);
            }
            if fx.on_projectile_hit
                && let Some(pt) = script_proj_travel
            {
                resolved.instance_start_delay += pt;
            }
            if fx.on_appearance_end {
                let len =
                    *cached_clip_len.get_or_insert_with(|| clip_length(install, &script_clips));
                resolved.instance_start_delay += len.unwrap_or(0.6);
            }
            if let Some(handle) = fx.handle.as_deref().filter(|h| !h.is_empty())
                && let Some(stop_cmd) = script
                    .stop_effects
                    .iter()
                    .find(|s| s.handle.eq_ignore_ascii_case(handle) && step_passes(s.step))
            {
                let stop_time = stop_cmd
                    .trigger
                    .filter(|&t| t != 0)
                    .and_then(|t| {
                        cached_triggers
                            .entry(t)
                            .or_insert_with(|| clip_trigger_times(install, &script_clips, t))
                            .first()
                            .copied()
                    })
                    .or_else(|| {
                        *cached_clip_len.get_or_insert_with(|| clip_length(install, &script_clips))
                    });
                if let Some(st) = stop_time.filter(|&t| t > 0.05) {
                    resolved.stop_after = Some(st);
                }
            }
            let cb_key = eff_caster_bone.map(|s| s.to_ascii_lowercase());
            let tb_key = eff_target_bone.map(|s| s.to_ascii_lowercase());
            let mut trigger_delays = match fx.trigger {
                Some(t) if t != 0 && !on_hit => cached_triggers
                    .entry(t)
                    .or_insert_with(|| clip_trigger_times(install, &script_clips, t))
                    .clone(),
                _ => Vec::new(),
            };
            if trigger_delays.is_empty()
                && let Some(t) = fx.trigger.filter(|&t| t != 0 && !on_hit)
                && let Some(hn) = script
                    .hit_notes
                    .iter()
                    .find(|h| h.note == t && step_passes(h.step))
            {
                let hn_delay = hn
                    .trigger
                    .filter(|&ht| ht != 0)
                    .and_then(|ht| {
                        cached_triggers
                            .entry(ht)
                            .or_insert_with(|| clip_trigger_times(install, &script_clips, ht))
                            .first()
                            .copied()
                    })
                    .unwrap_or(0.0);
                trigger_delays.push(hn_delay);
            }
            if trigger_delays.is_empty() {
                // Skip effects gated on a non-built-in animation/hit note trigger (> 2)
                // that never fired on the clip and is not listed in `TRIGGERS_GUARANTEED`
                // (e.g., Force Lightning step 4 `effect 250` on note 48).
                if let Some(t) = fx.trigger
                    && t > 2
                    && !on_hit
                    && !script.guaranteed_steps.contains(&fx.step)
                    && fx.projectile_speed.is_none()
                    && fx.projectile_constant_time.is_none()
                    && !s_lower.contains("sweeping_gunfire")
                {
                    continue;
                }
                if !seen.iter().any(|(n, co, to, cb, tb, d)| {
                    n.eq_ignore_ascii_case(&resolved.name)
                        && *co == resolved.caster_override
                        && *to == resolved.target_override
                        && *cb == cb_key
                        && *tb == tb_key
                        && (*d - resolved.instance_start_delay).abs() < 0.02
                }) {
                    seen.push((
                        resolved.name.clone(),
                        resolved.caster_override,
                        resolved.target_override,
                        cb_key,
                        tb_key,
                        resolved.instance_start_delay,
                    ));
                    bucket.push(resolved);
                }
            } else {
                for delay in trigger_delays {
                    let mut timed = resolved.clone();
                    timed.instance_start_delay += delay;
                    if !seen.iter().any(|(n, co, to, cb, tb, d)| {
                        n.eq_ignore_ascii_case(&timed.name)
                            && *co == timed.caster_override
                            && *to == timed.target_override
                            && *cb == cb_key
                            && *tb == tb_key
                            && (*d - timed.instance_start_delay).abs() < 0.02
                    }) {
                        seen.push((
                            timed.name.clone(),
                            timed.caster_override,
                            timed.target_override,
                            cb_key.clone(),
                            tb_key.clone(),
                            timed.instance_start_delay,
                        ));
                        bucket.push(timed);
                    }
                }
            }
        }
        let actor_role_u8 = |r: Option<fmt_swtor::gom::epp::ActorRole>| -> u8 {
            use fmt_swtor::gom::epp::ActorRole;
            match r {
                Some(ActorRole::Global) => 2,
                Some(ActorRole::Caster) => 3,
                Some(ActorRole::Target) => 4,
                _ => 2,
            }
        };
        let shakes: Vec<(f32, f32, u8)> = script
            .camera_shakes
            .iter()
            .filter(|sh| step_passes(sh.step) && sh.magnitude > 0.0001 && sh.duration > 0.01)
            .map(|sh| (sh.magnitude, sh.duration, actor_role_u8(sh.actor)))
            .collect();
        if !shakes.is_empty() {
            if let Some(first) = fx_hit.first_mut().or_else(|| fx_use.first_mut()) {
                first.camera_shakes.extend(shakes);
            } else {
                let mut shake_only = swtor_world::fx::ResolvedFx {
                    name: format!("shake:{}", script.script),
                    master_timeout: shakes.iter().map(|(_, d, _)| *d).fold(0.5f32, f32::max),
                    camera_shakes: shakes,
                    ..Default::default()
                };
                shake_only.master_name = "shake".to_string();
                fx_use.push(shake_only);
            }
        }
        let wevts: Vec<(i64, f32)> = script
            .weapon_events
            .iter()
            .filter(|we| step_passes(we.step))
            .map(|we| {
                let d = we
                    .trigger
                    .filter(|&t| t != 0)
                    .and_then(|t| {
                        cached_triggers
                            .entry(t)
                            .or_insert_with(|| clip_trigger_times(install, &script_clips, t))
                            .first()
                            .copied()
                    })
                    .unwrap_or(0.0);
                (we.kind, d)
            })
            .collect();
        let vcues: Vec<(String, f32, u8, bool)> = script
            .voice_cues
            .iter()
            .filter(|vc| step_passes(vc.step))
            .filter_map(|vc| {
                let evt = if !vc.is_bark {
                    match vc.grunt_event {
                        Some(1) => "Play_voc_grunt_attack_normal".to_string(),
                        Some(2) => "Play_voc_grunt_attack_success".to_string(),
                        Some(9) => "Play_voc_grunt_pain_critical".to_string(),
                        Some(10) => "Play_voc_grunt_pain_light".to_string(),
                        Some(11) => "Play_voc_grunt_pain_normal".to_string(),
                        Some(14) => "Play_voc_grunt_attack_aggro".to_string(),
                        _ => return None,
                    }
                } else {
                    let cnv = vc.bark_cnv.as_deref()?.trim();
                    let line = vc.bark_line?;
                    if cnv.is_empty() || line <= 0 {
                        return None;
                    }
                    let short = cnv.rsplit('.').next().unwrap_or(cnv);
                    format!("Play_vo_{short}_{line}")
                };
                let d = vc
                    .trigger
                    .filter(|&t| t != 0)
                    .and_then(|t| {
                        cached_triggers
                            .entry(t)
                            .or_insert_with(|| clip_trigger_times(install, &script_clips, t))
                            .first()
                            .copied()
                    })
                    .unwrap_or(0.0);
                // Broadcast filter `1` (self/local) or `AlwaysPlaySound` bypasses 3D culling.
                let always_play = vc.always_play_sound || vc.bark_broadcast_filter == Some(1);
                Some((evt, d, actor_role_u8(vc.actor), always_play))
            })
            .collect();
        let rolled_bones: Vec<(String, i64)> = script
            .rolls
            .iter()
            .filter(|r| step_passes(r.step) && r.var_name.eq_ignore_ascii_case("varTargetBone"))
            .flat_map(|r| r.choices.iter().cloned())
            .collect();
        if (!wevts.is_empty() || !vcues.is_empty() || !rolled_bones.is_empty())
            && let Some(first) = fx_use.first_mut().or_else(|| fx_hit.first_mut())
        {
            first.weapon_events.extend(wevts);
            first.voice_cues.extend(vcues);
            if first.rolled_target_bones.is_empty() {
                first.rolled_target_bones = rolled_bones;
            }
        }
    }
    fx_use.truncate(24);
    fx_hit.truncate(24);
    (out, fx_use, fx_hit)
}

/// Smoothly ramps volume for FX sound cues with `fade_in` and stop-event-driven `fade_out`.
#[derive(Component)]
pub(crate) struct FxSoundFade {
    pub(crate) age: f32,
    pub(crate) target_vol: f32,
    pub(crate) fade_in: f32,
    pub(crate) fade_out: f32,
    pub(crate) stopping: bool,
    pub(crate) stop_age: f32,
}

/// Live per-frame 3D attenuation state for a playing FX sound.
#[derive(Component)]
pub(crate) struct FxSound3d {
    pub(crate) base_vol: f32,
    pub(crate) world_pos: Vec3,
    pub(crate) source_entity: Option<EntityId>,
    pub(crate) min_distance: f32,
    pub(crate) max_distance: f32,
    pub(crate) cutoff_distance: f32,
    pub(crate) volume_outside_cones: f32,
}

/// Delayed FX sound waiting on `@audiostartdelay` or `_fxStartDelay`.
#[derive(Component)]
pub(crate) struct DelayedFxSound {
    pub(crate) remaining: f32,
    pub(crate) ev: viewer_bodies::fx::AttenuatedSoundEvent,
}

/// Tags a playing FX sound with its Wwise `stop_event` so it can be stopped early.
#[derive(Component)]
pub(crate) struct FxSoundTag {
    pub(crate) stop_event: String,
}

/// Background WEM→OGG decode task for a first-time FX sound event.
#[derive(Component)]
pub(crate) struct PendingFxSound {
    pub(crate) event_key: String,
    pub(crate) sref: swtor_world::sfx::SoundRef,
    pub(crate) ev: viewer_bodies::fx::AttenuatedSoundEvent,
    pub(crate) task: bevy::tasks::Task<Option<Vec<u8>>>,
}

pub(crate) fn spawn_fx_sound_entity(
    commands: &mut Commands,
    handle: Handle<AudioSource>,
    ev: &viewer_bodies::fx::AttenuatedSoundEvent,
    effects_volume: f32,
) -> bool {
    let target_vol = (effects_volume * ev.gain).clamp(0.0, 2.0);
    if target_vol <= 0.01 {
        return false;
    }
    let start_vol = if ev.fade_in > 0.02 { 0.01 } else { target_vol };
    let mut ec = commands.spawn((
        viewer_music::sfx::AbilitySound,
        AudioPlayer(handle),
        PlaybackSettings::DESPAWN.with_volume(bevy::audio::Volume::Linear(start_vol)),
    ));
    if !ev.stop_event.is_empty() {
        ec.insert(FxSoundTag {
            stop_event: ev.stop_event.clone(),
        });
    }
    if ev.fade_in > 0.02 || ev.fade_out > 0.02 {
        ec.insert(FxSoundFade {
            age: 0.0,
            target_vol,
            fade_in: ev.fade_in,
            fade_out: ev.fade_out,
            stopping: false,
            stop_age: 0.0,
        });
    }
    if ev.is_3d
        && !ev.always_play
        && let Some(world_pos) = ev.world_pos
    {
        ec.insert(FxSound3d {
            base_vol: target_vol,
            world_pos,
            source_entity: ev.source_entity,
            min_distance: ev.min_distance,
            max_distance: ev.max_distance,
            cutoff_distance: ev.cutoff_distance,
            volume_outside_cones: ev.volume_outside_cones,
        });
    }
    true
}

/// Drains `viewer_bodies::fx::FxSoundQueue` and plays 3D-attenuated `_fx3DSoundList`
/// / `_fxSoundList` events through Bevy's audio player with async WEM decoding.
#[allow(clippy::too_many_arguments)]
/// A sound event written as a start and stop pair, `Play_x,Stop_x`: the
/// two events. `None` for a single event.
fn split_event_pair(event: &str) -> Option<(String, String)> {
    let (start, stop) = event.split_once(',')?;
    let (start, stop) = (start.trim(), stop.trim());
    (!start.is_empty()).then(|| (start.to_string(), stop.to_string()))
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn play_fx_sounds(
    mut commands: Commands,
    time: Res<Time>,
    mut queue: ResMut<viewer_bodies::fx::FxSoundQueue>,
    install: Option<Res<viewer::SharedInstall>>,
    banks: Option<Res<viewer_music::sfx::SfxBanks>>,
    sounds: Option<ResMut<viewer_music::sfx::AbilitySounds>>,
    mut audio: ResMut<Assets<AudioSource>>,
    playing: Query<(), With<viewer_music::sfx::AbilitySound>>,
    mut tagged: Query<(Entity, &FxSoundTag, Option<&mut FxSoundFade>)>,
    mut delayed: Query<(Entity, &mut DelayedFxSound)>,
    mut pending: Query<(Entity, &mut PendingFxSound)>,
) {
    let _slow = SlowSystem::new("play_fx_sounds");
    let dt = time.delta_secs();
    for (ent, mut d) in &mut delayed {
        d.remaining -= dt;
        if d.remaining <= 0.0 {
            let mut ev = d.ev.clone();
            ev.delay = 0.0;
            queue.0.push(ev);
            commands.entity(ent).try_despawn();
        }
    }
    let tune = viewer::tune::Music::current();
    let mut count = playing.iter().count();

    // Poll any in-flight async FX sound decode tasks first.
    if let Some(mut sounds) = sounds {
        for (ent, mut p) in &mut pending {
            if let Some(decoded) =
                bevy::tasks::futures_lite::future::block_on(bevy::tasks::poll_once(&mut p.task))
            {
                if std::env::var("OPENHERO_FX_LOG").is_ok_and(|v| v == "1") {
                    eprintln!(
                        "fx sound {}: {}",
                        p.event_key,
                        if decoded.is_some() {
                            "decoded, playing"
                        } else {
                            "would not decode"
                        }
                    );
                }
                let handle = decoded.map(|ogg| audio.add(AudioSource { bytes: ogg.into() }));
                sounds.files.insert(p.sref, handle.clone());
                let entry = sounds.by_event.entry(p.event_key.clone()).or_default();
                if let Some(h) = handle {
                    entry.push(h.clone());
                    if count < viewer_music::sfx::MOST_SOUNDS
                        && spawn_fx_sound_entity(&mut commands, h, &p.ev, tune.effects_volume)
                    {
                        count += 1;
                    }
                }
                commands.entity(ent).try_despawn();
            }
        }

        if queue.0.is_empty() {
            return;
        }
        let events = std::mem::take(&mut queue.0);
        let (Some(install), Some(banks)) = (install, banks) else {
            return;
        };
        for mut ev in events {
            // Some effects write their loop's start and stop as one pair
            // (`Play_…loop,Stop_…loop`): the bank knows them apart.
            if let Some((start, stop)) = split_event_pair(&ev.start_event) {
                if ev.stop_event.is_empty() {
                    ev.stop_event = stop;
                }
                ev.start_event = start;
            }
            if ev.delay > 0.01 && !ev.start_event.is_empty() {
                commands.spawn(DelayedFxSound {
                    remaining: ev.delay,
                    ev,
                });
                continue;
            }
            // Stop-only cue emitted when an FxInstance ends or is cancelled.
            if ev.start_event.is_empty() {
                if !ev.stop_event.is_empty() {
                    for (ent, tag, fade_opt) in &mut tagged {
                        if tag.stop_event.eq_ignore_ascii_case(&ev.stop_event) {
                            if let Some(mut fade) = fade_opt {
                                let fo = ev.fade_out.max(fade.fade_out);
                                if fo > 0.02 {
                                    fade.stopping = true;
                                    fade.fade_out = fo;
                                } else {
                                    commands.entity(ent).try_despawn();
                                }
                            } else if ev.fade_out > 0.02 {
                                commands.entity(ent).insert(FxSoundFade {
                                    age: 0.0,
                                    target_vol: tune.effects_volume.clamp(0.05, 2.0),
                                    fade_in: 0.0,
                                    fade_out: ev.fade_out,
                                    stopping: true,
                                    stop_age: 0.0,
                                });
                            } else {
                                commands.entity(ent).try_despawn();
                            }
                        }
                    }
                }
                continue;
            }
            if count >= viewer_music::sfx::MOST_SOUNDS {
                continue;
            }
            let key = ev.start_event.to_ascii_lowercase();
            if let Some(choices) = sounds.by_event.get(&key) {
                if std::env::var("OPENHERO_FX_LOG").is_ok_and(|v| v == "1") {
                    eprintln!("fx sound {key}: {} cached", choices.len());
                }
                if let Some(h) = choices.first()
                    && spawn_fx_sound_entity(&mut commands, h.clone(), &ev, tune.effects_volume)
                {
                    count += 1;
                }
                continue;
            }
            // Pick only one variation to decode instead of decoding every variation.
            let Some(sref) = banks.0.event(&ev.start_event).into_iter().flatten().next() else {
                if std::env::var("OPENHERO_FX_LOG").is_ok_and(|v| v == "1") {
                    eprintln!("fx sound {key}: no such event in the banks");
                }
                sounds.by_event.insert(key, Vec::new());
                continue;
            };
            if let Some(cached) = sounds.files.get(&sref).cloned() {
                let choices = cached.into_iter().collect::<Vec<_>>();
                if let Some(h) = choices.first()
                    && spawn_fx_sound_entity(&mut commands, h.clone(), &ev, tune.effects_volume)
                {
                    count += 1;
                }
                sounds.by_event.insert(key, choices);
                continue;
            }
            // Skip duplicate in-flight decode for the same event key.
            if pending.iter().any(|(_, p)| p.event_key == key) {
                continue;
            }
            let install_arc = install.0.clone();
            let banks_arc = banks.0.clone();
            let task = bevy::tasks::AsyncComputeTaskPool::get()
                .spawn(async move { banks_arc.ogg(&install_arc, sref).ok() });
            commands.spawn(PendingFxSound {
                event_key: key,
                sref,
                ev,
                task,
            });
        }
    } else {
        queue.0.clear();
    }
}

pub(crate) fn step_fx_sound_fades(
    mut commands: Commands,
    time: Res<Time>,
    cameras: Query<&GlobalTransform, With<MainCamera>>,
    bodies: Query<(&Body, &GlobalTransform)>,
    mut sinks: Query<(
        Entity,
        Option<&mut FxSoundFade>,
        Option<&FxSound3d>,
        &mut AudioSink,
    )>,
) {
    let dt = time.delta_secs();
    let cam_pos = cameras.iter().next().map(|xf| xf.translation());
    for (entity, fade_opt, sound3d_opt, mut sink) in &mut sinks {
        if fade_opt.is_none() && sound3d_opt.is_none() {
            continue;
        }
        let mut atten = 1.0f32;
        if let (Some(s3d), Some(cp)) = (sound3d_opt, cam_pos) {
            let (sp, sfwd) = s3d
                .source_entity
                .and_then(|id| {
                    bodies
                        .iter()
                        .find(|(b, _)| b.0 == id)
                        .map(|(_, xf)| (xf.translation(), Some(xf.forward().as_vec3())))
                })
                .unwrap_or((s3d.world_pos, None));
            let dist = cp.distance(sp);
            let cut = if s3d.cutoff_distance > 0.1 {
                s3d.cutoff_distance
            } else if s3d.max_distance > 0.1 {
                s3d.max_distance
            } else {
                60.0
            };
            if dist >= cut {
                atten = 0.0;
            } else if dist > s3d.min_distance {
                let span = (cut - s3d.min_distance).max(1.0);
                atten = (1.0 - (dist - s3d.min_distance) / span).clamp(0.0, 1.0);
            }
            if s3d.volume_outside_cones < 0.999
                && let Some(fwd) = sfwd
            {
                let to_cam = (cp - sp).normalize_or_zero();
                let cone_t = ((fwd.normalize_or_zero().dot(to_cam) + 0.25) / 0.75).clamp(0.0, 1.0);
                atten *= s3d.volume_outside_cones + (1.0 - s3d.volume_outside_cones) * cone_t;
            }
        }
        let mut vol = sound3d_opt.map_or(1.0, |s| s.base_vol);
        if let Some(mut fade) = fade_opt {
            fade.age += dt;
            vol = fade.target_vol;
            if fade.stopping && fade.fade_out > 0.02 {
                fade.stop_age += dt;
                let fo_t = (fade.stop_age / fade.fade_out).clamp(0.0, 1.0);
                vol *= 1.0 - fo_t;
                if fo_t >= 1.0 {
                    commands.entity(entity).try_despawn();
                    continue;
                }
            } else if fade.fade_in > 0.02 && fade.age < fade.fade_in {
                vol *= (fade.age / fade.fade_in).clamp(0.0, 1.0);
            } else if fade.fade_out <= 0.02 {
                commands.entity(entity).remove::<FxSoundFade>();
            }
        }
        sink.set_volume(bevy::audio::Volume::Linear((vol * atten).clamp(0.0, 2.0)));
    }
}

/// Marks a looping combat audio entity (lightsaber hum or saberlock clash loop)
/// so it can be cleanly despawned when the blade extinguishes or the lock ends.
#[derive(Component)]
pub(crate) struct CombatLoopSound {
    pub(crate) owner: EntityId,
    pub(crate) kind: viewer_bodies::driven::LoopKind,
}

/// Drains `viewer_bodies::driven::CombatSoundQueue` and plays 3D-attenuated
/// combat and footstep Wwise events (including looping saber hum and saberlock
/// clash loops).
#[allow(clippy::too_many_arguments)]
pub(crate) fn play_combat_sounds(
    mut commands: Commands,
    mut queue: ResMut<viewer_bodies::driven::CombatSoundQueue>,
    sounds: Option<Res<viewer_music::sfx::AbilitySounds>>,
    audio_sources: Res<Assets<AudioSource>>,
    mut scaled_audio: ResMut<Assets<viewer_music::sfx::ScaledAudio>>,
    camera: Query<&GlobalTransform, With<MainCamera>>,
    playing: Query<(), With<viewer_music::sfx::AbilitySound>>,
    loops: Query<(Entity, &CombatLoopSound)>,
    mut rng: Local<u64>,
    mut bags: Local<std::collections::HashMap<String, Vec<usize>>>,
    mut last_pick: Local<std::collections::HashMap<String, usize>>,
) {
    if queue.0.is_empty() {
        return;
    }
    let events = std::mem::take(&mut queue.0);
    let Some(sounds) = sounds else {
        return;
    };
    if !viewer_music::music_enabled() {
        return;
    }
    let tune = viewer::tune::Music::current();
    let ear = camera
        .single()
        .map(|t| t.translation())
        .unwrap_or(Vec3::ZERO);
    let mut count = playing.iter().count();
    if *rng == 0 {
        *rng = 0x9e37_79b9_7f4a_7c15;
    }
    for ev in events {
        if let Some((owner, kind)) = ev.stop_loop {
            for (ent, tag) in &loops {
                if tag.owner == owner && tag.kind == kind {
                    commands.entity(ent).try_despawn();
                }
            }
            if ev.event.is_empty() {
                continue;
            }
        }
        if ev.event.is_empty() || count >= viewer_music::sfx::MOST_SOUNDS {
            continue;
        }
        let key = ev.event.to_ascii_lowercase();
        let Some(choices) = sounds.by_event.get(&key) else {
            continue;
        };
        if choices.is_empty() {
            continue;
        }
        let is_loco = matches!(
            ev.event,
            swtor_world::combat_audio::FOOTSTEP_RUN
                | swtor_world::combat_audio::FOOTSTEP_WALK
                | swtor_world::combat_audio::ARMOR_FOLEY
                | swtor_world::combat_audio::BODY_LAND
        );
        let reach = if is_loco {
            tune.footstep_reach.max(1.0)
        } else {
            tune.effects_reach.max(1.0)
        };
        let loco_scale = if is_loco {
            tune.footstep_volume.clamp(0.0, 2.0)
        } else {
            1.0
        };
        let dist = ev.at.distance(ear);
        let fade = (1.0 - dist / reach).clamp(0.0, 1.0);
        let vol = (tune.effects_volume * ev.gain * loco_scale * fade * fade).clamp(0.0, 1.5);
        if vol <= 0.0002 {
            continue;
        }
        // Per-event shuffle bag so every unique variant plays before any
        // repeats, and refilling a bag never immediately repeats the last pick.
        let bag = bags.entry(key.clone()).or_default();
        if bag.is_empty() {
            bag.extend(0..choices.len());
            for i in (1..bag.len()).rev() {
                *rng = rng.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
                let j = ((*rng >> 32) as usize) % (i + 1);
                bag.swap(i, j);
            }
            if bag.len() > 1 && last_pick.get(&key).copied() == bag.last().copied() {
                let last_idx = bag.len() - 1;
                bag.swap(0, last_idx);
            }
        }
        let pick = bag.pop().unwrap_or(0) % choices.len();
        last_pick.insert(key, pick);
        let handle = choices[pick].clone();
        // Match SWTOR's authored +-80 cents pitch variation and subtle gain
        // jitter on locomotion footsteps and foley so strides do not sound
        // repetitive.
        let (speed, jitter_vol) = if is_loco {
            *rng = rng.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
            let u1 = ((*rng >> 32) as f32) / (u32::MAX as f32);
            *rng = rng.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
            let u2 = ((*rng >> 32) as f32) / (u32::MAX as f32);
            let speed = 0.955 + u1 * 0.092;
            let v = (vol * (0.88 + u2 * 0.24)).clamp(0.0, 1.5);
            (speed, v)
        } else {
            (1.0, vol)
        };
        if let Some((owner, kind)) = ev.start_loop {
            for (ent, tag) in &loops {
                if tag.owner == owner && tag.kind == kind {
                    commands.entity(ent).try_despawn();
                }
            }
            commands.spawn((
                viewer_music::sfx::AbilitySound,
                CombatLoopSound { owner, kind },
                AudioPlayer(handle),
                PlaybackSettings::LOOP.with_volume(bevy::audio::Volume::Linear(jitter_vol)),
            ));
        } else if let Some(src) = audio_sources.get(&handle) {
            let scaled = scaled_audio.add(viewer_music::sfx::ScaledAudio {
                source: src.clone(),
                gain: jitter_vol,
            });
            commands.spawn((
                viewer_music::sfx::AbilitySound,
                AudioPlayer(scaled),
                PlaybackSettings::DESPAWN.with_speed(speed),
            ));
        } else {
            commands.spawn((
                viewer_music::sfx::AbilitySound,
                AudioPlayer(handle),
                PlaybackSettings::DESPAWN
                    .with_volume(bevy::audio::Volume::Linear(jitter_vol))
                    .with_speed(speed),
            ));
        }
        count += 1;
    }
}

/// Reads the sounds of every ability in `kit` that has none yet, turning
/// each sound file into an audio asset once.
pub(crate) fn load_kit_sounds(
    install: &tor_vfs::Install,
    source: &swtor_world::catalog::InstallSource,
    banks: &swtor_world::sfx::SoundBanks,
    audio: &mut Assets<AudioSource>,
    sounds: &mut viewer_music::sfx::AbilitySounds,
    kit: &swtor_world::arsenal::Kit,
) {
    for (def, name) in &kit.abilities {
        if sounds.by_ability.contains_key(&def.id) {
            continue;
        }
        let (used, hit) = ability_sounds(install, source.catalog, source, name, banks);
        let mut to_handles = |sets: Vec<Vec<swtor_world::sfx::SoundRef>>| {
            sets.into_iter()
                .map(|set| {
                    set.into_iter()
                        .filter_map(|s| {
                            if !sounds.files.contains_key(&s) {
                                let handle = match banks.ogg(install, s) {
                                    Ok(ogg) => Some(audio.add(AudioSource { bytes: ogg.into() })),
                                    Err(_) => {
                                        sounds.failed += 1;
                                        None
                                    }
                                };
                                sounds.files.insert(s, handle);
                            }
                            sounds.files[&s].clone()
                        })
                        .collect::<Vec<_>>()
                })
                .filter(|c| !c.is_empty())
                .collect::<Vec<_>>()
        };
        let (used, hit) = (to_handles(used), to_handles(hit));
        sounds.by_ability.insert(def.id, (used, hit));
    }
}

/// Places the enemy the spawner asked for in front of the player: its kit
/// from its record, its clips and sounds, and its look. An enemy that cannot
/// be dressed (OpenHero dresses humanoids only so far) is not placed.
#[allow(clippy::too_many_arguments)]
pub(crate) fn spawn_enemy(
    mut commands: Commands,
    request: Option<Res<spawner::SpawnRequest>>,
    mut game: ResMut<Game>,
    armory: Option<Res<Armory>>,
    area: Option<Res<AreaMaterials>>,
    mut builder: Option<ResMut<TestBodyBuilder>>,
    mut walk: Option<ResMut<Walk>>,
    banks: Option<Res<viewer_music::sfx::SfxBanks>>,
    mut sounds: ResMut<viewer_music::sfx::AbilitySounds>,
    mut audio: ResMut<Assets<AudioSource>>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut images: ResMut<Assets<Image>>,
) {
    let Some(request) = request else { return };
    commands.remove_resource::<spawner::SpawnRequest>();
    let record = request.0.clone();
    let g = &mut *game;
    let (Some(armory), Some(area), Some(builder), Some(walk)) =
        (armory, area, builder.as_deref_mut(), walk.as_deref_mut())
    else {
        g.log
            .push("spawner: enemies can be placed only once an area is loaded".into());
        return;
    };
    let install = &area.install;
    let source = swtor_world::catalog::InstallSource {
        catalog: &armory.catalog,
        install,
    };
    let mut lap = std::time::Instant::now();
    let mut step = |what: &str| {
        if viewer_bodies::hitch_log() {
            eprintln!(
                "hitch: spawn {what} took {:.0} ms",
                lap.elapsed().as_secs_f64() * 1000.0
            );
        }
        lap = std::time::Instant::now();
    };
    let fields = match armory.catalog.fields_by_name(install, &record) {
        Ok(f) => f,
        Err(e) => {
            g.log.push(format!("spawner: {record}: {e}"));
            return;
        }
    };
    let fight = swtor_world::arsenal::npc_fight(
        &source,
        &armory.tables,
        &armory.keys,
        &fields,
        &armory.practice,
    );
    let (level, max_hp, rank) = (fight.level, fight.max_hp, fight.rank);
    let toughness = fight.toughness;
    let kit = fight.kit;
    if kit.bar.is_empty() {
        g.log.push(format!(
            "spawner: {} has no ability OpenHero can play yet",
            foe_label(&record)
        ));
        return;
    }
    let aggro = fmt_swtor::gom::known::Npc::from_fields(&fields)
        .aggro_package
        .as_deref()
        .and_then(fmt_swtor::gom::known::aggro_radius_metres)
        .unwrap_or(fmt_swtor::gom::known::STANDARD_AGGRO_RADIUS_METRES);
    // Names, clips and sounds for its abilities.
    step("kit");
    register_aura_texts(install, &kit.aura_texts);
    let english = swtor_world::abilities::english_names(install, &kit.name_refs);
    for (def, name) in &kit.abilities {
        let label = english
            .get(&def.id)
            .cloned()
            .unwrap_or_else(|| swtor_world::arsenal::display_name(name));
        remember_name(def.id, label);
    }
    step("names");
    let weapons =
        viewer::appearance::weapon_meshes_for_record(install, &builder.catalog, &fields, "bmf");
    let weapon = match (&weapons.melee, &weapons.ranged) {
        (Some(_), _) => "Saber",
        (None, Some(path)) if path.contains("rifle") => "Rifle",
        (None, Some(_)) => "Pistol",
        (None, None) => "Saber",
    };
    if let Some(table) = &armory.actions {
        for (def, name) in &kit.abilities {
            let (clips, fx_use, fx_hit) =
                ability_clips_and_fx(install, &armory.catalog, &source, table, name, weapon);
            if !clips.is_empty() {
                viewer_bodies::driven::set_ability_clips(def.id, clips);
            }
            if let Ok(rec_fields) = armory.catalog.fields_by_name(install, name) {
                let scripts = swtor_world::abilities::Ability::from_record(name, &rec_fields)
                    .with_effects(&source)
                    .scripts;
                'script_scan: for script_name in &scripts {
                    let Ok(sfields) = armory.catalog.fields_by_name(install, script_name) else {
                        continue;
                    };
                    let parsed = fmt_swtor::gom::epp::read(&sfields.fields);
                    for act in &parsed.actions {
                        let low = act.action.to_ascii_lowercase();
                        if low.contains("knockdown") || low.contains("knock_down") {
                            viewer_bodies::driven::set_ability_knockdown(def.id);
                        }
                        if let Some(kind) =
                            swtor_world::clipset::IncapKind::from_action_name(&act.action)
                        {
                            viewer_bodies::driven::set_ability_stun(def.id, kind);
                            break 'script_scan;
                        }
                    }
                }
            }
            viewer_bodies::fx::set_ability_fx(def.id, false, fx_use);
            viewer_bodies::fx::set_ability_fx(def.id, true, fx_hit);
            register_script_plans(install, &armory.catalog, &source, def.id, name, weapon);
            match def.activation {
                Some(swtor_prep::combat::Activation::Channel { interval, ticks }) => {
                    let dur = (interval as f32 * ticks.max(1) as f32) / 1000.0;
                    let int_s = (interval as f32) / 1000.0;
                    viewer_bodies::fx::set_ability_channel(def.id, dur, int_s);
                }
                Some(swtor_prep::combat::Activation::Cast { ms }) if ms > 0 => {
                    viewer_bodies::fx::set_ability_cast(def.id, ms as f32 / 1000.0);
                }
                _ => {
                    let aura_ms = def
                        .guard
                        .map(|g| g.ms)
                        .or_else(|| def.debuff.map(|(_, ms)| ms))
                        .or_else(|| def.slow.map(|(_, ms)| ms))
                        .unwrap_or(def.stun);
                    if aura_ms > 0 {
                        viewer_bodies::fx::set_ability_buff_duration(
                            def.id,
                            aura_ms as f32 / 1000.0,
                        );
                    }
                }
            }
        }
    }
    if let Some(banks) = &banks {
        step("clips");
        load_kit_sounds(install, &source, &banks.0, &mut audio, &mut sounds, &kit);
    }
    add_kit(&mut g.world, &kit);
    step("sounds");
    // A walkable spot 4 to 12 metres from the player, or 5 metres ahead.
    let feet = walk.feet(&g.world).unwrap_or_else(|| {
        g.world
            .unit(PLAYER)
            .map_or(Vec3::ZERO, |u| to_bevy(u.position))
    });
    let ahead = Vec3::new(-g.rig.yaw.sin(), 0.0, -g.rig.yaw.cos());
    // Walk straight out from the player in 16 directions, the camera's own
    // first, and take the first spot reached. A full flood of the floor
    // (walkable_spots) took about a second, as each probe is 45 capsule steps.
    let mut directions: Vec<Vec3> = (0..16)
        .map(|k| {
            let angle = k as f32 * std::f32::consts::TAU / 16.0;
            Vec3::new(angle.sin(), 0.0, -angle.cos())
        })
        .collect();
    directions.sort_by(|a, b| b.dot(ahead).total_cmp(&a.dot(ahead)));
    let at = directions
        .iter()
        .flat_map(|dir| [6.0, 9.0, 4.5].map(|d| (*dir, d)))
        .find_map(|(dir, distance)| {
            probe_walk(&walk.collision, &walk.body, feet, dir, distance)
                .filter(|at| (4.0..=12.0).contains(&at.distance(feet)))
        })
        .unwrap_or(feet + ahead * 5.0);
    step("find a spot");
    let id = spawner::free_id(&g.world);
    let sim_at = viewer::from_bevy(at).map(|x| x.round() as i32);
    let health = max_hp;
    let mut unit = sim::Unit::new(id, health, sim_at, true);
    unit.own_damage = own_damage(&kit);
    // The avoidance the install gives a fighter, from its own shield table
    // rather than the sim's default.
    if let Some(row) = armory.tables.shield.first() {
        unit.stats.defence = (row.melee_chance * 1000.0).round() as i32;
        unit.stats.resist = (row.force_chance * 1000.0).round() as i32;
    }
    unit.speed = 12;
    let mut brain = sim::ai::Brain::swtor(
        sim_at,
        kit.bar.clone(),
        swtor_world::arsenal::reach(&kit),
        (aggro * 100.0) as i32,
        None,
    );
    brain.chances = kit.chances.clone();
    brain.thresholds = kit.thresholds.clone();
    unit.brain = Some(brain);
    g.world.units.push(unit);
    walk.foes.insert(
        id,
        FoeWalk {
            motion: viewer::collision::Motion {
                feet: bevy_to_area(at),
                ..Default::default()
            },
            moving: false,
        },
    );
    let dressed =
        match viewer::appearance::appearance_for_record(install, &builder.catalog, &record) {
            Ok(appearance) => {
                step("read the look");
                dress_unit(
                    &mut commands,
                    g,
                    install,
                    &builder.catalog,
                    &mut builder.sets,
                    &mut builder.clip_names,
                    &mut builder.library,
                    &mut meshes,
                    &mut materials,
                    &mut images,
                    &record,
                    &appearance,
                    id,
                )
            }
            Err(_) => None,
        };
    step("dress");
    if dressed.is_none() {
        g.world.units.retain(|u| u.id != id);
        walk.foes.remove(&id);
        g.log.push(format!(
            "spawner: {} could not be dressed (only humanoids can be shown so far)",
            foe_label(&record)
        ));
        return;
    }
    g.foe_records.insert(id, record.clone());
    g.foe_names.insert(id, foe_label(&record));
    g.foe_levels.insert(id, level);
    g.foe_toughness.insert(id, toughness);
    // Effects gate on the rank (`IfToughness`).
    if let Some(u) = g.world.units.iter_mut().find(|u| u.id == id) {
        u.toughness = toughness.clamp(0, 255) as u8;
    }
    g.log.push(format!(
        "spawned {} ({:?}, level {level}, {} health, {} abilities)",
        foe_label(&record),
        rank,
        max_hp / 100,
        kit.bar.len()
    ));
}

/// Computes an enemy's proximity aggro radius in centimetres from its GOM
/// `npcAggressive` and `npcAggroPackage` fields. Returns `0` for non-aggressive
/// or `no_aggro` enemies so they only engage when attacked or pulled by an
/// encounter group peer.
pub(crate) fn area_enemy_aggro_cm(npc: &fmt_swtor::gom::known::Npc) -> i32 {
    if npc.aggressive == Some(false) {
        return 0;
    }
    let metres = match npc.aggro_package.as_deref() {
        Some(pkg) => match fmt_swtor::gom::known::aggro_radius_metres(pkg) {
            Some(m) => m,
            None => return 0,
        },
        None => fmt_swtor::gom::known::STANDARD_AGGRO_RADIUS_METRES,
    };
    (metres * 100.0).round() as i32
}

/// Wires placed live area enemies to `sim::ai::Brain::swtor` once `Armory` and
/// `Walk` are ready. Friendly NPCs are left untouched as normal `AreaNpc`
/// entities; hostile NPCs receive a `sim::Unit`, `Brain::swtor`, `FoeWalk`,
/// combat abilities/clips/FX/sounds, and `Body(EntityId)` on their spawned root.
#[allow(clippy::too_many_arguments)]
pub(crate) fn arm_area_enemies(
    mut commands: Commands,
    mut pending: Option<ResMut<PendingAreaEnemies>>,
    mut game: ResMut<Game>,
    armory: Option<Res<Armory>>,
    area: Option<Res<AreaMaterials>>,
    mut walk: Option<ResMut<Walk>>,
    banks: Option<Res<viewer_music::sfx::SfxBanks>>,
    mut sounds: ResMut<viewer_music::sfx::AbilitySounds>,
    mut audio: ResMut<Assets<AudioSource>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut index: ResMut<crate::QuestIndex>,
) {
    let Some(pending) = pending.as_deref_mut() else {
        return;
    };
    if pending.queue.is_empty() {
        return;
    }
    if std::env::var("OPENHERO_FOES").is_ok_and(|v| v == "0") {
        pending.queue.clear();
        return;
    }
    let (Some(armory), Some(area), Some(walk)) = (armory, area, walk.as_deref_mut()) else {
        return;
    };
    let install = &area.install;
    let source = swtor_world::catalog::InstallSource {
        catalog: &armory.catalog,
        install,
    };
    let loadout = game.menu.gameplay.loadout;
    let empire_player =
        empire_player(input::options::LOADOUTS[loadout.min(input::options::LOADOUTS.len() - 1)].0);

    const MAX_PER_FRAME: usize = 16;
    const BUDGET: std::time::Duration = std::time::Duration::from_millis(4);
    let started = std::time::Instant::now();
    let mut processed = 0usize;

    while let Some((entity, spawner)) = pending.queue.pop() {
        processed += 1;
        if let Ok(record) = swtor_world::encounter::posted_record(&source, &spawner) {
            // Every placed NPC's nameplate colour, fighter or not.
            let attitude = record_attitude(&armory, install, &record, empire_player);
            game.npc_attitudes.insert(spawner.fqn.clone(), attitude);
            let cache_key = (record.clone(), empire_player);
            let cached = armory
                .area_enemies
                .lock()
                .ok()
                .and_then(|map| map.get(&cache_key).cloned());
            let mut spec = match cached {
                Some(entry) => entry,
                None => {
                    let built = build_area_enemy_spec(
                        install,
                        &source,
                        &armory,
                        &record,
                        empire_player,
                        false,
                        banks.as_deref(),
                        &mut audio,
                        &mut sounds,
                    );
                    if let Ok(mut map) = armory.area_enemies.lock() {
                        map.insert(cache_key, built.clone());
                    }
                    built
                }
            };
            // An NPC a mission's task has the player defeat is a foe, even
            // one whose faction is friendly: Dark Temptations' pilgrims
            // turn on the player once their step shows the ambush. Phasing
            // keeps it out of the fight until then.
            let forced = pending.forced.remove(&entity);
            if spec.is_none() && !forced && !mission_foe(&mut index, &spawner) {
                // A target only by its NPC record, or one whose task hasn't
                // come up: peaceful (talkable) until it does.
                let names = [
                    spawner.fqn.clone(),
                    spawner
                        .encounter
                        .as_ref()
                        .map_or_else(String::new, |e| e.fqn.clone()),
                    record.clone(),
                ];
                if let Some(missions) = index.missions()
                    && names
                        .iter()
                        .any(|n| !n.is_empty() && !missions.kills(n).is_empty())
                {
                    pending.dormant.push((entity, spawner.clone(), names));
                }
            }
            if spec.is_none() && (forced || mission_foe(&mut index, &spawner)) {
                spec = build_area_enemy_spec(
                    install,
                    &source,
                    &armory,
                    &record,
                    empire_player,
                    true,
                    banks.as_deref(),
                    &mut audio,
                    &mut sounds,
                );
                if spec.is_some() {
                    info!("foes: {} fights as a mission's target", spawner.fqn);
                }
            }
            if let Some(spec) = spec {
                let g = &mut *game;
                add_kit(&mut g.world, &spec.fight.kit);
                let id = spawner::free_id(&g.world);
                let at = Vec3::from(spawner.position);
                let sim_at = viewer::from_bevy(at).map(|x| x.round() as i32);
                let mut unit = sim::Unit::new(id, spec.fight.max_hp, sim_at, true);
                unit.own_damage = own_damage(&spec.fight.kit);
                if let Some(row) = armory.tables.shield.first() {
                    unit.stats.defence = (row.melee_chance * 1000.0).round() as i32;
                    unit.stats.resist = (row.force_chance * 1000.0).round() as i32;
                }
                unit.stats.armour = spec.fight.armour;
                unit.speed = 12;
                let aggro_group = pending.group_for(spawner.encounter_instance);
                let mut brain = sim::ai::Brain::swtor(
                    sim_at,
                    spec.fight.kit.bar.clone(),
                    spec.reach_cm,
                    spec.aggro_cm,
                    aggro_group,
                );
                brain.chances = spec.fight.kit.chances.clone();
                brain.thresholds = spec.fight.kit.thresholds.clone();
                // Turned on the player by its task (the conversation that
                // came before is over): it fights at once.
                if forced {
                    brain.add_threat(crate::PLAYER, 1);
                    info!("foes: {} turns on the player", spawner.fqn);
                }
                // Without an encounter there is nothing that says it respawns.
                let mut respawns = false;
                if let Some(enc) = &spawner.encounter {
                    let (delay, world_mob) = cached_encounter(&armory, install, &enc.fqn);
                    if let Some(delay_ms) = delay {
                        brain.pull_delay_ms = delay_ms;
                    }
                    respawns = world_mob;
                }
                unit.brain = Some(brain);
                g.world.units.push(unit);
                walk.foes.insert(
                    id,
                    FoeWalk {
                        motion: viewer::collision::Motion {
                            feet: bevy_to_area(at),
                            ..Default::default()
                        },
                        moving: false,
                    },
                );
                g.foe_records.insert(id, record.clone());
                g.foe_names.insert(id, foe_label(&record));
                g.foe_levels.insert(id, spec.fight.level);
                g.foe_toughness.insert(id, spec.fight.toughness);
                // Effects gate on the rank (`IfToughness`).
                if let Some(u) = g.world.units.iter_mut().find(|u| u.id == id) {
                    u.toughness = spec.fight.toughness.clamp(0, 255) as u8;
                }
                g.foe_respawns.insert(id, respawns);
                g.foe_spawners.insert(
                    id,
                    (
                        spawner.fqn.clone(),
                        spawner.encounter.as_ref().map(|e| e.fqn.clone()),
                    ),
                );
                let colour = Color::srgb(0.25, 0.45, 0.85);
                let paint = materials.add(StandardMaterial {
                    base_color: colour,
                    ..default()
                });
                commands
                    .entity(entity)
                    .try_insert((Body(id), viewer_bodies::Tint(paint, colour)));
                pending.armed_count += 1;
            }
        }
        if processed >= MAX_PER_FRAME || started.elapsed() >= BUDGET {
            break;
        }
    }
    if pending.queue.is_empty() && pending.armed_count > 0 && !pending.logged_summary {
        pending.logged_summary = true;
        let line = format!(
            "area enemies: {} live hostile NPC(s) wired to Brain::swtor ({} encounter group(s))",
            pending.armed_count,
            pending.encounter_groups.len()
        );
        println!("{line}");
        game.log.push(line);
    }
}

/// Arms the peaceful mission targets ([`PendingAreaEnemies::dormant`])
/// whose task has come up: the game's encounter scripts turn them on the
/// player when the step that has them defeated starts (Callef once his
/// conversation moves "Attack of the Flesh Raiders" to "Defeat Callef").
/// Looked at again whenever the log changes.
pub(crate) fn wake_mission_targets(
    game: Res<Game>,
    mut pending: Option<ResMut<PendingAreaEnemies>>,
    mut index: ResMut<crate::QuestIndex>,
    mut last: Local<Option<(sim::quests::Log, usize)>>,
) {
    let Some(pending) = pending.as_deref_mut() else {
        return;
    };
    if pending.dormant.is_empty()
        || game.talk.is_some()
        || last
            .as_ref()
            .is_some_and(|(l, n)| *l == game.world.quests && *n == pending.dormant.len())
    {
        return;
    }
    let Some(missions) = index.loaded() else {
        return;
    };
    let log = &game.world.quests;
    let (wake, keep): (Vec<_>, Vec<_>) = std::mem::take(&mut pending.dormant)
        .into_iter()
        .partition(|(_, _, names)| {
            names
                .iter()
                .any(|n| !n.is_empty() && missions.current_kill_target(log, n))
        });
    pending.dormant = keep;
    *last = Some((game.world.quests.clone(), pending.dormant.len()));
    for (entity, spawner, _) in wake {
        info!("foes: {} is now a mission's target", spawner.fqn);
        pending.forced.insert(entity);
        pending.queue.push((entity, spawner));
    }
}

/// Whether a mission's kill task names this spawner, or the encounter it
/// belongs to.
fn mission_foe(index: &mut crate::QuestIndex, spawner: &viewer::model::Spawner) -> bool {
    let Some(missions) = index.missions() else {
        return false;
    };
    !missions.kills(&spawner.fqn).is_empty()
        || spawner
            .encounter
            .as_ref()
            .is_some_and(|e| !missions.kills(&e.fqn).is_empty())
}

#[allow(clippy::too_many_arguments)]
fn build_area_enemy_spec(
    install: &tor_vfs::Install,
    source: &swtor_world::catalog::InstallSource,
    armory: &Armory,
    record: &str,
    empire_player: bool,
    mission_target: bool,
    banks: Option<&viewer_music::sfx::SfxBanks>,
    audio: &mut Assets<AudioSource>,
    sounds: &mut viewer_music::sfx::AbilitySounds,
) -> Option<std::sync::Arc<AreaEnemySpec>> {
    let fields = armory.catalog.fields_by_name(install, record).ok()?;
    let npc = fmt_swtor::gom::known::Npc::from_fields(&fields);
    if !mission_target {
        let faction_id = npc.faction?;
        if !armory.factions.is_hostile_to(faction_id, empire_player) {
            return None;
        }
    }
    debug!(
        "foes: {record} is hostile to the {}",
        if empire_player { "Empire" } else { "Republic" }
    );
    let fight = swtor_world::arsenal::npc_fight(
        source,
        &armory.tables,
        &armory.keys,
        &fields,
        &armory.practice,
    );
    if fight.kit.bar.is_empty() {
        return None;
    }
    register_aura_texts(install, &fight.kit.aura_texts);
    let english = swtor_world::abilities::english_names(install, &fight.kit.name_refs);
    for (def, name) in &fight.kit.abilities {
        let label = english
            .get(&def.id)
            .cloned()
            .unwrap_or_else(|| swtor_world::arsenal::display_name(name));
        remember_name(def.id, label);
    }
    let weapons =
        viewer::appearance::weapon_meshes_for_record(install, &armory.catalog, &fields, "bmf");
    let weapon = match (&weapons.melee, &weapons.ranged) {
        (Some(_), _) => "Saber",
        (None, Some(path)) if path.contains("rifle") => "Rifle",
        (None, Some(_)) => "Pistol",
        (None, None) => "Saber",
    };
    if let Some(table) = &armory.actions {
        register_kit_clips(install, &armory.catalog, source, table, &fight.kit, weapon);
    }
    if let Some(banks) = banks {
        load_kit_sounds(install, source, &banks.0, audio, sounds, &fight.kit);
    }
    let aggro_cm = area_enemy_aggro_cm(&npc);
    let reach_cm = swtor_world::arsenal::reach(&fight.kit);
    Some(std::sync::Arc::new(AreaEnemySpec {
        fight,
        aggro_cm,
        reach_cm,
    }))
}

/// An NPC record's attitude to the player's side, as its nameplate shows
/// it: (hostile, aggressive). A hostile record that only fights back when
/// attacked is named in yellow, an aggressive one in red, any other in green.
fn record_attitude(
    armory: &Armory,
    install: &tor_vfs::Install,
    record: &str,
    empire_player: bool,
) -> (bool, bool) {
    let key = (record.to_string(), empire_player);
    if let Ok(cache) = armory.attitudes.lock()
        && let Some(cached) = cache.get(&key)
    {
        return *cached;
    }
    let attitude = armory
        .catalog
        .fields_by_name(install, record)
        .ok()
        .map(|fields| fmt_swtor::gom::known::Npc::from_fields(&fields))
        .map_or((false, false), |npc| {
            let hostile = npc
                .faction
                .is_some_and(|f| armory.factions.is_hostile_to(f, empire_player));
            (hostile, hostile && area_enemy_aggro_cm(&npc) > 0)
        });
    if let Ok(mut cache) = armory.attitudes.lock() {
        cache.insert(key, attitude);
    }
    attitude
}

/// An encounter's pull delay in milliseconds, and whether it is a world mob
/// encounter whose units respawn.
fn cached_encounter(
    armory: &Armory,
    install: &tor_vfs::Install,
    encounter_fqn: &str,
) -> (Option<u64>, bool) {
    if let Ok(cache) = armory.encounter_delays.lock()
        && let Some(cached) = cache.get(encounter_fqn)
    {
        return *cached;
    }
    let facts = armory
        .catalog
        .fields_by_name(install, encounter_fqn)
        .ok()
        .map(|fields| fmt_swtor::gom::known::Encounter::from_fields(&fields))
        .map_or((None, false), |e| (e.pull_delay_ms(), e.world_mob));
    if let Ok(mut cache) = armory.encounter_delays.lock() {
        cache.insert(encounter_fqn.to_string(), facts);
    }
    facts
}

/// An ability's sounds, as the sound banks name them: those played when it
/// is used and those played when it hits (see `swtor_world::sfx`). Each
/// inner list is one sound's random variants.
pub(crate) fn ability_sounds(
    install: &tor_vfs::Install,
    catalog: &swtor_world::catalog::PrototypeCatalog,
    source: &swtor_world::catalog::InstallSource,
    name: &str,
    banks: &swtor_world::sfx::SoundBanks,
) -> (
    Vec<Vec<swtor_world::sfx::SoundRef>>,
    Vec<Vec<swtor_world::sfx::SoundRef>>,
) {
    let (mut used, mut hit) = (vec![], vec![]);
    let Ok(fields) = catalog.fields_by_name(install, name) else {
        return (used, hit);
    };
    // The ability's own scripts run on the caster when it is used. Its
    // effects' scripts (Cryo Grenade's `target`) run when it lands, so their
    // sounds play on the hit.
    let own = fmt_swtor::gom::epp::ability_scripts(&fields.fields);
    let scripts = swtor_world::abilities::Ability::from_record(name, &fields)
        .with_effects(source)
        .scripts;
    let mut seen = std::collections::HashSet::new();
    for script in scripts {
        let Ok(fields) = catalog.fields_by_name(install, &script) else {
            continue;
        };
        let landing = !own.contains(&script);
        let parsed = fmt_swtor::gom::epp::read(&fields.fields);
        for fx in &parsed.effects {
            let on_hit = landing || swtor_world::sfx::plays_on_hit(fx.trigger);
            let conds = parsed
                .step_conditions
                .iter()
                .find(|(s, _)| *s == fx.step)
                .map(|(_, c)| c.as_slice())
                .unwrap_or(&[]);
            let bucket = swtor_world::combat_audio::outcome_bucket(conds, on_hit);
            // Outcome-gated deflection, parry, dodge, and resist sounds are
            // played when those outcomes actually happen rather than on every
            // ordinary hit or cast.
            if matches!(
                bucket,
                swtor_world::combat_audio::OutcomeBucket::Parry
                    | swtor_world::combat_audio::OutcomeBucket::Deflect
                    | swtor_world::combat_audio::OutcomeBucket::Dodge
                    | swtor_world::combat_audio::OutcomeBucket::Resist
            ) {
                continue;
            }
            for event in swtor_world::sfx::effect_sounds(install, fx) {
                // The same event in two scripts (Force Leap's charged and
                // uncharged copies) plays once.
                if !seen.insert((event.to_ascii_lowercase(), on_hit)) {
                    continue;
                }
                let sets = banks.event(&event);
                if on_hit {
                    hit.extend(sets)
                } else {
                    used.extend(sets)
                }
            }
        }
    }
    (used, hit)
}

/// Clips for an action the table sends to an animation network (see
/// `data/combat/action_clips.txt`): `SaberSpecial2Attack4` plays
/// `cb_saber_sp2_attack_right_4` (or the double-bladed saber's copy), and
/// the settings file names the rest ([verify] until the networks are read).
pub(crate) fn network_action_clips(action: &str) -> Vec<String> {
    let mut out = vec![];
    if let Some(rest) = action.strip_prefix("SaberSpecial")
        && let Some((special, attack)) = rest.split_once("Attack")
        && special.chars().all(|c| c.is_ascii_digit())
        && attack.chars().all(|c| c.is_ascii_digit())
        && !special.is_empty()
        && !attack.is_empty()
    {
        for weapon in ["saber", "2saber"] {
            out.push(format!("cb_{weapon}_sp{special}_attack_right_{attack}"));
        }
    }
    static TABLE: std::sync::OnceLock<Vec<(String, String)>> = std::sync::OnceLock::new();
    let table = TABLE.get_or_init(|| {
        combat_setting("action_clips.txt")
            .unwrap_or_default()
            .lines()
            .filter_map(|line| {
                let line = line.split('#').next()?.trim();
                let (action, clip) = line.split_once(char::is_whitespace)?;
                Some((action.to_string(), clip.trim().to_string()))
            })
            .collect()
    });
    out.extend(
        table
            .iter()
            .filter(|(a, _)| a == action)
            .map(|(_, clip)| clip.clone()),
    );
    out
}

/// Adds a kit's abilities to the world, once each, and remembers their names.
/// A unit's own damage for each ability of its kit, read at its level and
/// rank. Abilities are registered once by id, and several enemies share one
/// (the generic NPC melee attack), so each keeps its own amounts.
pub(crate) fn own_damage(
    kit: &swtor_world::arsenal::Kit,
) -> Vec<(play::AbilityId, swtor_prep::combat::Centi)> {
    kit.abilities
        .iter()
        .map(|(def, _)| (def.id, def.damage))
        .collect()
}

pub(crate) fn add_kit(world: &mut sim::World, kit: &swtor_world::arsenal::Kit) {
    if let Ok(mut icons) = ABILITY_ICONS.lock() {
        icons
            .get_or_insert_with(Default::default)
            .extend(kit.icons.iter().cloned());
    }
    if let Ok(mut tokens) = GAME_DESC_TOKENS.lock() {
        tokens
            .get_or_insert_with(Default::default)
            .extend(kit.desc_tokens.iter().cloned());
    }
    ABILITY_META_EPOCH.fetch_add(1, std::sync::atomic::Ordering::Release);
    for (def, name) in &kit.abilities {
        remember_name(
            def.id,
            game_name(def.id).unwrap_or_else(|| swtor_world::arsenal::display_name(name)),
        );
        if world.ability(def.id).is_none() {
            world.abilities.push(def.clone());
        }
    }
}

/// The advanced class a class's discipline belongs to, as its kit. Each
/// discipline key belongs to one of the class's two advanced classes.
pub(crate) fn kit_of(class: &str, discipline: &str) -> swtor_world::arsenal::ClassKit {
    let advanced = input::options::disciplines_of(class)
        .iter()
        .find(|d| d.key == discipline)
        .map_or("", |d| d.advanced);
    swtor_world::arsenal::advanced_kit(class, advanced)
}

/// Gives the player the kit for a class and discipline: its bar, basic
/// attack, health and resource, and a rotation that uses the bar's hardest
/// hitters first.
pub(crate) fn arm_player(
    g: &mut Game,
    armory: &Armory,
    install: &tor_vfs::Install,
    loadout: usize,
    discipline: &str,
    level: Option<u8>,
) {
    let loadouts = &input::options::LOADOUTS;
    let class = kit_of(loadouts[loadout.min(loadouts.len() - 1)].0, discipline);
    // In an area or story the character fights at their own level; the
    // practice arena keeps its own.
    let level = level.unwrap_or(armory.practice.level);
    let Some(kit) = armory.player_kit(install, class, discipline, level) else {
        g.log
            .push(format!("loadout: no kit for {} {discipline}", class.class));
        return;
    };
    if kit.bar.is_empty() {
        for problem in &kit.problems {
            g.log.push(format!("abilities: {problem}"));
        }
        g.log
            .push("abilities: the class loadout read empty, so the stand-ins stay".into());
        return;
    }
    add_kit(&mut g.world, &kit);
    g.bar = kit.bar.clone();
    g.basic = kit.basic.unwrap_or(kit.bar[0]);
    if let Ok(mut i) = PLAYER_INTERRUPT.lock() {
        *i = kit.interrupt;
    }
    // The passives the character has at this level, for good: the last
    // kit's come off first.
    let old: Vec<AbilityId> = g
        .world
        .auras_on(PLAYER)
        .filter(|a| a.def.permanent())
        .map(|a| a.def.id)
        .collect();
    for id in old {
        g.world.remove_aura(PLAYER, id);
    }
    for passive in &kit.passives {
        g.world.apply_aura(PLAYER, PLAYER, passive);
    }
    if let Ok(mut p) = crate::hud_bridge::PROC_ABILITIES.lock() {
        *p = swtor_world::auras::proc_abilities(&kit);
    }
    g.player_weapons = Some(weapon_record(class).to_string());
    let now = g.world.now;
    if let Some(me) = g.world.units.iter_mut().find(|u| u.id == PLAYER) {
        me.max_hp = swtor_world::arsenal::player_health(
            &armory.tables,
            &armory.keys,
            &armory.practice,
            level,
        ) * 100;
        me.hp = me.max_hp;
        // A Knight's Focus starts empty and is built by attacks, up to 12.
        // A Trooper's energy starts full at 100 and comes back faster the
        // more of it is left. A Consular's Force starts full at 600 and
        // comes back at 8 a second. The pools count hundredths.
        me.resource = match class.resource {
            swtor_world::arsenal::Resource::Focus => {
                swtor_prep::combat::Pool::new(0, 1_200, 0, now)
            }
            swtor_world::arsenal::Resource::Energy => armory.practice.energy_pool(now),
            swtor_world::arsenal::Resource::Force => {
                swtor_prep::combat::Pool::new(60_000, 60_000, 800, now)
            }
        };
        // Focus and Rage drain away out of combat; the other pools refill.
        me.out_of_combat_drain = match class.resource {
            swtor_world::arsenal::Resource::Focus => sim::tuning::OUT_OF_COMBAT_FOCUS_DRAIN,
            _ => 0,
        };
    }
    let mut ordered: Vec<&(sim::AbilityDef, String)> = kit
        .abilities
        .iter()
        // The one-button rotation leaves the interrupt and the defensive
        // cooldowns to the player, as SWTOR's own helper does.
        .filter(|(d, _)| {
            kit.bar.contains(&d.id)
                && Some(d.id) != kit.basic
                && Some(d.id) != kit.interrupt
                && !d.defensive()
                && d.regen == 0
                && !(d.damage == 0 && d.builds > 0 && d.range == 0)
        })
        .collect();
    ordered.sort_by_key(|(d, _)| std::cmp::Reverse(d.damage));
    let mut text = format!("discipline {discipline}\n");
    for (_, name) in ordered {
        text.push_str(&format!("use {name} if ready, in_range\n"));
    }
    if let Some((_, name)) = kit.abilities.iter().find(|(d, _)| Some(d.id) == kit.basic) {
        text.push_str(&format!("use {name} if ready, in_range\n"));
    }
    match play::rotation::parse(&text) {
        Ok(rotation) => g.rotation = rotation,
        Err(error) => g.log.push(format!("abilities: rotation: {error:?}")),
    }
    g.stats_level = level;
    g.log.push(format!(
        "loadout: {} {}, {} abilities on the bar, level {level}",
        swtor_world::arsenal::display_name(class.class),
        swtor_world::arsenal::display_name(discipline),
        g.bar.len()
    ));
}

/// In an area or story, keeps the player's combat numbers at the
/// character's level: once the area is in play, and again at each level
/// gained, the kit and health are set for the new level. A level gained
/// heals fully, as in SWTOR.
pub(crate) fn follow_player_level(
    mut game: ResMut<Game>,
    armory: Option<Res<Armory>>,
    shared_install: Option<Res<viewer::SharedInstall>>,
    area: Option<Res<viewer::AreaPlay>>,
) {
    if area.is_none() || game.stats_level == 0 || game.stats_level == game.player_level {
        return;
    }
    let (Some(armory), Some(install)) = (armory.as_deref(), shared_install.as_deref()) else {
        return;
    };
    let loadout = game.menu.gameplay.loadout;
    let discipline = game.menu.gameplay.discipline_key().to_string();
    let level = game.player_level;
    arm_player(
        &mut game,
        armory,
        &install.0,
        loadout,
        &discipline,
        Some(level),
    );
}

/// Gives each practice foe a record to fight as, melee foes a melee record
/// and ranged foes a ranged one in turn, with that record's abilities,
/// health by rank, pull radius and reach.
pub(crate) fn arm_foes(g: &mut Game, armory: &Armory) {
    let ids: Vec<EntityId> = g
        .world
        .units
        .iter()
        .filter(|u| u.hostile)
        .map(|u| u.id)
        .collect();
    let (mut melee_at, mut ranged_at) = (0, 0);
    for id in ids {
        let ranged = g
            .world
            .unit(id)
            .and_then(|u| u.brain.as_ref())
            .is_some_and(|b| b.reach > 1_000);
        let record = if ranged {
            ranged_at += 1;
            FOE_LOOKS_RANGED[(ranged_at - 1) % FOE_LOOKS_RANGED.len()]
        } else {
            melee_at += 1;
            FOE_LOOKS_MELEE[(melee_at - 1) % FOE_LOOKS_MELEE.len()]
        };
        let Some((fight, aggro)) = armory.foes.get(record) else {
            continue;
        };
        let kit = &fight.kit;
        if kit.bar.is_empty() {
            continue;
        }
        add_kit(&mut g.world, kit);
        let health = fight.max_hp;
        if let Some(u) = g.world.units.iter_mut().find(|u| u.id == id) {
            let home = u.brain.as_ref().map_or(u.position, |b| b.home);
            let group = u.brain.as_ref().and_then(|b| b.aggro_group);
            u.max_hp = health;
            u.hp = health;
            u.stats.armour = fight.armour;
            u.own_damage = own_damage(kit);
            let mut brain = sim::ai::Brain::swtor(
                home,
                kit.bar.clone(),
                swtor_world::arsenal::reach(kit),
                *aggro,
                group,
            );
            brain.chances = kit.chances.clone();
            brain.thresholds = kit.thresholds.clone();
            u.brain = Some(brain);
        }
        g.foe_records.insert(id, record.to_string());
        g.foe_levels.insert(id, fight.level);
        g.foe_toughness.insert(id, fight.toughness);
        // Effects gate on the rank (`IfToughness`).
        if let Some(u) = g.world.units.iter_mut().find(|u| u.id == id) {
            u.toughness = fight.toughness.clamp(0, 255) as u8;
        }
    }
}

/// Swaps the player's loadout when the options screen asks: the bar, the
/// basic attack and the resource, and the weapon in the body's hands. The
/// body is built again with the new weapon, because a body's parts are made
/// once when it is dressed.
#[allow(clippy::too_many_arguments)]
pub(crate) fn swap_loadout(
    mut commands: Commands,
    mut game: ResMut<Game>,
    armory: Option<Res<Armory>>,
    shared_install: Option<Res<viewer::SharedInstall>>,
    banks: Option<Res<viewer_music::sfx::SfxBanks>>,
    mut sounds: Option<ResMut<viewer_music::sfx::AbilitySounds>>,
    mut audio: ResMut<Assets<AudioSource>>,
    mut players: Option<ResMut<TestPlayers>>,
    mut builder: Option<ResMut<TestBodyBuilder>>,
    area: Option<Res<AreaMaterials>>,
    area_play: Option<Res<viewer::AreaPlay>>,
    bodies: Query<(Entity, &Body)>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut images: ResMut<Assets<Image>>,
) {
    commands.remove_resource::<LoadoutRequest>();
    let index = game.menu.gameplay.loadout;
    let discipline = game.menu.gameplay.discipline_key();
    let Some(armory) = armory else {
        game.log
            .push("loadout: no class loadouts were read from an install".into());
        return;
    };
    let Some(shared) = shared_install.as_deref() else {
        game.log
            .push("loadout: no game install, so the kit cannot be read".into());
        return;
    };
    let install: &tor_vfs::Install = &shared.0;
    let before = game.player_weapons.clone();
    let level = area_play.is_some().then_some(game.player_level);
    arm_player(&mut game, &armory, install, index, discipline, level);
    // The kit's sounds are read when it is armed. At startup only the kit in
    // hand and the foes' were read, so a class this run has not played yet
    // pays for its own sound files here rather than every class paying at the
    // launch.
    if let (Some(banks), Some(sounds)) = (banks.as_deref(), sounds.as_deref_mut()) {
        let banks = &banks.0;
        let class = kit_of(
            input::options::LOADOUTS[index.min(input::options::LOADOUTS.len() - 1)].0,
            discipline,
        );
        if let Some(kit) = armory.player_kit(install, class, discipline, game.stats_level.max(1)) {
            let source = swtor_world::catalog::InstallSource {
                catalog: &armory.catalog,
                install,
            };
            load_kit_sounds(install, &source, banks, &mut audio, sounds, &kit);
        }
    }
    if game.player_weapons == before {
        return;
    }
    // Every built test body carries the old weapon, so all are rebuilt when
    // next shown; the one on screen is rebuilt now. Despawn the old bodies
    // after `switch_test_player` so it never queues commands on a despawned
    // entity.
    let mut despawned = Vec::new();
    if let Some(players) = players.as_deref_mut() {
        for slot in &mut players.slots {
            if let Some(old) = slot.body.take() {
                despawned.push(old);
            }
        }
        players.active = None;
    }
    switch_test_player(
        &mut commands,
        players.as_deref_mut(),
        builder.as_deref_mut(),
        area.as_deref(),
        &bodies,
        &mut game,
        &mut meshes,
        &mut materials,
        &mut images,
    );
    for old in despawned {
        commands.entity(old).despawn();
    }
}

#[cfg(test)]
mod event_pair_tests {
    #[test]
    fn a_loop_written_as_start_and_stop_is_two_events() {
        assert_eq!(
            super::split_event_pair("Play_flame_loop,Stop_flame_loop"),
            Some(("Play_flame_loop".into(), "Stop_flame_loop".into()))
        );
        assert_eq!(super::split_event_pair("Play_sniper_intro"), None);
    }
}

#[cfg(test)]
mod fx_diag_tests {
    use super::*;

    #[test]
    fn traces_and_verifies_reported_combat_fx() {
        let Some(root) = tor_vfs::Install::find() else {
            return;
        };
        let install = tor_vfs::Install::open(&root).expect("open install");
        let catalog = swtor_world::catalog::PrototypeCatalog::with_abilities(&install);
        let source = swtor_world::catalog::InstallSource {
            install: &install,
            catalog: &catalog,
        };
        let table = swtor_world::actions::table_for_body(&install, "bmanew")
            .unwrap_or_else(|_| fmt_swtor::aam::ActionTable::default());

        // 1. Force Lightning: no explosion `250`, no duplicate `channel_end` at t=0.
        let (_, fl_use, _) = ability_clips_and_fx(
            &install,
            &catalog,
            &source,
            &table,
            "abl.sith_inquisitor.force_lightning",
            "Saber",
        );
        assert!(
            fl_use
                .iter()
                .all(|r| r.name != "250" && !r.name.contains("caster_end")),
            "Force Lightning must not spawn explosion 250 or caster_end at t=0: {:?}",
            fl_use.iter().map(|r| &r.name).collect::<Vec<_>>()
        );
        assert!(fl_use.iter().any(|r| !r.lightning.is_empty()));

        // 2. Force Barrier: only primary barrier, no simultaneous Enduring Bastion duplicate.
        let (_, fb_use, _) = ability_clips_and_fx(
            &install,
            &catalog,
            &source,
            &table,
            "abl.jedi_consular.force_barrier",
            "Saber",
        );
        assert_eq!(
            fb_use.len(),
            1,
            "Force Barrier should spawn 1 barrier, got: {:?}",
            fb_use.iter().map(|r| &r.name).collect::<Vec<_>>()
        );

        // 3. Force Stun: head stun effect `199` present, no leg-mist slow debuff.
        let (_, _, fs_hit) = ability_clips_and_fx(
            &install,
            &catalog,
            &source,
            &table,
            "abl.jedi_consular.force_stun",
            "Saber",
        );
        assert!(fs_hit.iter().any(|r| r.name == "199"));
        assert!(fs_hit.iter().all(|r| !r.name.contains("force_slow_debuff")));

        // 4. Disturbance: projectile starts from LeftWrist with zero upward offset and bounded timeout.
        let (_, _, dist_hit) = ability_clips_and_fx(
            &install,
            &catalog,
            &source,
            &table,
            "abl.jedi_consular.disturbance",
            "Saber",
        );
        let dist_proj = dist_hit
            .iter()
            .find(|r| r.name.contains("jc_disturbance_projectile"))
            .expect("Disturbance projectile missing");
        let root_dum = dist_proj
            .dummies
            .iter()
            .find(|d| d.name.eq_ignore_ascii_case("dum_root_attachment"))
            .expect("dum_root_attachment missing");
        assert_eq!(root_dum.attach_bone, "LeftWrist");
        assert_eq!(root_dum.offset, [0.0, 0.0, 0.0]);
        assert!(dist_proj.master_timeout <= 2.0);

        // 5. Sweeping Gunfire: fires bolts in USE with synthesized projectile movers.
        let (_, sg_use, _) = ability_clips_and_fx(
            &install,
            &catalog,
            &source,
            &table,
            "abl.smuggler.sweeping_gunfire",
            "DualPistol",
        );
        assert!(
            sg_use.iter().any(
                |r| r.name.contains("blaster_bolt") && r.dummies.iter().any(|d| d.speed > 10.0)
            ),
            "Sweeping Gunfire must launch moving bolts in USE"
        );

        // 6. Thermal Grenade: fast arc (<= 0.6s) and matching explosion delay.
        let (_, tg_use, tg_hit) = ability_clips_and_fx(
            &install,
            &catalog,
            &source,
            &table,
            "abl.smuggler.thermal_grenade",
            "DualPistol",
        );
        let tg_proj = tg_use
            .iter()
            .find(|r| r.name.contains("sm_thermaldetonator_01"))
            .expect("Thermal Grenade projectile missing");
        assert!(tg_proj.arcs.iter().all(|a| a.duration <= 0.6));
        let tg_exp = tg_hit
            .iter()
            .find(|r| r.name.contains("sm_thermaldetonator_explosion"))
            .expect("Thermal Grenade explosion missing");
        assert!((tg_exp.instance_start_delay - tg_proj.arcs[0].duration).abs() < 0.05);

        // 7. Distraction: projectile mover + impact in USE (0-damage interrupt).
        let (_, dis_use, _) = ability_clips_and_fx(
            &install,
            &catalog,
            &source,
            &table,
            "abl.smuggler.distraction",
            "DualPistol",
        );
        assert!(
            dis_use
                .iter()
                .any(|r| r.name.contains("sp_distraction_projectile")
                    && r.dummies.iter().any(|d| d.speed > 10.0))
        );
        assert!(
            dis_use
                .iter()
                .any(|r| r.name.contains("sm_distraction_target"))
        );

        // 8. Electrocute & Lightning Strike: lightning beams present.
        let (_, _, elec_hit) = ability_clips_and_fx(
            &install,
            &catalog,
            &source,
            &table,
            "abl.sith_inquisitor.electrocution",
            "Saber",
        );
        assert!(elec_hit.iter().any(|r| r.lightning.len() >= 4));
        let (_, ls_use, ls_hit) = ability_clips_and_fx(
            &install,
            &catalog,
            &source,
            &table,
            "abl.sith_inquisitor.lightning_strike",
            "Saber",
        );
        assert!(!ls_use.is_empty());
        assert!(ls_hit.iter().any(|r| r.lightning.len() >= 2));

        // 9. Hammer Shot & Rapid Shots: moving bolts, no false deflect clash `163`.
        for (abl, w) in [
            ("abl.trooper.hammer_shot", "Rifle"),
            ("abl.bounty_hunter.rapid_shots", "DualPistol"),
        ] {
            let (_, _, hit) = ability_clips_and_fx(&install, &catalog, &source, &table, abl, w);
            assert!(
                hit.iter().all(|r| r.name != "163"),
                "{abl} must not play deflect-only clash 163 on normal hit"
            );
            assert!(
                hit.iter()
                    .any(|r| r.name.contains("blaster_bolt")
                        && r.dummies.iter().any(|d| d.speed > 10.0)),
                "{abl} must launch moving blaster bolts"
            );
        }

        // 10. High Impact Bolt: moving projectile present.
        let (_, _, hib_hit) = ability_clips_and_fx(
            &install,
            &catalog,
            &source,
            &table,
            "abl.trooper.high_impact_round",
            "Rifle",
        );
        assert!(
            hib_hit
                .iter()
                .any(|r| r.name.contains("tr_high_impact_projectile")
                    && r.dummies.iter().any(|d| d.speed > 10.0))
        );

        // 11. Flame Burst: continuous flame emitters (`emit_frequency == 0.0`, not omitted `-1.0`).
        let (_, fb_burst_use, _) = ability_clips_and_fx(
            &install,
            &catalog,
            &source,
            &table,
            "abl.bounty_hunter.flame_burst",
            "DualPistol",
        );
        let fb_cast = fb_burst_use
            .iter()
            .find(|r| r.name.contains("bh_flame_burst_cast"))
            .expect("bh_flame_burst_cast missing");
        assert!(
            fb_cast
                .emitters
                .iter()
                .any(|e| e.name == "orange_jet" && e.emit_frequency >= 0.0)
        );

        // 12. Rail Shot: beam `source_node` resolves to `1_source_dummy` and dummy anchors exist.
        let (_, _, rs_hit) = ability_clips_and_fx(
            &install,
            &catalog,
            &source,
            &table,
            "abl.bounty_hunter.rail_shot",
            "DualPistol",
        );
        let rs_beam = rs_hit
            .iter()
            .find(|r| r.name.contains("bh_rail_shot_beam"))
            .expect("bh_rail_shot_beam missing");
        assert!(
            rs_beam
                .lightning
                .iter()
                .all(|z| z.source_node.as_deref() == Some("1_source_dummy"))
        );
        assert!(rs_beam.dummies.iter().any(|d| d.name == "1_source_dummy"));
        assert!(rs_beam.dummies.iter().any(|d| d.name == "2_target_dummy"));

        // 13. Deadly Onslaught: no skytrooper droid jetpack mesh in torso.
        let (_, do_use, do_hit) = ability_clips_and_fx(
            &install,
            &catalog,
            &source,
            &table,
            "abl.bounty_hunter.deadly_onslaught",
            "DualPistol",
        );
        assert!(
            do_use
                .iter()
                .chain(&do_hit)
                .all(|r| !r.name.contains("rocketbackpack"))
        );

        // 14. Saber Ward: persistent energy sphere in USE with Caster target.
        for abl in ["abl.jedi_knight.saber_ward", "abl.sith_warrior.saber_ward"] {
            let (_, sw_use, _) =
                ability_clips_and_fx(&install, &catalog, &source, &table, abl, "Saber");
            assert!(
                sw_use
                    .iter()
                    .any(|r| r.name.contains("saber_ward_persistant")),
                "{abl} must spawn persistent ward in USE"
            );
        }

        // 15. Force Sweep: PBAoE wave ring in USE on Caster.
        let (_, sweep_use, _) = ability_clips_and_fx(
            &install,
            &catalog,
            &source,
            &table,
            "abl.jedi_knight.sweep",
            "Saber",
        );
        assert!(
            sweep_use
                .iter()
                .any(|r| r.name.contains("jk_guardian_leap_landing")),
            "Force Sweep must spawn jk_guardian_leap_landing in USE"
        );
    }
}
