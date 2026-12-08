//! Temporary testing main menu shown on interactive startup.
//!
//! Offers Resume, New Game (faction/class questline selector -> Character
//! Creation -> class story launch), Map Picker, Ruffle Settings
//! (`PreferencesWindow`), and Quit. Skipped automatically when launched with
//! direct-entry flags (`OPENHERO_STORY`, `OPENHERO_AREA`, `OPENHERO_CNV`,
//! `OPENHERO_CREATE`, `OPENHERO_DEMO`, `OPENHERO_CONSOLE`, `OPENHERO_SCRIPT`,
//! `OPENHERO_SHOT_KEYS`, `--area`, `--cnv`, `--create`, `--demo`) or
//! `OPENHERO_MAIN_MENU=0`.

use bevy::app::AppExit;
use bevy::prelude::*;
use flash_hud::Value;

use crate::flash::Overlay;
use crate::{Game, LoadingScreen};

/// Class story queued to launch right after the player saves in Character Creation.
#[derive(Resource, Clone, Copy)]
pub(crate) struct PendingNewGameStory(pub &'static str);

/// Requests opening the existing area/map picker (`viewer::chooser::Picker`).
#[derive(Resource)]
pub(crate) struct OpenPickerRequest;

#[derive(Resource)]
pub(crate) struct MainMenuState {
    pub open: bool,
    pub choosing_story: bool,
    /// True while the player opened Ruffle's `PreferencesWindow` from the main menu.
    pub in_prefs: bool,
    built_story_view: Option<bool>,
}

impl MainMenuState {
    pub fn should_show_at_start() -> bool {
        if std::env::var("OPENHERO_MAIN_MENU")
            .is_ok_and(|v| matches!(v.trim(), "0" | "false" | "off"))
        {
            return false;
        }
        let direct_envs = [
            "OPENHERO_STORY",
            "OPENHERO_AREA",
            "OPENHERO_CNV",
            "OPENHERO_CREATE",
            "OPENHERO_DEMO",
            "OPENHERO_CONSOLE",
            "OPENHERO_SCRIPT",
            "OPENHERO_SHOT_KEYS",
            "OPENHERO_CONTROL_SOCKET",
        ];
        if direct_envs
            .iter()
            .any(|k| viewer::run_env::var(k).is_ok_and(|v| !v.trim().is_empty() && v.trim() != "0"))
        {
            return false;
        }
        let direct_args = ["--area", "--cnv", "--create", "--demo", "--script"];
        if std::env::args().any(|a| direct_args.iter().any(|f| a == *f)) {
            return false;
        }
        true
    }
}

impl Default for MainMenuState {
    fn default() -> Self {
        Self {
            open: Self::should_show_at_start(),
            choosing_story: false,
            in_prefs: false,
            built_story_view: None,
        }
    }
}

#[derive(Component)]
pub(crate) struct MainMenuRoot;

#[derive(Component)]
pub(crate) struct MainMenuPanel;

#[derive(Component, Clone, Copy)]
pub(crate) enum MenuAction {
    Resume,
    NewGame,
    StartStory(&'static str),
    BackToMain,
    MapPicker,
    Settings,
    Quit,
}

const REPUBLIC_CLASSES: &[(&str, &str)] = &[
    ("Jedi Knight", "jedi_knight"),
    ("Jedi Consular", "jedi_wizard"),
    ("Trooper", "trooper"),
    ("Smuggler", "smuggler"),
];

const EMPIRE_CLASSES: &[(&str, &str)] = &[
    ("Sith Warrior", "sith_warrior"),
    ("Sith Inquisitor", "sith_sorcerer"),
    ("Bounty Hunter", "bounty_hunter"),
    ("Imperial Agent", "spy"),
];

pub(crate) fn setup(mut commands: Commands) {
    commands
        .spawn((
            MainMenuRoot,
            Node {
                position_type: PositionType::Absolute,
                left: Val::Px(0.0),
                top: Val::Px(0.0),
                width: Val::Percent(100.0),
                height: Val::Percent(100.0),
                justify_content: JustifyContent::Center,
                align_items: AlignItems::Center,
                ..default()
            },
            BackgroundColor(Color::srgba(0.02, 0.04, 0.08, 0.72)),
            GlobalZIndex(40),
            Visibility::Hidden,
        ))
        .with_children(|root| {
            root.spawn((
                MainMenuPanel,
                Node {
                    flex_direction: FlexDirection::Column,
                    align_items: AlignItems::Center,
                    padding: UiRect::axes(Val::Px(36.0), Val::Px(28.0)),
                    row_gap: Val::Px(12.0),
                    min_width: Val::Px(360.0),
                    border: UiRect::all(Val::Px(1.5)),
                    ..default()
                },
                BackgroundColor(Color::srgba(0.04, 0.08, 0.14, 0.96)),
                BorderColor::all(Color::srgba(0.82, 0.68, 0.28, 0.85)),
            ));
        });
}

fn spawn_button(
    parent: &mut ChildSpawnerCommands,
    label: &str,
    action: MenuAction,
    width: f32,
    border_color: Color,
) {
    parent
        .spawn((
            action,
            Button,
            Node {
                width: Val::Px(width),
                height: Val::Px(40.0),
                justify_content: JustifyContent::Center,
                align_items: AlignItems::Center,
                border: UiRect::all(Val::Px(1.0)),
                ..default()
            },
            BackgroundColor(Color::srgba(0.08, 0.14, 0.22, 0.96)),
            BorderColor::all(border_color),
        ))
        .with_children(|btn| {
            btn.spawn((
                Text::new(label),
                TextFont::from_font_size(16.0),
                TextColor(Color::srgb(0.93, 0.96, 1.0)),
            ));
        });
}

fn rebuild_panel(commands: &mut Commands, panel: Entity, choosing_story: bool) {
    let gold = Color::srgb(0.95, 0.80, 0.35);
    let dim = Color::srgb(0.62, 0.70, 0.80);
    let gold_border = Color::srgba(0.82, 0.68, 0.28, 0.80);
    let rep_border = Color::srgba(0.32, 0.64, 0.96, 0.85);
    let imp_border = Color::srgba(0.92, 0.30, 0.30, 0.85);

    commands.entity(panel).despawn_children();
    commands.entity(panel).with_children(|p| {
        p.spawn((
            Text::new("OPENHERO"),
            TextFont::from_font_size(28.0),
            TextColor(gold),
        ));
        if !choosing_story {
            p.spawn((
                Text::new("TESTING MAIN MENU"),
                TextFont::from_font_size(12.0),
                TextColor(dim),
                Node {
                    margin: UiRect::bottom(Val::Px(10.0)),
                    ..default()
                },
            ));
            spawn_button(p, "Resume", MenuAction::Resume, 260.0, gold_border);
            spawn_button(p, "New Game", MenuAction::NewGame, 260.0, gold_border);
            spawn_button(p, "Map Picker", MenuAction::MapPicker, 260.0, gold_border);
            spawn_button(p, "Settings", MenuAction::Settings, 260.0, gold_border);
            spawn_button(p, "Quit", MenuAction::Quit, 260.0, Color::srgba(0.55, 0.45, 0.45, 0.7));
        } else {
            p.spawn((
                Text::new("CHOOSE A FACTION STORYLINE  (OPENS CHARACTER CREATOR)"),
                TextFont::from_font_size(12.0),
                TextColor(dim),
                Node {
                    margin: UiRect::bottom(Val::Px(8.0)),
                    ..default()
                },
            ));
            p.spawn(Node {
                flex_direction: FlexDirection::Row,
                column_gap: Val::Px(20.0),
                ..default()
            })
            .with_children(|row| {
                row.spawn(Node {
                    flex_direction: FlexDirection::Column,
                    align_items: AlignItems::Center,
                    row_gap: Val::Px(8.0),
                    ..default()
                })
                .with_children(|col| {
                    col.spawn((
                        Text::new("GALACTIC REPUBLIC"),
                        TextFont::from_font_size(14.0),
                        TextColor(Color::srgb(0.45, 0.76, 1.0)),
                    ));
                    for &(label, class) in REPUBLIC_CLASSES {
                        spawn_button(col, label, MenuAction::StartStory(class), 200.0, rep_border);
                    }
                });
                row.spawn(Node {
                    flex_direction: FlexDirection::Column,
                    align_items: AlignItems::Center,
                    row_gap: Val::Px(8.0),
                    ..default()
                })
                .with_children(|col| {
                    col.spawn((
                        Text::new("SITH EMPIRE"),
                        TextFont::from_font_size(14.0),
                        TextColor(Color::srgb(1.0, 0.42, 0.42)),
                    ));
                    for &(label, class) in EMPIRE_CLASSES {
                        spawn_button(col, label, MenuAction::StartStory(class), 200.0, imp_border);
                    }
                });
            });
            p.spawn(Node {
                margin: UiRect::top(Val::Px(8.0)),
                ..default()
            })
            .with_children(|footer| {
                spawn_button(footer, "Back", MenuAction::BackToMain, 180.0, gold_border);
            });
        }
    });
}

#[allow(clippy::too_many_arguments, clippy::type_complexity)]
pub(crate) fn update(
    mut commands: Commands,
    mut state: ResMut<MainMenuState>,
    mut game: ResMut<Game>,
    mut overlay: Option<ResMut<Overlay>>,
    area_materials: Option<Res<viewer::AreaMaterials>>,
    loading: Query<(), With<LoadingScreen>>,
    mut root_q: Query<&mut Visibility, With<MainMenuRoot>>,
    panel_q: Query<Entity, With<MainMenuPanel>>,
    mut buttons: Query<(&Interaction, &MenuAction, &mut BackgroundColor), Changed<Interaction>>,
    mut exit: MessageWriter<AppExit>,
) {
    // If the player opened Ruffle's PreferencesWindow from the main menu, wait
    // until they close it and then return cleanly to the main menu.
    if state.in_prefs && !game.flash_prefs_open {
        state.in_prefs = false;
    }

    let show = state.open && !state.in_prefs && loading.is_empty() && !game.creating;
    if let Ok(mut vis) = root_q.single_mut() {
        let want = if show {
            Visibility::Visible
        } else {
            Visibility::Hidden
        };
        if *vis != want {
            *vis = want;
        }
    }

    if !show {
        return;
    }

    if state.built_story_view != Some(state.choosing_story)
        && let Ok(panel) = panel_q.single()
    {
        state.built_story_view = Some(state.choosing_story);
        rebuild_panel(&mut commands, panel, state.choosing_story);
    }

    for (interaction, action, mut bg) in &mut buttons {
        match *interaction {
            Interaction::Hovered => {
                *bg = BackgroundColor(Color::srgba(0.16, 0.26, 0.40, 0.98));
            }
            Interaction::None => {
                *bg = BackgroundColor(Color::srgba(0.08, 0.14, 0.22, 0.96));
            }
            Interaction::Pressed => {
                *bg = BackgroundColor(Color::srgba(0.22, 0.34, 0.50, 0.98));
                match *action {
                    MenuAction::Resume => {
                        state.open = false;
                        state.choosing_story = false;
                        if area_materials.is_none() {
                            commands.insert_resource(crate::TestAreaRequest);
                        }
                    }
                    MenuAction::NewGame => {
                        state.choosing_story = true;
                    }
                    MenuAction::BackToMain => {
                        state.choosing_story = false;
                    }
                    MenuAction::StartStory(class) => {
                        game.world.quests = sim::quests::Log::default();
                        crate::story::save_quests(&mut game);
                        if let Some(o) = overlay.as_deref_mut() {
                            o.clear_missions_cache();
                        }
                        state.open = false;
                        state.choosing_story = false;
                        if area_materials.is_some() {
                            commands.insert_resource(PendingNewGameStory(class));
                            commands.insert_resource(crate::creator::CreatorRequest);
                        } else {
                            // No area yet: the story starts in this run and
                            // the creator opens once its area is in.
                            crate::story::start_in_process(&mut commands, &mut game, class, None);
                            commands.insert_resource(crate::creator::CreatorRequest);
                        }
                    }
                    MenuAction::MapPicker => {
                        state.open = false;
                        state.choosing_story = false;
                        commands.insert_resource(OpenPickerRequest);
                    }
                    MenuAction::Settings => {
                        if let Some(o) = overlay.as_deref_mut() {
                            state.in_prefs = true;
                            o.prefs_open = true;
                            game.flash_prefs_open = true;
                            o.thread.invoke(
                                "onChangedPreferencesWindowEnabled",
                                vec![Value::Bool(true)],
                            );
                        } else {
                            // Fallback to Bevy's own menu if Flash HUD is disabled.
                            state.open = false;
                            game.menu.open = true;
                        }
                    }
                    MenuAction::Quit => {
                        exit.write(AppExit::Success);
                    }
                }
            }
        }
    }
}
