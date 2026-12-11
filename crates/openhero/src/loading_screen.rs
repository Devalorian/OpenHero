//! The game's own loading screen, rebuilt in Bevy UI from its parts.
//!
//! The interface movie `bwaui_loading_screen` draws on a 1600 x 1200 stage:
//! the area's picture (`swtor_world::loading`) at 1600 x 692 from y 254,
//! frame strips along it, side borders, a header, a tip panel, a progress
//! bar and a spinner, each cut from one of the interface's picture atlases
//! (`tor gfx bwaui_loading_screen --layout` lists every cut). The movie
//! itself is not run: its script needs the game's loading callbacks. The
//! pieces are placed where its layout puts them, scaled with the window.

use bevy::prelude::*;

/// Set on a loading screen once its pictures are in.
#[derive(Component)]
pub struct Dressed;

/// The tip's line pitch in ems: SWTOREuro's ascent, descent and leading
/// (0.993 + 0.25 + 0.243), which Scaleform spaces lines by.
const TIP_LINE_HEIGHT: f32 = 1.486;

/// The stage the pieces are laid out on.
const STAGE: (f32, f32) = (1600.0, 1200.0);

/// One cut: atlas, its rectangle there (x, y, w, h), where it goes on the
/// stage (x, y, w, h), and whether it is mirrored across and down.
struct Cut {
    atlas: &'static str,
    from: [f32; 4],
    to: [f32; 4],
    flip: (bool, bool),
}

/// The movie's frame: one 800-wide strip cut, laid four times, mirrored, to
/// run the picture's full width along its top and its bottom (as the game
/// shows it; the layout lists the cut twice, its mirrors being transforms).
const CUTS: &[Cut] = &[
    // The halves overlap at the middle: the strip's inner end thins out,
    // and laid edge to edge they left a gap the game's frame does not have.
    Cut {
        atlas: "bwa_uitexture_58",
        from: [0.0, 973.0, 800.0, 51.0],
        to: [0.0, 227.0, 820.0, 51.0],
        flip: (false, false),
    },
    Cut {
        atlas: "bwa_uitexture_58",
        from: [0.0, 973.0, 800.0, 51.0],
        to: [780.0, 227.0, 820.0, 51.0],
        flip: (true, false),
    },
    Cut {
        atlas: "bwa_uitexture_58",
        from: [0.0, 973.0, 800.0, 51.0],
        to: [0.0, 922.0, 820.0, 51.0],
        flip: (false, true),
    },
    Cut {
        atlas: "bwa_uitexture_58",
        from: [0.0, 973.0, 800.0, 51.0],
        to: [780.0, 922.0, 820.0, 51.0],
        flip: (true, true),
    },
    // Header.
    Cut {
        atlas: "bwa_uitexture_42",
        from: [0.0, 390.0, 587.0, 190.0],
        to: [501.0, 21.0, 586.0, 190.0],
        flip: (false, false),
    },
];

/// The spinner's ring, turned while the screen is up.
const SPINNER: Cut = Cut {
    atlas: "bwa_uitexture_40",
    from: [945.0, 179.0, 77.0, 77.0],
    to: [1473.0, 1088.0, 77.0, 77.0],
    flip: (false, false),
};
/// The spinner's still layers: its glow behind the ring and the emblem in
/// its middle (the movie's three spinner cuts, only the ring turning).
const SPINNER_GLOW: Cut = Cut {
    atlas: "bwa_uitexture_23",
    from: [868.0, 927.0, 97.0, 97.0],
    to: [1463.0, 1078.0, 97.0, 97.0],
    flip: (false, false),
};
const SPINNER_EMBLEM: Cut = Cut {
    atlas: "bwa_uitexture_3",
    from: [43.0, 177.0, 41.0, 41.0],
    to: [1491.0, 1106.0, 41.0, 41.0],
    flip: (false, false),
};
/// The bar's fill, stretched to the bar's progress.
const BAR_FILL: Cut = Cut {
    atlas: "bwa_uitexture_63",
    from: [733.0, 454.0, 262.0, 10.0],
    to: [453.0, 1167.0, 703.0, 8.0],
    flip: (false, false),
};

