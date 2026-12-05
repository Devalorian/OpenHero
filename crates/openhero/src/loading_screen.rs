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

/// The stage the pieces are laid out on.
const STAGE: (f32, f32) = (1600.0, 1200.0);

/// One cut: atlas, its rectangle there (x, y, w, h), and where it goes on
/// the stage (x, y, w, h).
struct Cut {
    atlas: &'static str,
    from: [f32; 4],
    to: [f32; 4],
}

/// The movie's cuts, as its layout gives them (`tor gfx --layout`).
const CUTS: &[Cut] = &[
    // Frame strips along the picture's top and bottom edges.
    Cut { atlas: "bwa_uitexture_58", from: [0.0, 973.0, 800.0, 51.0], to: [-1.0, 227.0, 801.0, 51.0] },
    Cut { atlas: "bwa_uitexture_58", from: [0.0, 973.0, 800.0, 51.0], to: [800.0, 892.0, 800.0, 51.0] },
    // Side borders.
    Cut { atlas: "bwa_uitexture_82", from: [958.0, 671.0, 55.0, 124.0], to: [-16.0, 244.0, 55.0, 680.0] },
    Cut { atlas: "bwa_uitexture_82", from: [958.0, 671.0, 55.0, 124.0], to: [1560.0, 244.0, 55.0, 680.0] },
    // Header.
    Cut { atlas: "bwa_uitexture_42", from: [0.0, 390.0, 587.0, 190.0], to: [501.0, 21.0, 586.0, 190.0] },
    // The divider over the tip panel. (The panel and the bar's trough are
    // nine-slice pieces in the movie; stretched whole they draw as small
    // pills, so the bar is drawn by `dress` instead.)
    Cut { atlas: "bwa_uitexture_2", from: [0.0, 503.0, 440.0, 81.0], to: [417.0, 891.0, 764.0, 81.0] },
];

/// The spinner's ring, turned while the screen is up.
const SPINNER: Cut = Cut { atlas: "bwa_uitexture_40", from: [945.0, 179.0, 77.0, 77.0], to: [1473.0, 1088.0, 77.0, 77.0] };
/// The bar's fill, stretched to the bar's progress.
const BAR_FILL: Cut = Cut { atlas: "bwa_uitexture_63", from: [733.0, 454.0, 262.0, 10.0], to: [454.0, 1156.0, 699.0, 10.0] };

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

