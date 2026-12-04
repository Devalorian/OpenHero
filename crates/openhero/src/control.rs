//! Opt-in local Unix socket control bridge for automated testing and agent play.
//!
//! Enabled when `--control-socket <path>` or `OPENHERO_CONTROL_SOCKET=<path>`
//! is set. Each client connection speaks newline-delimited JSON: one request
//! object per line (`{"cmd": "..."}`), answered with one JSON line
//! (`{"ok": true, ...}` or `{"ok": false, "error": "..."}`).
//!
//! Every action drives the same [`input::Frame`], camera rig, conversation, and
//! movement paths a human player uses, without teleporting or bypassing rules.

use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, SyncSender};
use std::time::{Duration, Instant};

use bevy::prelude::*;
use bevy::render::view::screenshot::{Screenshot, save_to_disk};
use input::{Action, Frame};
use serde_json::{Value, json};
use viewer::Stage;
use viewer_hud::TalkScene as _;

use crate::{AreaLoad, Game, Picking, QuestIndex, Walk, act, name_of, spawner};

/// Resolve the control socket path from `--control-socket <path>` or
/// `OPENHERO_CONTROL_SOCKET`.
pub fn socket_path_from_env() -> Option<PathBuf> {
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        if arg == "--control-socket" {
            if let Some(val) = args.next()
                && !val.trim().is_empty()
            {
                return Some(PathBuf::from(val));
            }
        } else if let Some(val) = arg.strip_prefix("--control-socket=")
            && !val.trim().is_empty()
        {
            return Some(PathBuf::from(val));
        }
    }
    std::env::var("OPENHERO_CONTROL_SOCKET")
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
}

pub struct ControlPlugin {
    pub socket_path: PathBuf,
}

impl Plugin for ControlPlugin {
    fn build(&self, app: &mut App) {
        match ControlBridge::bind(self.socket_path.clone()) {
            Ok(bridge) => {
                info!(
                    "control: listening on {}",
                    bridge.socket_path.display()
                );
                app.insert_resource(bridge).add_systems(
                    Update,
                    poll_control
                        .in_set(Stage::Input)
                        .after(crate::read_input)
                        .before(crate::interact),
                );
            }
            Err(err) => {
                error!(
                    "control: failed to bind {}: {err}",
                    self.socket_path.display()
                );
            }
        }
    }
}

struct PendingRequest {
    payload: Value,
    reply: SyncSender<Value>,
}

enum ActiveTask {
    Move {
        x: f32,
        y: f32,
        sprint: Option<bool>,
        walk: Option<bool>,
        until: Instant,
        reply: Option<SyncSender<Value>>,
    },
    WalkTo {
        target_x: f32,
        target_z: f32,
        tolerance: f32,
        sprint: Option<bool>,
        walk: Option<bool>,
        deadline: Instant,
        reply: SyncSender<Value>,
    },
    Wait {
        until: WaitCondition,
        started: Instant,
        deadline: Instant,
        reply: SyncSender<Value>,
    },
    Screenshot {
        path: PathBuf,
        deadline: Instant,
        reply: SyncSender<Value>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum WaitCondition {
    Ready,
    Talk,
    TalkWheel,
    TalkEnd,
    OutOfCombat,
    Idle,
}

impl WaitCondition {
    fn parse(name: &str) -> Option<Self> {
        match name.trim().to_ascii_lowercase().as_str() {
            "ready" | "loaded" => Some(Self::Ready),
            "talk" | "conversation" => Some(Self::Talk),
            "talk_wheel" | "wheel" | "choices" => Some(Self::TalkWheel),
            "talk_end" | "no_talk" => Some(Self::TalkEnd),
            "out_of_combat" | "safe" => Some(Self::OutOfCombat),
            "idle" => Some(Self::Idle),
            _ => None,
        }
    }
}

#[derive(Resource)]
struct ControlBridge {
    socket_path: PathBuf,
    rx: std::sync::Mutex<Receiver<PendingRequest>>,
    active: Option<ActiveTask>,
}

impl Drop for ControlBridge {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.socket_path);
    }
}