/// The spinner's ring.
#[derive(Component)]
pub struct Spin;

/// The progress bar's fill, and when the screen went up.
#[derive(Component)]
pub struct Progress(std::time::Instant);

fn place(to: [f32; 4]) -> Node {
    Node {
        position_type: PositionType::Absolute,
        left: Val::Percent(to[0] / STAGE.0 * 100.0),
        top: Val::Percent(to[1] / STAGE.1 * 100.0),
        width: Val::Percent(to[2] / STAGE.0 * 100.0),
        height: Val::Percent(to[3] / STAGE.1 * 100.0),
        ..default()
    }
}

fn picture(
    install: &tor_vfs::Install,
    path: &str,
    images: &mut Assets<Image>,
) -> Option<Handle<Image>> {
    let bytes = install.read(path)?.ok()?;
    let d = fmt_swtor::dds::read(&bytes).ok()?;
    let image = Image::new(
        bevy::render::render_resource::Extent3d {
            width: d.width,
            height: d.height,
            depth_or_array_layers: 1,
        },
        bevy::render::render_resource::TextureDimension::D2,
        d.rgba,
        bevy::render::render_resource::TextureFormat::Rgba8UnormSrgb,
        bevy::asset::RenderAssetUsages::default(),
    );
    Some(images.add(image))
}