fn picture(install: &tor_vfs::Install, path: &str, images: &mut Assets<Image>) -> Option<Handle<Image>> {
    let bytes = install.read(path)?.ok()?;
    let d = fmt_swtor::dds::read(&bytes).ok()?;
    let image = Image::new(
        bevy::render::render_resource::Extent3d { width: d.width, height: d.height, depth_or_array_layers: 1 },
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
) {
    let Some((screen, children)) = screens.iter().next() else { return };
    commands.entity(screen).insert(Dressed);
    let Some(install) = crate::open_or_shared_install(&mut commands, shared_install.as_deref()) else {
        return;
    };
    // The area's picture, matched by its own name and its title.
    let title = children.iter().find_map(|c| titles.get(c).ok()).map(|t| t.0.clone()).unwrap_or_default();
    let screen_name = match choice.as_deref() {
        Some(crate::AreaChoice::Area { id, .. }) => install
            .read(&format!("/resources/world/areas/{id}/area.dat"))
            .and_then(Result::ok)
            .and_then(|dat| fmt_swtor::area::internal_name(&dat))
            .and_then(|own| {
                let table = swtor_world::loading::screen_names(&install);
                swtor_world::loading::screen_for(&table, &[own.as_str(), title.as_str()])
            }),
        _ => None,
    };
    let backdrop = screen_name
        .as_deref()
        .and_then(|n| picture(&install, &swtor_world::loading::picture_path(n), &mut images));
    let nameplate = screen_name
        .as_deref()
        .and_then(|n| picture(&install, &swtor_world::loading::picture_path(&format!("{n}_text")), &mut images));
    if let Some(n) = &screen_name {
        info!("loading screen: {n} (picture {}, nameplate {})", backdrop.is_some(), nameplate.is_some());
    }
    let mut atlases: std::collections::HashMap<&str, Option<Handle<Image>>> = Default::default();
    let mut atlas_for = |name: &'static str, images: &mut Assets<Image>| {
        atlases
            .entry(name)
            .or_insert_with(|| picture(&install, &format!("/resources/gfx/gfx_production/{name}.dds"), images))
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
    commands.entity(screen).insert(BackgroundColor(Color::BLACK)).add_child(stage);
    let mut pieces = Vec::new();
    if let Some(image) = backdrop {
        pieces.push(commands.spawn((place([0.0, 254.0, 1600.0, 692.0]), ImageNode::new(image))).id());
    }
    let cut_node = |cut: &Cut, atlas: Handle<Image>| {
        let [x, y, w, h] = cut.from;
        let mut node = ImageNode::new(atlas);
        node.rect = Some(Rect::new(x, y, x + w, y + h));
        node
    };
    for cut in CUTS {
        let Some(atlas) = atlas_for(cut.atlas, &mut images) else { continue };
        pieces.push(commands.spawn((place(cut.to), cut_node(cut, atlas))).id());
    }
    // The bar: a dark trough with a thin gold edge, the game's fill in it.
    pieces.push(
        commands
            .spawn((
                Node { border: UiRect::all(Val::Px(1.0)), ..place([449.0, 1151.0, 709.0, 18.0]) },
                BackgroundColor(Color::srgba(0.02, 0.04, 0.07, 0.9)),
                BorderColor::all(Color::srgba(0.75, 0.62, 0.32, 0.7)),
            ))
            .id(),
    );
    if let Some(atlas) = atlas_for(BAR_FILL.atlas, &mut images) {
        let mut node = place(BAR_FILL.to);
        node.width = Val::Percent(0.0);
        pieces.push(commands.spawn((node, cut_node(&BAR_FILL, atlas), Progress(std::time::Instant::now()))).id());
    }
    if let Some(atlas) = atlas_for(SPINNER.atlas, &mut images) {
        pieces.push(commands.spawn((place(SPINNER.to), cut_node(&SPINNER, atlas), UiTransform::IDENTITY, Spin)).id());
    }
    if let Some(image) = nameplate {
        // Over the picture's top left, at the nameplate's own size.
        pieces.push(commands.spawn((place([40.0, 280.0, 364.0 * 1.4, 32.0 * 1.4]), ImageNode::new(image))).id());
    }
    // The title (the area's name) in the tip panel.
    pieces.push(
        commands
            .spawn((
                place([440.0, 990.0, 730.0, 140.0]),
                Text::new({
                    // The area's name when the title has one, not an id.
                    let name = title.trim_start_matches("Loading ").trim_end_matches("...");
                    if name.is_empty() || name.starts_with("area ") || name.chars().all(|c| c.is_ascii_digit()) {
                        "Loading...".to_string()
                    } else {
                        name.to_string()
                    }
                }),
                TextFont { font_size: bevy::text::FontSize::Px(26.0), ..default() },
                TextColor(Color::srgb(0.86, 0.80, 0.62)),
                TextLayout::justify(Justify::Center),
            ))
            .id(),
    );
    commands.entity(stage).add_children(&pieces);
}

/// Fills the bar while the screen is drawn (toward 90%: how far a load has
/// come is not reported, and the build itself holds the frame) and turns
/// the spinner.
///
/// `OPENHERO_LOADING_SHOT=<file.png>` saves the screen once, a moment after
/// it is dressed, to check its look without the game window.
pub fn animate(
    mut commands: Commands,
    time: Res<Time>,
    mut bars: Query<(&mut Node, &Progress)>,
    mut spinners: Query<&mut UiTransform, With<Spin>>,
    mut shot_taken: Local<bool>,
) {
    for (mut node, progress) in &mut bars {
        let t = progress.0.elapsed().as_secs_f32();
        if !*shot_taken
            && t > 1.2
            && let Ok(path) = std::env::var("OPENHERO_LOADING_SHOT")
        {
            *shot_taken = true;
            commands
                .spawn(bevy::render::view::screenshot::Screenshot::primary_window())
                .observe(bevy::render::view::screenshot::save_to_disk(path));
        }
        let share = 0.9 * (1.0 - (-t / 1.5).exp());
        node.width = Val::Percent(BAR_FILL.to[2] / STAGE.0 * 100.0 * share);
    }
    for mut spin in &mut spinners {
        spin.rotation = spin.rotation * Rot2::radians(time.delta_secs() * 2.5);
    }
}