impl ControlBridge {
    fn bind(socket_path: PathBuf) -> std::io::Result<Self> {
        if let Some(parent) = socket_path.parent()
            && !parent.as_os_str().is_empty()
        {
            std::fs::create_dir_all(parent)?;
        }
        if socket_path.exists() {
            let _ = std::fs::remove_file(&socket_path);
        }
        let listener = UnixListener::bind(&socket_path)?;
        let (tx, rx) = mpsc::channel::<PendingRequest>();
        std::thread::Builder::new()
            .name("openhero-control".into())
            .spawn(move || {
                for stream in listener.incoming() {
                    let Ok(stream) = stream else {
                        break;
                    };
                    let tx = tx.clone();
                    std::thread::spawn(move || handle_client(stream, tx));
                }
            })?;
        Ok(Self {
            socket_path,
            rx: std::sync::Mutex::new(rx),
            active: None,
        })
    }
}

fn handle_client(stream: UnixStream, tx: mpsc::Sender<PendingRequest>) {
    let Ok(mut writer) = stream.try_clone() else {
        return;
    };
    let reader = BufReader::new(stream);
    for line in reader.lines() {
        let Ok(line) = line else {
            break;
        };
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let response = match serde_json::from_str::<Value>(trimmed) {
            Ok(payload) => {
                let (reply_tx, reply_rx) = mpsc::sync_channel::<Value>(1);
                if tx.send(PendingRequest {
                    payload,
                    reply: reply_tx,
                }).is_err()
                {
                    json!({ "ok": false, "error": "client is shutting down" })
                } else {
                    reply_rx
                        .recv_timeout(Duration::from_secs(30))
                        .unwrap_or_else(|_| json!({ "ok": false, "error": "request timed out" }))
                }
            }
            Err(err) => json!({ "ok": false, "error": format!("invalid json: {err}") }),
        };
        if writeln!(writer, "{response}").is_err() || writer.flush().is_err() {
            break;
        }
    }
}

fn parse_action(name: &str, slot: Option<u8>) -> Option<Action> {
    if let Some(s) = slot {
        if (1..=12).contains(&s) {
            return Some(Action::Slot { bar: 0, slot: s - 1 });
        }
        return None;
    }
    match name.trim().to_ascii_lowercase().as_str() {
        "interact" => Some(Action::Interact),
        "attack" => Some(Action::Attack),
        "rotation" => Some(Action::Rotation),
        "jump" => Some(Action::Jump),
        "dodge" => Some(Action::Dodge),
        "block" => Some(Action::Block),
        "sprint" => Some(Action::Sprint),
        "walk" => Some(Action::Walk),
        "target_nearest" => Some(Action::TargetNearest),
        "target_next" => Some(Action::TargetNext),
        "target_previous" => Some(Action::TargetPrevious),
        "clear_target" => Some(Action::ClearTarget),
        "lock_target" => Some(Action::LockTarget),
        "toggle_action_camera" => Some(Action::ToggleActionCamera),
        "menu" => Some(Action::Menu),
        "map" => Some(Action::Map),
        "inventory" => Some(Action::Inventory),
        s if s.starts_with("slot_") || s.starts_with("slot") => {
            let digits = s.trim_start_matches("slot").trim_start_matches('_');
            let n: u8 = digits.parse().ok()?;
            if (1..=12).contains(&n) {
                Some(Action::Slot { bar: 0, slot: n - 1 })
            } else {
                None
            }
        }
        _ => None,
    }
}

fn player_feet(game: &Game, walk: &Walk) -> Vec3 {
    walk.feet(&game.world).unwrap_or_else(|| {
        game.world
            .unit(viewer::PLAYER)
            .map_or(Vec3::ZERO, |u| viewer::to_bevy(u.position))
    })
}

fn in_combat(game: &Game) -> bool {
    game.world
        .unit(viewer::PLAYER)
        .is_some_and(|me| me.target.is_some_and(|t| game.world.unit(t).is_some_and(|u| u.hostile && u.alive())))
}