/// Puts the game's pictures into a loading screen the frame after it goes
/// up: the area's own picture and nameplate when the game has them, and
/// the movie's frame around them.
pub fn dress(
    mut commands: Commands,
    screens: Query<(Entity, &Children), (With<crate::LoadingScreen>, Without<Dressed>)>,
    titles: Query<&Text, With<crate::LoadingTitle>>,
    choice: Option<Res<crate::AreaChoice>>,
    shared_install: Option<Res<viewer::SharedInstall>>,
    mut images: ResMut<Assets<Image>>,
    windows: Query<&Window>,
    ui_scale: Res<UiScale>,
) {
    let Some((screen, children)) = screens.iter().next() else {
        return;
    };
    commands.entity(screen).insert(Dressed);
    let Some(install) = crate::open_or_shared_install(&mut commands, shared_install.as_deref())
    else {
        return;
    };
    // The area's picture, matched by its own name and its title.
    let title = children
        .iter()
        .find_map(|c| titles.get(c).ok())
        .map(|t| t.0.clone())
        .unwrap_or_default();
    let screen_name = match choice.as_deref() {
        Some(crate::AreaChoice { id, .. }) => install
            .read(&format!("{}/area.dat", swtor_world::areas::area_folder(id)))
            .and_then(Result::ok)
            .and_then(|dat| fmt_swtor::area::internal_name(&dat))
            .and_then(|own| {
                let table = swtor_world::loading::screen_names(&install);
                swtor_world::loading::screen_for(&table, &[own.as_str(), title.as_str()])
            }),
        _ => None,
    };
    let backdrop = screen_name.as_deref().and_then(|n| {
        picture(
            &install,
            &swtor_world::loading::picture_path(n),
            &mut images,
        )
    });
    let nameplate = screen_name.as_deref().and_then(|n| {
        picture(
            &install,
            &swtor_world::loading::picture_path(&format!("{n}_text")),
            &mut images,
        )
    });
    if let Some(n) = &screen_name {
        info!(
            "loading screen: {n} (picture {}, nameplate {})",
            backdrop.is_some(),
            nameplate.is_some()
        );
    }
    let mut atlases: std::collections::HashMap<&str, Option<Handle<Image>>> = Default::default();
    let mut atlas_for = |name: &'static str, images: &mut Assets<Image>| {
        atlases
            .entry(name)
            .or_insert_with(|| {
                picture(
                    &install,
                    &format!("/resources/gfx/gfx_production/{name}.dds"),
                    images,
                )
            })
            .clone()
    };
    // The old text moves onto the stage, under the picture.
    for child in children.iter() {
        commands.entity(child).insert(Visibility::Hidden);
    }
    let stage = commands
        .spawn(Node {
            // A 4:3 stage as large as the window allows, centred by the
            // screen's own layout.
            width: Val::Vw(100.0),
            max_width: Val::Vh(100.0 * STAGE.0 / STAGE.1),
            aspect_ratio: Some(STAGE.0 / STAGE.1),
            position_type: PositionType::Relative,
            ..default()
        })
        .id();
    commands
        .entity(screen)
        .insert(BackgroundColor(Color::BLACK))
        .add_child(stage);
    // A tip for the panel (`swtor_world::loading::tips`), else the name.
    let tip = swtor_world::loading::random_tip(&install).unwrap_or_else(|| {
        let name = title.trim_start_matches("Loading ").trim_end_matches("...");
        if name.is_empty() || name.starts_with("area ") || name.chars().all(|c| c.is_ascii_digit())
        {
            "Loading...".to_string()
        } else {
            name.to_string()
        }
    });
    let tip_px = windows
        .iter()
        .next()
        .map_or(11.0, |w| tip_size(w, ui_scale.0));
    let mut pieces = Vec::new();
    if let Some(image) = backdrop {
        pieces.push(
            commands
                .spawn((place([0.0, 254.0, 1600.0, 692.0]), ImageNode::new(image)))
                .id(),
        );
    }
    let cut_node = |cut: &Cut, atlas: Handle<Image>| {
        let [x, y, w, h] = cut.from;
        let mut node = ImageNode::new(atlas);
        node.rect = Some(Rect::new(x, y, x + w, y + h));
        node.flip_x = cut.flip.0;
        node.flip_y = cut.flip.1;
        // Fill the box: the default keeps the cut's own shape and centres
        // it, which left gaps in the frame and a bar filling from its middle.
        node.image_mode = bevy::ui::widget::NodeImageMode::Stretch;
        node
    };
    for cut in CUTS {
        let Some(atlas) = atlas_for(cut.atlas, &mut images) else {
            continue;
        };
        pieces.push(commands.spawn((place(cut.to), cut_node(cut, atlas))).id());
    }
    // The tip panel: dark, with a thin teal edge, as the game draws it.
    pieces.push(
        commands
            .spawn((
                Node {
                    border: UiRect::all(Val::Px(1.0)),
                    padding: UiRect::axes(Val::Percent(1.0), Val::Percent(1.2)),
                    border_radius: BorderRadius::all(Val::Px(4.0)),
                    ..place([442.0, 1003.0, 726.0, 129.0])
                },
                BackgroundColor(Color::srgba(0.01, 0.03, 0.05, 0.92)),
                BorderColor::all(Color::srgba(0.16, 0.45, 0.55, 0.8)),
                children![(
                    LoadingTip,
                    Text::new(tip),
                    TextFont {
                        font_size: bevy::text::FontSize::Px(tip_px),
                        ..default()
                    },
                    // The movie's tip: cream (0xFFF8C6), its lines as far
                    // apart as SWTOREuro's own ascent, descent and leading.
                    TextColor(Color::srgb_u8(0xFF, 0xF8, 0xC6)),
                    bevy::text::LineHeight::RelativeToFont(TIP_LINE_HEIGHT),
                )],
            ))
            .id(),
    );
    // The bar's trough, the game's fill in it.
    pieces.push(
        commands
            .spawn((
                Node {
                    border: UiRect::all(Val::Px(1.0)),
                    border_radius: BorderRadius::all(Val::Px(6.0)),
                    ..place([449.0, 1164.0, 711.0, 14.0])
                },
                BackgroundColor(Color::srgba(0.02, 0.05, 0.08, 0.95)),
                BorderColor::all(Color::srgba(0.18, 0.42, 0.55, 0.7)),
            ))
            .id(),
    );
    if let Some(atlas) = atlas_for(BAR_FILL.atlas, &mut images) {
        let mut node = place(BAR_FILL.to);
        node.width = Val::Percent(0.0);
        pieces.push(
            commands
                .spawn((
                    node,
                    cut_node(&BAR_FILL, atlas),
                    Progress(std::time::Instant::now()),
                ))
                .id(),
        );
    }
    if let Some(atlas) = atlas_for(SPINNER_GLOW.atlas, &mut images) {
        pieces.push(
            commands
                .spawn((place(SPINNER_GLOW.to), cut_node(&SPINNER_GLOW, atlas)))
                .id(),
        );
    }
    if let Some(atlas) = atlas_for(SPINNER.atlas, &mut images) {
        pieces.push(
            commands
                .spawn((
                    place(SPINNER.to),
                    cut_node(&SPINNER, atlas),
                    UiTransform::IDENTITY,
                    Spin,
                ))
                .id(),
        );
    }
    if let Some(atlas) = atlas_for(SPINNER_EMBLEM.atlas, &mut images) {
        pieces.push(
            commands
                .spawn((place(SPINNER_EMBLEM.to), cut_node(&SPINNER_EMBLEM, atlas)))
                .id(),
        );
    }
    if let Some(image) = nameplate {
        // Over the picture's top left, at the nameplate's own size.
        pieces.push(
            commands
                .spawn((
                    place([40.0, 280.0, 364.0 * 1.4, 32.0 * 1.4]),
                    ImageNode::new(image),
                ))
                .id(),
        );
    }
    commands.entity(stage).add_children(&pieces);
}

