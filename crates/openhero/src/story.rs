//! A class story in play: the Preferences button that starts the Jedi
//! Knight's story from its intro, the quest log following what conversations
//! do, and what the story hands on next.
//!
//! `OPENHERO_STORY=<class>` (`jedi_knight`; also `trooper`, whose intro the
//! data names the same way) starts a run as a new character of that class:
//! in the area of the class's first mission, beside the NPC its intro
//! script makes talk, with that mission at the step the intro asks for
//! (`swtor_world::story::class_start`). Once the NPC is in the area, its
//! conversation plays as the game's "ambush" does. The button restarts the
//! viewer with it, as the Bounty Hunter ship button does.
//!
//! While any conversation plays, each node it enters applies its grants,
//! its quest variable and its ends to the log (`swtor_world::story::apply_node`),
//! and a "speak to" task ticks when the conversation closes. The HUD log
//! names every change, and when a mission completes, the missions the
//! conversation that ended it hands on to. The log is saved to `quests.txt`
//! in the settings folder after each change. `tor story <class>` prints the
//! whole chain.

use bevy::prelude::*;
use std::sync::{Arc, Mutex, mpsc};
use swtor_world::story::{self, ClassStart, Event, Story};

use crate::{Game, QuestIndex};

pub(crate) const STORY_ENV: &str = "OPENHERO_STORY";

/// A Preferences label's class, as the data names it (`jedi_wizard` for the
/// Jedi Consular, `spy` for the Imperial Agent).
pub(crate) fn class_of_label(label: &str) -> Option<&'static str> {
    Some(match label {
        "Jedi Knight" => "jedi_knight",
        "Jedi Consular" => "jedi_wizard",
        "Trooper" => "trooper",
        "Smuggler" => "smuggler",
        "Sith Warrior" => "sith_warrior",
        "Sith Inquisitor" => "sith_sorcerer",
        "Bounty Hunter" => "bounty_hunter",
        "Imperial Agent" => "spy",
        _ => return None,
    })
}

/// The loadout key (`input::options::LOADOUTS`) of a data class name.
pub(crate) fn loadout_of_class(class: &str) -> &str {
    match class {
        "jedi_wizard" => "jedi_consular",
        "sith_sorcerer" => "sith_inquisitor",
        "spy" => "agent",
        other => other,
    }
}