fn build_state_json(
    game: &Game,
    walk: &Walk,
    area: Option<&viewer::AreaPlay>,
    quest_index: Option<&QuestIndex>,
    loading: bool,
) -> Value {
    let feet = player_feet(game, walk);
    let me = game.world.unit(viewer::PLAYER);
    let player = me.map(|u| {
        json!({
            "position": [feet.x, feet.y, feet.z],
            "facing": game.facing,
            "yaw": game.rig.yaw,
            "pitch": game.rig.pitch,
            "hp": u.hp as f64 / 100.0,
            "max_hp": u.max_hp as f64 / 100.0,
            "resource": u.resource.current as f64 / 100.0,
            "max_resource": u.resource.max as f64 / 100.0,
            "alive": u.alive(),
            "sprinting": game.sprinting,
            "walking": game.walking,
            "in_combat": in_combat(game),
            "target_id": u.target.map(|t| t.0),
            "loadout": game.menu.gameplay.loadout_name(),
            "discipline": game.menu.gameplay.discipline_label(),
        })
    });

    let bar: Vec<Value> = game
        .bar
        .iter()
        .enumerate()
        .map(|(i, &id)| {
            let def = game.world.ability(id);
            let cd = game.world.cooldown_of(viewer::PLAYER, id);
            let cooldown_ms = cd.map_or(0, |(ends, _)| ends.saturating_sub(game.world.now));
            json!({
                "slot": i + 1,
                "name": name_of(id),
                "ready": cooldown_ms == 0,
                "cooldown_ms": cooldown_ms,
                "range_m": def.map_or(0.0, |d| d.range as f64 / 100.0),
            })
        })
        .collect();

    let mut npcs: Vec<(f32, Value)> = game
        .npcs
        .iter()
        .map(|npc| {
            let pos = viewer::to_bevy(npc.position);
            let dist = feet.distance(pos);
            (
                dist,
                json!({
                    "name": npc.name,
                    "position": [pos.x, pos.y, pos.z],
                    "distance": dist,
                    "has_conversation": npc.conversation.is_some(),
                }),
            )
        })
        .collect();
    npcs.sort_by(|a, b| a.0.total_cmp(&b.0));

    let mut foes: Vec<(f32, Value)> = game
        .foe_names
        .iter()
        .filter_map(|(&id, name)| {
            let u = game.world.unit(id)?;
            let pos = walk
                .foes
                .get(&id)
                .map(|f| viewer::area_to_bevy(f.motion.feet))
                .unwrap_or_else(|| viewer::to_bevy(u.position));
            let dist = feet.distance(pos);
            Some((
                dist,
                json!({
                    "id": id.0,
                    "name": name,
                    "position": [pos.x, pos.y, pos.z],
                    "distance": dist,
                    "hp": u.hp as f64 / 100.0,
                    "max_hp": u.max_hp as f64 / 100.0,
                    "alive": u.alive(),
                }),
            ))
        })
        .collect();
    foes.sort_by(|a, b| a.0.total_cmp(&b.0));

    let mut quests = Vec::new();
    for (qid, progress) in game.world.quests.iter() {
        let sim::quests::Progress::At(step_num) = progress else {
            continue;
        };
        let meta = quest_index
            .and_then(|qi| qi.missions.as_ref())
            .and_then(|ms| ms.get(qid));
        let (title, tasks) = match meta {
            Some(m) => {
                let tasks: Vec<Value> = m
                    .tasks_at(step_num)
                    .iter()
                    .map(|t| {
                        let cur = game.world.quests.task_count(qid, t.key);
                        let done = t.count > 0 && cur >= t.count;
                        json!({
                            "text": t.text.clone().unwrap_or_else(|| format!("Objective {}", t.number)),
                            "count": cur,
                            "goal": t.count,
                            "done": done,
                        })
                    })
                    .collect();
                (m.label().to_string(), tasks)
            }
            None => (format!("Quest {qid:016x}"), Vec::new()),
        };
        quests.push(json!({
            "id": format!("0x{qid:016x}"),
            "title": title,
            "step": step_num,
            "tasks": tasks,
        }));
    }

    let talk = game.talk.as_ref().map(|t| {
        let scene = t.scene();
        let choices: Vec<Value> = if t.wheel_visible() {
            scene
                .choices
                .iter()
                .enumerate()
                .map(|(i, text)| json!({ "index": i + 1, "text": text }))
                .collect()
        } else {
            Vec::new()
        };
        json!({
            "active": true,
            "speaker": scene.speaker,
            "line": scene.line,
            "wheel_visible": t.wheel_visible(),
            "ended": t.walk.ended(),
            "choices": choices,
        })
    });

    json!({
        "ok": true,
        "loading": loading,
        "area": area.map(|a| json!({ "id": a.id, "name": a.area.name })),
        "player": player,
        "bar": bar,
        "npcs": npcs.into_iter().map(|(_, v)| v).collect::<Vec<_>>(),
        "foes": foes.into_iter().map(|(_, v)| v).collect::<Vec<_>>(),
        "quests": quests,
        "talk": talk,
        "ui": {
            "menu_open": game.menu.open,
            "creating": game.creating,
            "flash_hud": game.flash_hud,
            "flash_prefs_open": game.flash_prefs_open,
        },
    })
}