/// The loading tip's text, sized from the window each frame.
#[derive(Component)]
pub struct LoadingTip;

/// The tip's text is small in the game: about a 75th of the stage's
/// height, the stage being the largest 4:3 box the window holds. The
/// interface's own scale (`UiScale`, the window against the 1280x720 the
/// layout is drawn for) multiplies every font size, so it is taken back
/// out: counted twice, the tip came out half as large again at 1080p.
fn tip_size(w: &Window, ui_scale: f32) -> f32 {
    let on_screen = (w.height().min(w.width() * STAGE.1 / STAGE.0) / 75.0).clamp(9.0, 22.0);
    on_screen / ui_scale.max(0.1)
}

/// Fills the bar while the screen is drawn (toward 90%: how far a load has
/// come is not reported, and the build itself holds the frame) and turns
/// the spinner. The tip follows the window's size and the interface scale
/// as they are now, so a resize while loading keeps it right.
pub fn animate(
    time: Res<Time>,
    mut bars: Query<(&mut Node, &Progress)>,
    mut spinners: Query<&mut UiTransform, With<Spin>>,
    windows: Query<&Window>,
    ui_scale: Res<UiScale>,
    mut tips: Query<&mut TextFont, With<LoadingTip>>,
) {
    if let Some(w) = windows.iter().next() {
        let px = tip_size(w, ui_scale.0);
        for mut font in &mut tips {
            let bevy::text::FontSize::Px(now) = font.font_size else {
                continue;
            };
            if (now - px).abs() > 0.01 {
                font.font_size = bevy::text::FontSize::Px(px);
            }
        }
    }
    for (mut node, progress) in &mut bars {
        let t = progress.0.elapsed().as_secs_f32();
        let share = 0.9 * (1.0 - (-t / 1.5).exp());
        node.width = Val::Percent(BAR_FILL.to[2] / STAGE.0 * 100.0 * share);
    }
    for mut spin in &mut spinners {
        spin.rotation *= Rot2::radians(time.delta_secs() * 2.5);
    }
}