/// The class story asked for from Preferences: the run restarts into it.
#[derive(Resource)]
pub(crate) struct StoryTestRequest(pub &'static str);

/// The story this run was started for, until its intro has played.
#[derive(Resource)]
pub(crate) struct StoryRun {
    start: ClassStart,
    since: std::time::Instant,
}

/// Every conversation's quest links, read on a worker the first time a story
/// line needs them (3.5 s).
#[derive(Resource, Default)]
pub(crate) struct StoryIndex {
    story: Option<Arc<Story>>,
    pending: Option<Mutex<mpsc::Receiver<Story>>>,
}

impl StoryIndex {
    pub(crate) fn start(
        &mut self,
        install: Arc<tor_vfs::Install>,
        catalog: Arc<swtor_world::catalog::PrototypeCatalog>,
    ) {
        if self.story.is_some() || self.pending.is_some() {
            return;
        }
        let (send, waiting) = mpsc::channel();
        std::thread::spawn(move || {
            tor_vfs::priority::background();
            let _ = send.send(Story::load(&install, &catalog));
        });
        self.pending = Some(Mutex::new(waiting));
    }

    /// The links when the worker has them, never waiting: read cold they
    /// took 47 s, a frozen window as a mission was turned in.
    fn ready(&mut self) -> Option<Arc<Story>> {
        if self.story.is_none() {
            let got = self
                .pending
                .as_ref()
                .and_then(|p| p.lock().ok()?.try_recv().ok());
            if let Some(story) = got {
                self.story = Some(Arc::new(story));
                self.pending = None;
            }
        }
        self.story.clone()
    }
}

/// The class `OPENHERO_STORY` names, if any.
pub(crate) fn requested_class() -> Option<String> {
    viewer::run_env::var(STORY_ENV)
        .ok()
        .map(|c| c.trim().to_ascii_lowercase())
        .filter(|c| !c.is_empty())
}

/// How far from the intro's NPC the player arrives, in metres.
const ARRIVE_AWAY: f32 = 2.5;

/// Where a class's story starts, as [`read_start`] finds it on a worker.
pub(crate) struct FoundStart {
    missions: swtor_world::quests::Missions,
    start: ClassStart,
    area: String,
    spawn: swtor_world::areas::TaxiPoint,
    millis: f64,
}

/// The story start being read on a worker thread: the window keeps drawing
/// its loading screen meanwhile (read cold, the missions and the class's
/// conversations took 39 s, all of it a white window that took no clicks).
#[derive(Resource)]
pub(crate) struct StoryStart {
    pub(crate) class: String,
    pub(crate) task: Option<bevy::tasks::Task<Result<FoundStart, String>>>,
}

/// The loading screen up while [`StoryStart`] reads, and its camera.
#[derive(Component)]
pub(crate) struct StoryWait;

/// Starts [`read_start`] on a worker.
pub(crate) fn spawn_read(
    install: Arc<tor_vfs::Install>,
    catalog: Arc<swtor_world::catalog::PrototypeCatalog>,
    class: String,
) -> bevy::tasks::Task<Result<FoundStart, String>> {
    bevy::tasks::AsyncComputeTaskPool::get()
        .spawn(async move { read_start(&install, &catalog, &class) })
}

/// Reads where the class's story starts: its missions, its intro, the area
/// and the spot to arrive at. Touches nothing of the game, so it runs on a
/// worker; [`apply_start`] sets the game up from it.
pub(crate) fn read_start(
    install: &Arc<tor_vfs::Install>,
    catalog: &Arc<swtor_world::catalog::PrototypeCatalog>,
    class: &str,
) -> Result<FoundStart, String> {
    let started = std::time::Instant::now();
    let missions = swtor_world::quests::Missions::load(install, catalog, "en-us");
    let mut start = story::class_start(install, catalog, &missions, class)
        .map_err(|why| format!("story {class}: {why}"))?;
    let Some(area) = start.area.map(|a| a.to_string()) else {
        return Err(format!("story {class}: its first mission names no area"));
    };
    let spawners = swtor_world::spawners::area_spawners(install, &area).unwrap_or_default();
    // The intro's step names whom to meet when it has a "speak to" task;
    // an intro on the mission's first step does not, and its speaker's
    // spawner is found in the area by name (`braden`, `overseer_harkun`).
    let by_name = |name: &str| {
        let key = crate::cast::norm(name.rsplit('.').next().unwrap_or(name));
        (!key.is_empty())
            .then(|| {
                spawners
                    .iter()
                    .filter(|s| s.kind == swtor_world::spawners::SpawnerKind::Creature)
                    .find(|s| crate::cast::norm(&s.name).contains(&key))
            })
            .flatten()
    };
    let found = start
        .spawner
        .as_deref()
        .and_then(|name| spawners.iter().find(|s| s.fqn == name))
        .or_else(|| by_name(&start.npc))
        .or_else(|| by_name(&start.conversation));
    if start.spawner.is_none()
        && let Some(s) = found
    {
        start.spawner = Some(s.fqn.clone());
    }
    let Some(npc) = found else {
        return Err(format!(
            "story {class}: {} is not placed in area {area}",
            start.spawner.as_deref().unwrap_or("the intro's NPC")
        ));
    };
    // Off the NPC's back along its turn applied to +Z, flattened: the
    // Knight's Derrin Weller works at a console, and this is the open floor
    // behind him. The intro's stage places both for the scene.
    let ahead = npc.rotation.rotate(fmt_swtor::math::V3::new(0.0, 0.0, 1.0));
    let (ax, az) = (ahead.x, ahead.z);
    let len = (ax * ax + az * az).sqrt().max(1e-3);
    let (ax, az) = (ax / len, az / len);
    let at = [
        npc.position[0] + ax * ARRIVE_AWAY,
        npc.position[1],
        npc.position[2] + az * ARRIVE_AWAY,
    ];
    // Facing back at the NPC.
    let yaw = (-ax).atan2(-az).to_degrees();
    let spawn = swtor_world::areas::TaxiPoint {
        name: format!("{} intro", story::words(class)),
        position: at.map(|v| v / swtor_world::spawners::GR2_TO_METRES),
        rotation: [0.0, yaw, 0.0],
    };
    Ok(FoundStart {
        missions,
        start,
        area,
        spawn,
        millis: started.elapsed().as_secs_f64() * 1000.0,
    })
}

/// Sets the game up for the story [`read_start`] found: the quest log of a
/// new character at the intro's step, the run's record. Answers the area and
/// the spot to load.
#[allow(clippy::too_many_arguments)]
pub(crate) fn apply_start(
    commands: &mut Commands,
    game: &mut Game,
    index: &mut QuestIndex,
    stories: &mut StoryIndex,
    install: &Arc<tor_vfs::Install>,
    catalog: &Arc<swtor_world::catalog::PrototypeCatalog>,
    class: &str,
    found: FoundStart,
) -> (String, swtor_world::areas::TaxiPoint) {
    let FoundStart {
        missions,
        start,
        area,
        spawn,
        millis,
    } = found;
    if index.missions.is_none() {
        index.missions = Some(missions);
    }
    let Some(missions) = index.missions.as_ref() else {
        return (area, spawn);
    };
    // A new character: this mission alone, at the intro's step.
    game.world.quests = sim::quests::Log::default();
    for (quest, step) in &start.held {
        game.world.quests.take(*quest);
        game.world.quests.set_step(*quest, *step);
    }
    save_quests(game);
    let title = missions
        .get(start.quest)
        .map_or("?".to_string(), |m| m.label().to_string());
    let task = task_line(missions, start.quest, start.step);
    game.log.push(format!(
        "Story test, {}: {title}, step {}: {task}. Its intro plays {} ({}). `tor story {class}` lists the whole story.",
        story::words(class),
        start.step,
        start.conversation.rsplit('.').next().unwrap_or(&start.conversation),
        start.script.rsplit('.').next().unwrap_or(&start.script),
    ));
    info!("story {class}: start read in {millis:.0} ms (on a worker): {start:?}");
    stories.start(install.clone(), catalog.clone());
    if let Some(shots) = StoryShots::from_env() {
        commands.insert_resource(shots);
    }
    commands.insert_resource(StoryRun {
        start,
        since: std::time::Instant::now(),
    });
    (area, spawn)
}

/// `OPENHERO_STORY_SHOTS=<folder>`: screenshots of the intro at the seconds
/// `OPENHERO_STORY_SHOT_TIMES` lists (`1,5,10`; every 3 s to 33 s by
/// default), counted from when it opens, then the run ends. How the
/// intro is checked with no one at the window. `OPENHERO_STORY_CLOSE_AT=<s>`
/// closes the conversation at that second, as Escape would, so the HUD's
/// mission tracker after it can be taken too.
#[derive(Resource)]
pub(crate) struct StoryShots {
    dir: std::path::PathBuf,
    times: Vec<f32>,
    opened: Option<std::time::Instant>,
    next: usize,
    close_at: Option<f32>,
}

impl StoryShots {
    pub(crate) fn from_env() -> Option<StoryShots> {
        let dir = std::env::var("OPENHERO_STORY_SHOTS")
            .ok()
            .filter(|d| !d.trim().is_empty())?;
        let mut times: Vec<f32> = std::env::var("OPENHERO_STORY_SHOT_TIMES")
            .ok()
            .map(|t| t.split(',').filter_map(|v| v.trim().parse().ok()).collect())
            .unwrap_or_else(|| (0..12).map(|i| 1.0 + 3.0 * i as f32).collect());
        times.sort_by(f32::total_cmp);
        let dir = std::path::PathBuf::from(dir);
        let _ = std::fs::create_dir_all(&dir);
        let close_at = std::env::var("OPENHERO_STORY_CLOSE_AT")
            .ok()
            .and_then(|v| v.trim().parse().ok());
        Some(StoryShots {
            dir,
            times,
            opened: None,
            next: 0,
            close_at,
        })
    }
}

pub(crate) fn story_shots(
    mut commands: Commands,
    shots: Option<ResMut<StoryShots>>,
    mut game: ResMut<Game>,
    mut exit: MessageWriter<AppExit>,
) {
    let Some(mut shots) = shots else { return };
    let opened = match shots.opened {
        Some(at) => at,
        None if game.talk.is_some() => *shots.opened.insert(std::time::Instant::now()),
        None => return,
    };
    let t = opened.elapsed().as_secs_f32();
    if shots.close_at.is_some_and(|at| t >= at) && game.talk.is_some() {
        info!("story shot: closing the conversation at {t:.1} s");
        game.talk = None;
        shots.close_at = None;
    }
    while shots.next < shots.times.len() && t >= shots.times[shots.next] {
        let path = shots
            .dir
            .join(format!("intro_{:05.1}s.png", shots.times[shots.next]));
        info!("story shot: {}", path.display());
        commands
            .spawn(bevy::render::view::screenshot::Screenshot::primary_window())
            .observe(bevy::render::view::screenshot::save_to_disk(path));
        shots.next += 1;
    }
    if shots.next == shots.times.len() && t > shots.times.last().copied().unwrap_or(0.0) + 2.0 {
        exit.write(AppExit::Success);
    }
}

/// How long the intro waits for its NPC before giving up.
const INTRO_WAIT_SECONDS: f32 = 90.0;

/// How long the intro waits for its own cast to be dressed after the last
/// one came: a cast still coming (a busy load dresses one every few
/// seconds) is waited for, as the game loads a scene before playing it.
const CAST_WAIT_SECONDS: f32 = 25.0;

/// The longest the intro waits for its cast in all.
const CAST_WAIT_MAX_SECONDS: f32 = 75.0;

/// Plays the intro once its NPC is in the area, as the class's script does,
/// after the cast the area does not place (the dropship, the padawans) is
/// dressed, so the timeline's first actions find them.
#[allow(clippy::too_many_arguments)]
pub(crate) fn play_intro(
    mut commands: Commands,
    mut game: ResMut<Game>,
    run: Option<Res<StoryRun>>,
    shared_install: Option<Res<viewer::SharedInstall>>,
    shared_catalog: Option<Res<viewer::SharedCatalog>>,
    walk: Option<Res<crate::Walk>>,
    pending: Option<ResMut<crate::PendingAreaNpcs>>,
    bodies: Query<&viewer_bodies::SkinnedBody>,
    mut cast_wait: Local<Option<(Vec<String>, std::time::Instant)>>,
    // How many of the cast were dressed when one last came, and when.
    mut cast_came: Local<usize>,
    mut cast_moved: Local<Option<std::time::Instant>>,
) {
    let Some(run) = run else { return };
    if game.talk.is_some() || game.menu.open || game.creating {
        return;
    }
    let Some(spawner) = run.start.spawner.clone() else {
        commands.remove_resource::<StoryRun>();
        return;
    };
    let Some(npc) = game.npcs.iter().find(|n| n.record == spawner).cloned() else {
        if run.since.elapsed().as_secs_f32() > INTRO_WAIT_SECONDS {
            game.log
                .push(format!("story intro: {spawner} never came into the area"));
            commands.remove_resource::<StoryRun>();
        }
        return;
    };
    // Its own cast first, out of sight until the scene stands each on a mark.
    let dressed = crate::cast::dressed(&bodies);
    match cast_wait.as_ref() {
        None => {
            let (Some(install), Some(catalog), Some(mut pending)) = (
                shared_install.as_deref(),
                shared_catalog.as_deref(),
                pending,
            ) else {
                return;
            };
            let names = match catalog
                .0
                .find_conversation(&install.0, &run.start.conversation)
            {
                Ok((_, c)) => {
                    let cast = crate::cast::missing_cast(&game, &c, &dressed);
                    // The cast the scene dresses itself when it opens (one
                    // whose own body stands far across the area, such as the
                    // Knight's holocall with `benor_unaw`): their looks are
                    // made on a worker while the rest of the cast comes.
                    let me = game.world.unit(viewer::PLAYER).map(|u| u.position);
                    let near = |p: [i32; 3]| {
                        me.is_none_or(|m| {
                            let d = |i: usize| f64::from(p[i] - m[i]);
                            (d(0) * d(0) + d(1) * d(1) + d(2) * d(2)).sqrt() < 6_500.0
                        })
                    };
                    let mut skip: Vec<String> = game
                        .npcs
                        .iter()
                        .filter(|n| near(n.position))
                        .map(|n| crate::cast::norm(&n.name))
                        .collect();
                    skip.extend(dressed.iter().map(|d| crate::cast::norm(d)));
                    skip.extend(cast.iter().map(|(name, _)| crate::cast::norm(name)));
                    let mut speakers: Vec<u64> = c.nodes.iter().filter_map(|n| n.speaker).collect();
                    speakers.sort_unstable();
                    speakers.dedup();
                    viewer_bodies::prefetch_cast_looks(
                        install.0.clone(),
                        catalog.0.clone(),
                        c.cast.iter().map(|(_, fqn)| fqn.clone()).collect(),
                        speakers,
                        skip,
                    );
                    crate::cast::queue(&mut pending, walk.as_deref(), &cast)
                }
                Err(_) => vec![],
            };
            info!("story intro: dressing its cast first: {names:?}");
            *cast_wait = Some((names, std::time::Instant::now()));
            return;
        }
        Some((names, since)) => {
            let ready = names.iter().all(|n| dressed.iter().any(|d| d == n));
            let came = names.iter().filter(|n| dressed.contains(n)).count();
            // The wait starts again each time another of the cast is dressed.
            if came > *cast_came || cast_moved.is_none() {
                *cast_came = came;
                *cast_moved = Some(std::time::Instant::now());
            }
            let still_coming =
                cast_moved.is_some_and(|t| t.elapsed().as_secs_f32() < CAST_WAIT_SECONDS);
            // The looks the scene will dress itself are waited for too.
            let looks_coming = viewer_bodies::cast_looks_building();
            if ((!ready && still_coming) || looks_coming)
                && since.elapsed().as_secs_f32() < CAST_WAIT_MAX_SECONDS
            {
                return;
            }
            let missing: Vec<&String> = names.iter().filter(|n| !dressed.contains(n)).collect();
            if !missing.is_empty() {
                info!("story intro: cast not dressed in time: {missing:?}");
            }
        }
    }
    // The run may have started over the log: the intro's step again.
    for (quest, step) in &run.start.held {
        if game.world.quests.progress(*quest).is_none() {
            game.world.quests.take(*quest);
            game.world.quests.set_step(*quest, *step);
        }
    }
    let from = game.log.len();
    let intro = Intro {
        npc: npc.name.clone(),
        conversation: run.start.conversation.clone(),
        node: run.start.node,
    };
    let opening = std::time::Instant::now();
    open_intro(
        &mut game,
        &intro,
        shared_install.as_deref().map(|s| &*s.0),
        shared_catalog.as_deref().map(|c| &*c.0),
    );
    info!(
        "perf: story intro opened in {:.0} ms",
        opening.elapsed().as_secs_f64() * 1000.0
    );
    if game.talk.is_some()
        && let Ok(mut held) = INTRO.lock()
    {
        *held = Some(intro);
    }
    for line in &game.log[from..] {
        info!("story intro: {line}");
    }
    match &game.talk {
        Some(talk) => info!(
            "story intro: {} with {} from node {:?}",
            talk.name, npc.name, talk.walk.at
        ),
        None => info!("story intro: {} did not open", run.start.conversation),
    }
    commands.remove_resource::<StoryRun>();
}

/// A class story's intro: its NPC, its conversation and the node it starts
/// from. Kept from when it opens until it is played to its end, so leaving
/// it part way (Escape) and talking to the NPC again starts it over.
#[derive(Clone)]
struct Intro {
    npc: String,
    conversation: String,
    node: i64,
}

static INTRO: Mutex<Option<Intro>> = Mutex::new(None);

/// Opens `intro`'s conversation with its NPC from the intro's own start
/// node.
fn open_intro(
    game: &mut Game,
    intro: &Intro,
    install: Option<&tor_vfs::Install>,
    catalog: Option<&viewer::talk::PrototypeCatalog>,
) {
    viewer_talk::open_npc_conversation_with(
        game,
        &intro.npc,
        Some(&intro.conversation),
        install,
        catalog,
    );
    if let Some(talk) = game.talk.as_mut()
        && talk.walk.at != Some(intro.node)
        && talk.walk.conversation.resolve(intro.node).is_some()
    {
        let (class, female) = (talk.class.clone(), talk.female);
        talk.walk = viewer::talk::Walk::new(talk.walk.conversation.clone(), intro.node);
        talk.walk.know(&game.world.quests);
        talk.walk.skip_silent_routing(&class, female);
    }
}

/// Starts the story intro over when the player talks to its NPC after
/// leaving it part way. Whether it did.
pub(crate) fn reopen_intro(
    game: &mut Game,
    npc: &str,
    install: Option<&tor_vfs::Install>,
    catalog: Option<&viewer::talk::PrototypeCatalog>,
) -> bool {
    let Some(intro) = INTRO
        .lock()
        .ok()
        .and_then(|i| i.clone())
        .filter(|i| i.npc == npc)
    else {
        return false;
    };
    open_intro(game, &intro, install, catalog);
    info!("story intro: {} again, from the start", intro.conversation);
    game.talk.is_some()
}

/// Applies what each conversation node does to the quest log as it plays,
/// and ticks the "speak to" task of the NPC when the conversation closes.
pub(crate) fn follow_conversations(
    mut game: ResMut<Game>,
    mut index: ResMut<QuestIndex>,
    mut stories: ResMut<StoryIndex>,
    shared_install: Option<Res<viewer::SharedInstall>>,
    shared_catalog: Option<Res<viewer::SharedCatalog>>,
    mut talking_to: Local<Option<Option<String>>>,
    mut tested: Local<Vec<(u64, Vec<i64>)>>,
    mut hooked: Local<Vec<u64>>,
) {
    let install = shared_install.as_deref().map(|s| s.0.clone());
    let catalog = shared_catalog.as_deref().map(|c| c.0.clone());
    // The nodes a conversation passed through in the frame it closed (a
    // fight's silent last nodes) still do what they do, first.
    let tail = std::mem::take(&mut game.talk_tail);
    if !tail.is_empty() {
        for n in &tail {
            info!("story: node {} as the conversation closed", n.id);
            if let Some((q, ..)) = n.hook
                && !hooked.contains(&q)
            {
                hooked.push(q);
            }
        }
        let nodes: Vec<fmt_swtor::cnv::Node> =
            tail.into_iter().filter(story::node_matters).collect();
        apply_nodes(
            &mut game,
            &nodes,
            &mut index,
            &mut stories,
            install.as_ref(),
            catalog.as_ref(),
        );
    }
    let Some(talk) = game.talk.as_mut() else {
        // Left part way: not spoken to, and a story intro starts over the
        // next time. A holocom call left part way rings again.
        if std::mem::take(&mut game.talk_left) {
            *talking_to = None;
            tested.clear();
            game.holocall = None;
            game.holocall_caller = None;
            game.talk_object = None;
            hooked.clear();
            return;
        }
        // A holocom call played to its end does its mission's call task.
        if let Some(mission) = game.holocall.take() {
            game.holocall_caller = None;
            if index.missions.is_none()
                && let (Some(install), Some(catalog)) = (install.as_ref(), catalog.as_ref())
            {
                index.start(install.clone(), catalog.clone());
            }
            if let Some(missions) = index.missions() {
                let changes = missions.record_holocall(&mut game.world.quests, mission);
                let title = missions
                    .by_index(mission)
                    .map_or_else(String::new, |m| m.label().to_string());
                info!("story: answered the holocom for {title}: {changes:?}");
                if !changes.is_empty() {
                    game.log.push(format!("holocom call done: {title}"));
                }
                save_quests(&mut game);
            }
        }
        // Played to its end: the NPC's "speak to" task, and the intro is
        // over.
        if let Some(Some(record)) = talking_to.as_ref()
            && let Ok(mut intro) = INTRO.lock()
            && intro.as_ref().is_some_and(|i| {
                game.npcs
                    .iter()
                    .any(|n| n.name == i.npc && &n.record == record)
            })
        {
            *intro = None;
        }
        // A "speak to" task the conversation's own lines were gated on is
        // done, before the NPC's record is (which may move the mission on).
        // Not for a quest whose task the conversation credited itself by
        // a node's hook: its opening's gate lists every task it can credit
        // (each hologram talk opens on all four statues' hooks).
        let hooked = std::mem::take(&mut *hooked);
        let tested: Vec<(u64, Vec<i64>)> = std::mem::take(&mut *tested)
            .into_iter()
            .filter(|(q, _)| !hooked.contains(q))
            .collect();
        if talking_to.is_some()
            && !tested.is_empty()
            && let Some(missions) = index.loaded()
        {
            let changes = missions.record_conversation(&mut game.world.quests, &tested);
            if !changes.is_empty() {
                info!("story: the conversation was its mission's speak-to");
                crate::combat_input::report_mission_changes(&mut game, missions, changes);
                save_quests(&mut game);
            }
        }
        if let Some(Some(npc)) = talking_to.take() {
            info!("story: spoke to {npc} to the end");
            crate::tick_missions(
                &mut game,
                &npc,
                true,
                &mut index,
                install.as_ref(),
                catalog.as_ref(),
            );
            save_quests(&mut game);
        }
        // The object whose use opened it: the use counts now.
        if let Some(record) = game.talk_object.take() {
            info!("story: used {record}, its scene played to the end");
            crate::tick_missions(
                &mut game,
                &record,
                true,
                &mut index,
                install.as_ref(),
                catalog.as_ref(),
            );
            save_quests(&mut game);
        }
        return;
    };
    // The spawner record, which "speak to" tasks name.
    let npc = talk.npc.clone();
    *talking_to = Some(npc.and_then(|name| {
        game.npcs
            .iter()
            .find(|n| n.name == name)
            .map(|n| n.record.clone())
    }));
    let Some(talk) = game.talk.as_mut() else {
        return;
    };
    let entered = std::mem::take(&mut talk.walk.entered);
    for id in &entered {
        let n = talk.walk.conversation.node(*id);
        if let Some((q, ..)) = n.and_then(|n| n.hook)
            && !hooked.contains(&q)
        {
            hooked.push(q);
        }
        // The missions (and task states) its lines were gated on.
        for q in n.map_or(&[][..], |n| n.quests.as_slice()) {
            if q.flag != Some(false) && !q.steps.is_empty() {
                match tested.iter_mut().find(|(quest, _)| *quest == q.quest) {
                    Some((_, states)) => states.extend(q.steps.iter().copied()),
                    None => tested.push((q.quest, q.steps.clone())),
                }
            }
        }
        info!(
            "story: {} node {id}: line {:?}, next {:?}, beat {:?}",
            talk.name,
            n.and_then(|n| n.line.as_ref()).map(|(_, s)| s),
            n.map(|n| &n.next),
            n.and_then(|n| n.duration(&talk.class, talk.female)),
        );
    }
    let nodes: Vec<fmt_swtor::cnv::Node> = entered
        .iter()
        .filter_map(|id| talk.walk.conversation.node(*id).cloned())
        .filter(story::node_matters)
        .collect();
    apply_nodes(
        &mut game,
        &nodes,
        &mut index,
        &mut stories,
        install.as_ref(),
        catalog.as_ref(),
    );
}

/// Applies what conversation nodes do to the quest log, and says so in
/// the log.
fn apply_nodes(
    game: &mut Game,
    nodes: &[fmt_swtor::cnv::Node],
    index: &mut QuestIndex,
    stories: &mut StoryIndex,
    install: Option<&Arc<tor_vfs::Install>>,
    catalog: Option<&Arc<swtor_world::catalog::PrototypeCatalog>>,
) {
    if nodes.is_empty() {
        return;
    }
    if index.missions.is_none()
        && let (Some(install), Some(catalog)) = (install, catalog)
    {
        index.start(install.clone(), catalog.clone());
    }
    let Some(missions) = index.missions() else {
        return;
    };
    let mut lines = vec![];
    let mut done = vec![];
    let alignment_before = game.world.quests.alignment();
    for node in nodes {
        for event in story::apply_node(missions, &mut game.world.quests, node) {
            // A hidden mission (a class's global variables) is never
            // announced, as it never shows in the log or the tracker.
            if let Event::Granted { quest, .. } = &event
                && missions.get(*quest).is_some_and(|m| m.hidden)
            {
                continue;
            }
            let title = |q: u64| {
                missions
                    .get(q)
                    .map_or_else(|| format!("{q:016x}"), |m| m.label().to_string())
            };
            lines.push(match event {
                Event::Granted { quest, step } => format!(
                    "New mission: {}: {}",
                    title(quest),
                    task_line(missions, quest, step)
                ),
                Event::TaskDone { quest, step, key } => format!(
                    "mission {}: {} done",
                    title(quest),
                    missions
                        .get(quest)
                        .and_then(|m| m.tasks_at(step).iter().find(|t| t.key == key))
                        .and_then(|t| t.text.clone())
                        .unwrap_or_else(|| "a task".into())
                ),
                Event::Advanced { quest, to, .. } => format!(
                    "mission {}: now {}",
                    title(quest),
                    task_line(missions, quest, to)
                ),
                Event::Completed { quest } => {
                    done.push(quest);
                    format!("mission {}: complete", title(quest))
                }
                Event::Set { quest, variable } => {
                    format!("mission {}: story flag {variable} set", title(quest))
                }
            });
        }
    }
    // A light or dark side choice: the points it gave, the total and its tier.
    let (light, dark) = game.world.quests.alignment();
    for (side, before, now) in [
        ("Light", alignment_before.0, light),
        ("Dark", alignment_before.1, dark),
    ] {
        if now > before {
            game.alignment_flash.push(side == "Light");
            lines.push(format!(
                "{side} side +{} ({now} points, tier {})",
                now - before,
                sim::quests::alignment_tier(now)
            ));
        }
    }
    // A mission turned in gives its experience (the game's table, by its
    // level and difficulty); a hidden bookkeeping one gives none.
    for &quest in &done {
        if let Some(m) = missions.get(quest).filter(|m| !m.hidden) {
            let level = m.level.unwrap_or(i64::from(game.player_level)).max(1);
            let amount = missions.rewards.experience(level, m.difficulty);
            crate::experience::grant(game, &missions.rewards, amount, m.label());
        }
    }
    if !done.is_empty() {
        if let (Some(install), Some(catalog)) = (install, catalog) {
            stories.start(install.clone(), catalog.clone());
        }
        if let Some(story) = stories.ready() {
            for quest in done {
                let next: Vec<String> = story
                    .next_after(quest)
                    .iter()
                    .filter(|q| !story.is_instant(**q))
                    .filter_map(|q| missions.get(*q))
                    .map(|m| m.label().to_string())
                    .collect();
                if !next.is_empty() {
                    lines.push(format!("Next in the story: {}", next.join(", ")));
                }
            }
        }
    }
    for line in &lines {
        info!("story: {line}");
    }
    game.log.extend(lines);
    save_quests(game);
}

/// The first line of a mission's step, or "(no line)".
fn task_line(missions: &swtor_world::quests::Missions, quest: u64, step: i64) -> String {
    missions
        .get(quest)
        .and_then(|m| m.tasks_at(step).iter().find_map(|t| t.text.clone()))
        .unwrap_or_else(|| "(no line)".into())
}

/// The saved character this run plays (`OPENHERO_TOON=<id>`, or the one
/// the creator just made), whose quest log and place are kept apart from
/// the others' in `characters/`.
static TOON: std::sync::Mutex<Option<u32>> = std::sync::Mutex::new(None);

pub(crate) fn current_toon() -> Option<u32> {
    TOON.lock().ok().and_then(|t| *t).or_else(|| {
        viewer::run_env::var("OPENHERO_TOON")
            .ok()
            .and_then(|v| v.trim().parse().ok())
    })
}

pub(crate) fn set_toon(id: u32) {
    if let Ok(mut t) = TOON.lock() {
        *t = Some(id);
    }
}

/// No saved character plays any more (back at character select).
pub(crate) fn clear_toon() {
    if let Ok(mut t) = TOON.lock() {
        *t = None;
    }
    set_toon_name(None);
}

/// The name of the saved character being played, as the HUD shows it.
static TOON_NAME: Mutex<Option<String>> = Mutex::new(None);

pub(crate) fn set_toon_name(name: Option<String>) {
    if let Ok(mut n) = TOON_NAME.lock() {
        *n = name;
    }
}

/// The played character's name, when a saved character plays.
pub(crate) fn toon_name() -> Option<String> {
    TOON_NAME.lock().ok().and_then(|n| n.clone())
}

/// The played character's name as the HUD shows it (unit frame, character
/// sheet): the character picked at character select, else the one the run
/// plays without a pick ([`crate::charselect::unpicked_name`]).
pub(crate) fn player_name() -> String {
    toon_name().unwrap_or_else(crate::charselect::unpicked_name)
}

/// Where the quest log is kept: the character's own `characters/<id>.quests`
/// when a saved character is played, else `quests.txt` beside the settings.
pub(crate) fn quests_path() -> Option<std::path::PathBuf> {
    let dir = input::settings_dir()?;
    Some(match current_toon() {
        Some(id) => dir.join("characters").join(format!("{id}.quests")),
        None => dir.join("quests.txt"),
    })
}

/// Writes the quest log beside the settings, as conversations read it.
pub(crate) fn save_quests(game: &mut Game) {
    let Some(path) = quests_path() else { return };
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    if let Err(e) = std::fs::write(&path, game.world.quests.to_text()) {
        game.log.push(format!("{} not saved: {e}", path.display()));
    }
}

/// Starts the class's story in this run, with `player`'s look when given:
/// the current area goes, and the story's start is read and loaded behind
/// the loading screen, as a run started with `OPENHERO_STORY` does.
pub(crate) fn start_in_process(
    commands: &mut Commands,
    game: &mut Game,
    class: &'static str,
    player: Option<&str>,
) {
    viewer::run_env::set(STORY_ENV, class);
    viewer::run_env::set("OPENHERO_CLASS", class);
    if let Some(record) = player {
        viewer::run_env::set("OPENHERO_PLAYER", record);
    }
    // The story picks its own area and spot, and starts clean.
    for key in [
        "OPENHERO_AREA",
        "OPENHERO_TAXI",
        "OPENHERO_SPAWN_AT",
        "OPENHERO_SPAWN_TURN",
        "OPENHERO_CNV",
        "OPENHERO_TALK_TO",
        "OPENHERO_QUEST_STEP",
        "OPENHERO_DEMO",
        "OPENHERO_DEMO_SHIP",
        "OPENHERO_SHOT",
        "OPENHERO_SHOT_FRAME",
        "OPENHERO_APPEARANCE",
        "OPENHERO_CREATE",
    ] {
        viewer::run_env::remove(key);
    }
    game.menu.note = format!("Starting the {} story...", story::words(class));
    commands.queue(move |world: &mut World| {
        crate::area_switch::switch_to_story(world, class.to_string());
    });
}