fn check_wait_condition(cond: WaitCondition, game: &Game, loading: bool) -> bool {
    match cond {
        WaitCondition::Ready => !loading,
        WaitCondition::Talk => game.talk.is_some(),
        WaitCondition::TalkWheel => game.talk.as_ref().is_some_and(|t| t.wheel_visible()),
        WaitCondition::TalkEnd => game.talk.is_none(),
        WaitCondition::OutOfCombat => !in_combat(game),
        WaitCondition::Idle => game.movement == (0.0, 0.0),
    }
}

#[allow(clippy::too_many_arguments)]
fn poll_control(
    mut commands: Commands,
    mut bridge: ResMut<ControlBridge>,
    mut game: ResMut<Game>,
    walk: Res<Walk>,
    area: Option<Res<viewer::AreaPlay>>,
    quest_index: Option<Res<QuestIndex>>,
    enemy_list: Option<Res<spawner::EnemyList>>,
    area_load: Option<Res<AreaLoad>>,
    picking: Option<Res<Picking>>,
    mut exit: MessageWriter<AppExit>,
) {
    let loading = area_load.is_some() || picking.is_some();

    // 1. Step any active multi-frame task first.
    let mut finished = false;
    if let Some(task) = bridge.active.as_mut() {
        match task {
            ActiveTask::Move {
                x,
                y,
                sprint,
                walk: walk_flag,
                until,
                ..
            } => {
                if let Some(s) = *sprint {
                    game.sprinting = s;
                }
                if let Some(w) = *walk_flag {
                    game.walking = w;
                }
                if Instant::now() >= *until {
                    game.movement = (0.0, 0.0);
                    finished = true;
                } else {
                    game.movement = (*x, *y);
                }
            }
            ActiveTask::WalkTo {
                target_x,
                target_z,
                tolerance,
                sprint,
                walk: walk_flag,
                deadline,
                ..
            } => {
                if let Some(s) = *sprint {
                    game.sprinting = s;
                }
                if let Some(w) = *walk_flag {
                    game.walking = w;
                }
                let feet = player_feet(&game, &walk);
                let dx = *target_x - feet.x;
                let dz = *target_z - feet.z;
                let dist = (dx * dx + dz * dz).sqrt();
                if dist <= *tolerance || Instant::now() >= *deadline {
                    game.movement = (0.0, 0.0);
                    finished = true;
                } else {
                    // `game.movement` is in sim horizontal space (+x = Bevy +x,
                    // +y = Bevy -z), so steer directly toward `(target_x, target_z)`.
                    let mx = dx / dist;
                    let my = -dz / dist;
                    let facing = mx.atan2(my);
                    game.facing = facing;
                    game.rig.yaw = -facing;
                    game.movement = (mx, my);
                }
            }
            ActiveTask::Wait {
                until, deadline, ..
            } => {
                if check_wait_condition(*until, &game, loading) || Instant::now() >= *deadline {
                    finished = true;
                }
            }
            ActiveTask::Screenshot { path, deadline, .. } => {
                let ready = std::fs::metadata(path).is_ok_and(|m| m.len() > 0);
                if ready || Instant::now() >= *deadline {
                    finished = true;
                }
            }
        }
    }

    if finished && let Some(task) = bridge.active.take() {
        let feet = player_feet(&game, &walk);
        match task {
            ActiveTask::Move { reply, .. } => {
                if let Some(reply) = reply {
                    let _ = reply.send(json!({
                        "ok": true,
                        "position": [feet.x, feet.y, feet.z],
                    }));
                }
            }
            ActiveTask::WalkTo {
                target_x,
                target_z,
                tolerance,
                reply,
                ..
            } => {
                let dx = target_x - feet.x;
                let dz = target_z - feet.z;
                let dist = (dx * dx + dz * dz).sqrt();
                let _ = reply.send(json!({
                    "ok": true,
                    "arrived": dist <= tolerance,
                    "distance": dist,
                    "position": [feet.x, feet.y, feet.z],
                }));
            }
            ActiveTask::Wait {
                until,
                started,
                reply,
                ..
            } => {
                let matched = check_wait_condition(until, &game, loading);
                let _ = reply.send(json!({
                    "ok": true,
                    "matched": matched,
                    "elapsed_ms": started.elapsed().as_millis() as u64,
                }));
            }
            ActiveTask::Screenshot { path, reply, .. } => {
                let saved = std::fs::metadata(&path).is_ok_and(|m| m.len() > 0);
                let _ = reply.send(json!({
                    "ok": saved,
                    "path": path.display().to_string(),
                    "error": if saved { Value::Null } else { Value::String("screenshot timed out".into()) },
                }));
            }
        }
    }

    // 2. Drain pending requests while no blocking task is active.
    while bridge.active.is_none() {
        let next = bridge
            .rx
            .lock()
            .ok()
            .and_then(|rx| rx.try_recv().ok());
        let Some(req) = next else {
            break;
        };
        let cmd = req
            .payload
            .get("cmd")
            .and_then(Value::as_str)
            .unwrap_or("");
        match cmd {
            "ping" => {
                let _ = req.reply.send(json!({ "ok": true, "pong": true }));
            }
            "state" => {
                let snap = build_state_json(
                    &game,
                    &walk,
                    area.as_deref(),
                    quest_index.as_deref(),
                    loading,
                );
                let _ = req.reply.send(snap);
            }
            "look" => {
                if let Some(yaw) = req.payload.get("yaw").and_then(Value::as_f64) {
                    game.rig.yaw = yaw as f32;
                    game.facing = yaw as f32;
                }
                if let Some(dy) = req.payload.get("delta_yaw").and_then(Value::as_f64) {
                    game.rig.yaw += dy as f32;
                    game.facing = game.rig.yaw;
                }
                if let Some(pitch) = req.payload.get("pitch").and_then(Value::as_f64) {
                    game.rig.pitch = (pitch as f32).clamp(-1.4, 1.4);
                }
                if let Some(dp) = req.payload.get("delta_pitch").and_then(Value::as_f64) {
                    game.rig.pitch = (game.rig.pitch + dp as f32).clamp(-1.4, 1.4);
                }
                let _ = req.reply.send(json!({
                    "ok": true,
                    "yaw": game.rig.yaw,
                    "pitch": game.rig.pitch,
                }));
            }
            "move" => {
                let x = req.payload.get("x").and_then(Value::as_f64).unwrap_or(0.0) as f32;
                let y = req.payload.get("y").and_then(Value::as_f64).unwrap_or(0.0) as f32;
                let duration_ms = req
                    .payload
                    .get("duration_ms")
                    .and_then(Value::as_u64)
                    .unwrap_or(250)
                    .min(10_000);
                let sprint = req.payload.get("sprint").and_then(Value::as_bool);
                let walk_flag = req.payload.get("walk").and_then(Value::as_bool);
                let wait = req
                    .payload
                    .get("wait")
                    .and_then(Value::as_bool)
                    .unwrap_or(true);
                let until = Instant::now() + Duration::from_millis(duration_ms);
                if wait {
                    bridge.active = Some(ActiveTask::Move {
                        x,
                        y,
                        sprint,
                        walk: walk_flag,
                        until,
                        reply: Some(req.reply),
                    });
                } else {
                    bridge.active = Some(ActiveTask::Move {
                        x,
                        y,
                        sprint,
                        walk: walk_flag,
                        until,
                        reply: None,
                    });
                    let _ = req.reply.send(json!({ "ok": true }));
                }
            }
            "walk_to" => {
                let Some(tx) = req.payload.get("x").and_then(Value::as_f64) else {
                    let _ = req
                        .reply
                        .send(json!({ "ok": false, "error": "walk_to requires numeric x and z" }));
                    continue;
                };
                let Some(tz) = req.payload.get("z").and_then(Value::as_f64) else {
                    let _ = req
                        .reply
                        .send(json!({ "ok": false, "error": "walk_to requires numeric x and z" }));
                    continue;
                };
                let tolerance = req
                    .payload
                    .get("tolerance")
                    .and_then(Value::as_f64)
                    .unwrap_or(1.5)
                    .max(0.25) as f32;
                let timeout_ms = req
                    .payload
                    .get("timeout_ms")
                    .and_then(Value::as_u64)
                    .unwrap_or(8_000)
                    .min(25_000);
                let sprint = req.payload.get("sprint").and_then(Value::as_bool);
                let walk_flag = req.payload.get("walk").and_then(Value::as_bool);
                bridge.active = Some(ActiveTask::WalkTo {
                    target_x: tx as f32,
                    target_z: tz as f32,
                    tolerance,
                    sprint,
                    walk: walk_flag,
                    deadline: Instant::now() + Duration::from_millis(timeout_ms),
                    reply: req.reply,
                });
            }
            "press" => {
                let name = req
                    .payload
                    .get("action")
                    .and_then(Value::as_str)
                    .unwrap_or("");
                let slot = req
                    .payload
                    .get("slot")
                    .and_then(Value::as_u64)
                    .and_then(|v| u8::try_from(v).ok());
                if let Some(action) = parse_action(name, slot) {
                    act(
                        &mut game,
                        &Frame {
                            pressed: vec![action],
                            ..default()
                        },
                    );
                    let _ = req.reply.send(json!({ "ok": true }));
                } else {
                    let _ = req.reply.send(json!({
                        "ok": false,
                        "error": format!("unknown action '{name}'"),
                    }));
                }
            }
            "talk_choose" => {
                let choice = req
                    .payload
                    .get("choice")
                    .and_then(Value::as_u64)
                    .unwrap_or(0) as usize;
                let Some(t) = game.talk.as_mut() else {
                    let _ = req
                        .reply
                        .send(json!({ "ok": false, "error": "no active conversation" }));
                    continue;
                };
                if choice == 0 || !t.wheel_visible() {
                    let _ = req.reply.send(json!({
                        "ok": false,
                        "error": "dialog wheel is not visible or choice index is invalid (1-based)",
                    }));
                    continue;
                }
                let picked = t.walk.pick_for(&t.class, t.female, choice - 1);
                if picked {
                    t.walk.skip_silent_routing(&t.class, t.female);
                    t.selected = 0;
                    let _ = req.reply.send(json!({ "ok": true, "choice": choice }));
                } else {
                    let _ = req.reply.send(json!({
                        "ok": false,
                        "error": format!("choice {choice} out of range"),
                    }));
                }
            }
            "talk_skip" => {
                let Some(t) = game.talk.as_mut() else {
                    let _ = req
                        .reply
                        .send(json!({ "ok": false, "error": "no active conversation" }));
                    continue;
                };
                if !t.walk.ended() {
                    if t.walk.is_choice_for(&t.class, t.female) {
                        if let Some(director) = t.director.as_mut() {
                            let _ = director.skip_to_end();
                        }
                        t.stop_voice = true;
                    } else {
                        t.walk.pick_for(&t.class, t.female, 0);
                        t.walk.skip_silent_routing(&t.class, t.female);
                        t.selected = 0;
                    }
                }
                let _ = req.reply.send(json!({ "ok": true, "ended": t.walk.ended() }));
            }
            "talk_close" => {
                game.talk = None;
                let _ = req.reply.send(json!({ "ok": true }));
            }
            "wait" => {
                let until_name = req
                    .payload
                    .get("until")
                    .and_then(Value::as_str)
                    .unwrap_or("");
                let Some(until) = WaitCondition::parse(until_name) else {
                    let _ = req.reply.send(json!({
                        "ok": false,
                        "error": format!("unknown wait condition '{until_name}'"),
                    }));
                    continue;
                };
                let timeout_ms = req
                    .payload
                    .get("timeout_ms")
                    .and_then(Value::as_u64)
                    .unwrap_or(10_000)
                    .min(25_000);
                if check_wait_condition(until, &game, loading) {
                    let _ = req
                        .reply
                        .send(json!({ "ok": true, "matched": true, "elapsed_ms": 0 }));
                } else {
                    let now = Instant::now();
                    bridge.active = Some(ActiveTask::Wait {
                        until,
                        started: now,
                        deadline: now + Duration::from_millis(timeout_ms),
                        reply: req.reply,
                    });
                }
            }
            "screenshot" => {
                let Some(path_str) = req.payload.get("path").and_then(Value::as_str) else {
                    let _ = req
                        .reply
                        .send(json!({ "ok": false, "error": "screenshot requires string path" }));
                    continue;
                };
                let path = PathBuf::from(path_str);
                if let Some(parent) = path.parent()
                    && !parent.as_os_str().is_empty()
                {
                    let _ = std::fs::create_dir_all(parent);
                }
                if Path::new(&path).exists() {
                    let _ = std::fs::remove_file(&path);
                }
                commands
                    .spawn(Screenshot::primary_window())
                    .observe(save_to_disk(path.clone()));
                bridge.active = Some(ActiveTask::Screenshot {
                    path,
                    deadline: Instant::now() + Duration::from_secs(5),
                    reply: req.reply,
                });
            }
            "spawn_enemy" => {
                let query = req
                    .payload
                    .get("record")
                    .or_else(|| req.payload.get("query"))
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .trim();
                let picked = if !query.is_empty() && query.starts_with("npc.") {
                    Some(query.to_string())
                } else if let Some(list) = enemy_list.as_deref() {
                    if query.is_empty() {
                        list.records.first().cloned()
                    } else {
                        let q = query.to_ascii_lowercase();
                        list.records
                            .iter()
                            .find(|r| r.to_ascii_lowercase().contains(&q))
                            .cloned()
                    }
                } else {
                    None
                };
                if let Some(record) = picked {
                    commands.insert_resource(spawner::SpawnRequest(record.clone()));
                    let _ = req.reply.send(json!({ "ok": true, "record": record }));
                } else {
                    let _ = req.reply.send(json!({
                        "ok": false,
                        "error": format!("no matching enemy record for '{query}'"),
                    }));
                }
            }
            "quit" => {
                let _ = req.reply.send(json!({ "ok": true }));
                exit.write(AppExit::Success);
                break;
            }
            other => {
                let _ = req.reply.send(json!({
                    "ok": false,
                    "error": format!("unknown cmd '{other}'"),
                }));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_named_and_slot_actions() {
        assert_eq!(parse_action("interact", None), Some(Action::Interact));
        assert_eq!(parse_action("target_nearest", None), Some(Action::TargetNearest));
        assert_eq!(parse_action("slot_3", None), Some(Action::Slot { bar: 0, slot: 2 }));
        assert_eq!(parse_action("", Some(1)), Some(Action::Slot { bar: 0, slot: 0 }));
        assert_eq!(parse_action("", Some(13)), None);
        assert_eq!(parse_action("nonsense", None), None);
    }

    #[test]
    fn parses_wait_conditions() {
        assert_eq!(WaitCondition::parse("ready"), Some(WaitCondition::Ready));
        assert_eq!(WaitCondition::parse("talk_wheel"), Some(WaitCondition::TalkWheel));
        assert_eq!(WaitCondition::parse("out_of_combat"), Some(WaitCondition::OutOfCombat));
        assert_eq!(WaitCondition::parse("nope"), None);
    }

    #[test]
    fn unix_socket_round_trip_handles_requests() {
        let sock = std::env::temp_dir().join(format!(
            "openhero-control-test-{}.sock",
            std::process::id()
        ));
        let bridge = ControlBridge::bind(sock.clone()).expect("bind socket");
        let client_sock = sock.clone();
        let client = std::thread::spawn(move || {
            let mut stream = UnixStream::connect(&client_sock).expect("connect");
            writeln!(stream, r#"{{"cmd":"ping"}}"#).expect("write");
            stream.flush().expect("flush");
            let mut line = String::new();
            BufReader::new(stream).read_line(&mut line).expect("read");
            line
        });

        let req = bridge
            .rx
            .lock()
            .unwrap()
            .recv_timeout(Duration::from_secs(2))
            .expect("receive request");
        assert_eq!(req.payload["cmd"], "ping");
        req.reply.send(json!({ "ok": true, "pong": true })).unwrap();

        let reply_line = client.join().expect("join client");
        let parsed: Value = serde_json::from_str(reply_line.trim()).expect("parse reply");
        assert_eq!(parsed["ok"], true);
        assert_eq!(parsed["pong"], true);
        drop(bridge);
        assert!(!sock.exists());
    }
}
