//! `openhero-look`: a window for picking an NPC's look and saving it as a
//! mod for SWTOR Mod Manager.
//!
//! Pick an NPC from the install's own `npp.` records, change whose robe it
//! wears, which material it takes and which accessories hang off it, and
//! write the result as a zip the manager patches in. Every edit lands in a
//! pending set first, so several NPCs can go in one mod, and nothing is
//! written until the mod is saved.
//!
//! The install is the one `tor` uses: `$OPENHERO_GAME_DIR`, else the usual
//! Steam folder. The tool reads the game's archives in place and writes
//! only the zip it was asked to write.
//!
//! ```text
//! cargo run -p looktool
//! ```

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use eframe::egui;
use fmt_swtor::appearance::{Colours, Index};
use swtor_world::catalog::PrototypeCatalog;
use swtor_world::materials::Library;
use tor_vfs::Install;

use looktool::gl::Preview;
use looktool::manager;
use looktool::modpkg::{Mod, Node, zip_file_name};
use looktool::npcs::{self, Npc};
use looktool::record::{self, Edit, Hues, Slot};

/// Picks the display the window runs on. Its 3D panel has drawn wrong under
/// native Wayland on this machine: pieces of the figure missing and the
/// figure smearing as it turned, while the same build under XWayland drew
/// them. Until that is understood the window asks for XWayland whenever one
/// is available, and `OPENHERO_LOOK_WAYLAND=1` keeps native Wayland for
/// looking into it.
fn choose_display() {
    let keep_wayland = std::env::var_os("OPENHERO_LOOK_WAYLAND").is_some_and(|value| {
        !matches!(
            value.to_string_lossy().trim().to_ascii_lowercase().as_str(),
            "0" | "off" | "false" | "no"
        )
    });
    if keep_wayland || std::env::var_os("DISPLAY").is_none() {
        return;
    }
    // Safety: nothing has started yet, so no other thread reads the
    // environment while it changes.
    unsafe { std::env::remove_var("WAYLAND_DISPLAY") };
}

fn main() -> Result<(), eframe::Error> {
    choose_display();
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1200.0, 800.0])
            .with_title("OpenHero look tool"),
        ..Default::default()
    };
    eframe::run_native(
        "OpenHero look tool",
        options,
        Box::new(|cc| Ok(Box::new(Tool::new(cc)))),
    )
}

/// The whole tool's state: the install, the NPC list, the NPC being edited
/// and the changes waiting to be saved.
struct Tool {
    dir: String,
    install: Option<Arc<Install>>,
    /// Background worker reading the install's buckets for the NPC list.
    walking: Option<std::sync::mpsc::Receiver<WalkMsg>>,
    npcs: Vec<Npc>,
    /// Precomputed lowercased NPC names matching `npcs` 1:1.
    npc_lower: Vec<String>,
    filter: String,
    /// Cached filter result for `npc_panel`, refreshed only when `filter` or `npcs` changes.
    filtered_key: Option<String>,
    filtered_npcs: Vec<usize>,
    selected: Option<usize>,
    detail: Option<Detail>,
    /// Each slot's model list, read from the install once and kept behind `Arc`.
    indexes: HashMap<String, Option<Arc<Index>>>,
    /// Cached colour tables (`skincolor`, `garmenthue`), parsed once per install.
    colours: HashMap<&'static str, Option<Colours>>,
    /// The picker's small pictures, by the hash of the files each is drawn
    /// from, uploaded once each and kept for the run.
    thumbs: HashMap<String, Option<egui::TextureHandle>>,
    /// The sweep that draws a picture for every model in the install, while
    /// the window stays usable.
    pictures: Option<Pictures>,
    /// The window's own 3D view of the look being edited.
    preview: Preview,
    /// How many frames have been drawn since the window opened, and whether
    /// the one screenshot has been asked for yet. Both serve
    /// `OPENHERO_SHOT`, which asks the window for its own frame once it has
    /// settled: the same pixels a compositor screenshot would hold.
    shot_frames: u32,
    shot_asked: bool,
    /// The materials and textures already decoded, so a look drawn again
    /// does not decode them again.
    library: Library,
    /// The install's records, for resolving a record's own appearance.
    catalog: Option<PrototypeCatalog>,
    /// A frame is owed to the preview: it draws after the window does.
    needs_repaint: bool,
    /// Every NPC whose look has changed, by name.
    pending: BTreeMap<String, Vec<u8>>,
    status: String,
    save_open: bool,
    save_name: String,
    save_dir: String,
    /// The folder whose zips are listed in the save window, so the listing
    /// is read again only when the folder changes.
    mods_dir: String,
    mods_listed: Vec<String>,
    written: Vec<String>,
}

enum WalkMsg {
    Progress(usize),
    Done(Vec<Npc>, Vec<String>),
}

enum PictureMsg {
    Total(usize),
    OneDone,
}

/// A sweep drawing a picture for every model in the install.
struct Pictures {
    rx: std::sync::mpsc::Receiver<PictureMsg>,
    total: usize,
    done: usize,
    finished: bool,
}

/// The NPC in front of the player: its record, its bytes now, and its
/// slots as they read.
struct Detail {
    npc: Npc,
    /// The body type the look is built for (`bmn`, `bfa`, …). A model's
    /// path carries it as `[bt]`, so nothing can be read without it.
    body: String,
    /// The look the record came with, so it can be put back.
    original: Vec<u8>,
    payload: Vec<u8>,
    rows: Vec<Row>,
    picker: Option<Picker>,
}

/// One row of the slot table.
#[derive(Clone)]
struct Row {
    slot: Slot,
    mesh: String,
    material: String,
    attachments: String,
}

/// The slot being changed, held as a form so a whole edit is applied once.
struct Picker {
    slot: u8,
    model: u32,
    material: Option<u32>,
    attachments: Vec<u32>,
    hues: Hues,
    filter: String,
    filtered_key: Option<String>,
    filtered_entries: Vec<usize>,
}

/// One thumbnail to draw: its cache key, the mesh, the material if any, and
/// the record's material overrides by slot.
type PictureJob = (String, String, Option<String>, Vec<(i32, String)>);

impl Tool {
    fn new(cc: &eframe::CreationContext<'_>) -> Self {
        let mut tool = Self {
            dir: Install::find()
                .map(|path| path.display().to_string())
                .unwrap_or_default(),
            install: None,
            walking: None,
            npcs: vec![],
            npc_lower: vec![],
            filter: String::new(),
            filtered_key: None,
            filtered_npcs: vec![],
            selected: None,
            detail: None,
            indexes: HashMap::new(),
            colours: HashMap::new(),
            thumbs: HashMap::new(),
            pictures: None,
            preview: Preview::new(),
            library: Library::default(),
            catalog: None,
            needs_repaint: false,
            shot_frames: 0,
            shot_asked: false,
            pending: BTreeMap::new(),
            status: String::new(),
            save_open: false,
            save_name: "NPC Look".into(),
            // The folder the last save went to, else the manager's own.
            save_dir: looktool::settings::folder()
                .filter(|folder| Path::new(folder).is_dir())
                .or_else(|| manager::folder().map(|path| path.display().to_string()))
                .unwrap_or_else(|| std::env::var("HOME").unwrap_or_default()),
            mods_dir: String::new(),
            mods_listed: vec![],
            written: vec![],
        };
        if tool.dir.is_empty() {
            tool.status =
                "No install found. Set OPENHERO_GAME_DIR or type the folder above.".into();
        } else {
            tool.open_install(&cc.egui_ctx);
        }
        tool
    }

    /// Opens the install the folder names and starts reading its NPC list.
    fn open_install(&mut self, ctx: &egui::Context) {
        let root = if self.dir.trim().is_empty() {
            Install::find()
        } else {
            Some(PathBuf::from(self.dir.trim()))
        };
        let Some(root) = root else {
            self.status =
                "No install found. Set OPENHERO_GAME_DIR or type the folder above.".into();
            return;
        };
        self.dir = root.display().to_string();
        match Install::open(&root) {
            Ok(install) => {
                let install = Arc::new(install);
                // The records, read once: a look's own appearance comes
                // from them rather than from the tool's copy of its slots.
                self.catalog = Some(PrototypeCatalog::new(&install));
                self.indexes.clear();
                self.colours.clear();
                self.install = Some(install);
                self.start_walk(ctx);
                self.start_pictures();
            }
            Err(e) => self.status = format!("{}: {e}", root.display()),
        }
    }

    /// Starts drawing a picture for every model in the install that has none
    /// yet, on background threads sharing the opened `Arc<Install>`, and keeps
    /// them for the next launch.
    fn start_pictures(&mut self) {
        let Some(install) = self.install.as_ref().map(Arc::clone) else {
            return;
        };
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let mut work: Vec<PictureJob> = Vec::new();
            let mut seen = std::collections::HashSet::new();
            for slot in record::SLOT_NAMES {
                let Some(index) = npcs::slot_index(&install, slot) else {
                    continue;
                };
                for entry in &index.entries {
                    for body in ["bmn", "bfn"] {
                        let fill =
                            |path: String| fmt_swtor::appearance::for_body_type(&path, body);
                        let Some(mesh) = index.mesh(entry.model) else {
                            continue;
                        };
                        let mesh = fill(mesh);
                        let material = index.material(entry.model, None).map(fill);
                        let overrides: Vec<(i32, String)> = index
                            .overrides(entry.model)
                            .into_iter()
                            .map(|(at, path)| (at, fill(path)))
                            .collect();
                        let key =
                            looktool::thumbcache::key(&mesh, material.as_deref(), &overrides);
                        if looktool::thumbcache::has(&key) || !seen.insert(key.clone()) {
                            continue;
                        }
                        work.push((key, mesh, material, overrides));
                    }
                }
            }
            let total = work.len();
            if total == 0 || tx.send(PictureMsg::Total(total)).is_err() {
                return;
            }
            let threads = std::thread::available_parallelism()
                .map(|count| count.get())
                .unwrap_or(2)
                .clamp(1, 2)
                .min(total);
            let mut queues: Vec<Vec<PictureJob>> = (0..threads).map(|_| Vec::new()).collect();
            for (index, item) in work.into_iter().enumerate() {
                queues[index % threads].push(item);
            }
            for queue in queues {
                if queue.is_empty() {
                    continue;
                }
                let tx = tx.clone();
                let install = Arc::clone(&install);
                std::thread::spawn(move || {
                    let mut library = Library::default();
                    for (key, mesh, material, overrides) in queue {
                        let image = looktool::thumbs::image_at(
                            &install,
                            &mesh,
                            material.as_deref(),
                            &overrides,
                            &mut library,
                            looktool::thumbs::CAP,
                        );
                        if let Some(image) = &image {
                            looktool::thumbcache::write(&key, image);
                        }
                        if tx.send(PictureMsg::OneDone).is_err() {
                            break;
                        }
                    }
                });
            }
        });
        self.pictures = Some(Pictures {
            rx,
            total: 0,
            done: 0,
            finished: false,
        });
    }

    /// Counts the pictures the sweep has drawn since the last frame.
    fn poll_pictures(&mut self, ui: &mut egui::Ui) {
        let Some(mut pictures) = self.pictures.take() else {
            return;
        };
        let mut got = 0;
        while got < 256 {
            match pictures.rx.try_recv() {
                Ok(PictureMsg::Total(total)) => {
                    pictures.total = total;
                    got += 1;
                }
                Ok(PictureMsg::OneDone) => {
                    pictures.done += 1;
                    got += 1;
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => break,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    pictures.finished = true;
                    break;
                }
            }
        }
        if pictures.finished && pictures.total == 0 {
            return;
        }
        if pictures.finished || (pictures.total > 0 && pictures.done >= pictures.total) {
            pictures.finished = true;
            pictures.done = pictures.total;
        }
        if !pictures.finished {
            ui.ctx().request_repaint();
        }
        self.pictures = Some(pictures);
    }

    /// The line that shows the sweep's progress.
    fn pictures_bar(&self, ui: &mut egui::Ui) {
        let Some(pictures) = &self.pictures else {
            return;
        };
        if pictures.total == 0 {
            return;
        }
        ui.horizontal(|ui| {
            let total = pictures.total.max(1);
            let progress = pictures.done as f32 / total as f32;
            let text = if pictures.finished {
                format!("{} pictures ready", pictures.total)
            } else {
                format!("drawing pictures: {} of {}", pictures.done, pictures.total)
            };
            ui.add(
                egui::ProgressBar::new(progress)
                    .desired_width(260.0)
                    .text(text),
            );
            if pictures.finished {
                ui.label("(kept for the next launch)");
            } else {
                ui.spinner();
            }
        });
    }

    /// Starts reading every bucket for the NPC list on a background thread.
    fn start_walk(&mut self, ctx: &egui::Context) {
        self.npcs.clear();
        self.npc_lower.clear();
        self.filtered_key = None;
        self.filtered_npcs.clear();
        self.selected = None;
        self.detail = None;
        let Some(install) = self.install.as_ref().map(Arc::clone) else {
            self.walking = None;
            return;
        };
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let mut found = Vec::new();
            for number in 0..looktool::npcs::BUCKETS {
                found.extend(looktool::npcs::bucket(&install, number));
                if (number + 1) % 32 == 0
                    && tx.send(WalkMsg::Progress(number + 1)).is_err()
                {
                    return;
                }
            }
            let list = looktool::npcs::finish(found);
            let lower = list.iter().map(|n| n.name.to_ascii_lowercase()).collect();
            let _ = tx.send(WalkMsg::Done(list, lower));
        });
        self.walking = Some(rx);
        self.status = "Reading the install's buckets…".into();
        ctx.request_repaint();
    }

    /// Polls the background bucket walk without blocking the UI thread.
    fn poll_walk(&mut self, ui: &mut egui::Ui) {
        let Some(rx) = self.walking.take() else {
            return;
        };
        let mut latest_progress = None;
        let mut done = None;
        let mut disconnected = false;
        loop {
            match rx.try_recv() {
                Ok(WalkMsg::Progress(n)) => latest_progress = Some(n),
                Ok(WalkMsg::Done(list, lower)) => {
                    done = Some((list, lower));
                    break;
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => break,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    disconnected = true;
                    break;
                }
            }
        }
        if let Some((list, lower)) = done {
            self.status = if list.is_empty() {
                "No NPC records were found in the install. If the game is patching, try again."
                    .to_string()
            } else {
                format!("{} NPCs in the install", list.len())
            };
            self.npcs = list;
            self.npc_lower = lower;
            self.filtered_key = None;
            return;
        }
        if let Some(n) = latest_progress {
            self.status = format!(
                "Reading the install's buckets… {} of {}",
                n,
                looktool::npcs::BUCKETS
            );
        }
        if !disconnected {
            self.walking = Some(rx);
            ui.ctx().request_repaint();
        }
    }

    /// Opens one NPC's record and reads its slots.
    fn open_npc(&mut self, index: usize) {
        let Tool {
            install,
            npcs,
            indexes,
            detail,
            selected,
            status,
            ..
        } = self;
        let Some(install) = install.as_ref() else {
            return;
        };
        let npc = npcs[index].clone();
        let payload = match npc.payload(install) {
            Ok(payload) => payload,
            Err(e) => {
                *status = format!("{}: {e}", npc.name);
                return;
            }
        };
        for slot in record::slots(&payload) {
            let name = record::slot_name(slot.number);
            if !indexes.contains_key(&name) {
                indexes.insert(name.clone(), npcs::slot_index(install, &name).map(Arc::new));
            }
        }
        let rows = rows(&payload, indexes);
        *detail = Some(Detail {
            npc,
            body: String::new(),
            original: payload.clone(),
            payload,
            rows,
            picker: None,
        });
        *selected = Some(index);
        status.clear();
        self.refresh_preview();
    }

    /// Puts the NPC's own look back.
    fn reset_npc(&mut self) {
        let Tool {
            detail,
            indexes,
            pending,
            status,
            ..
        } = self;
        let Some(detail) = detail.as_mut() else {
            return;
        };
        detail.payload = detail.original.clone();
        detail.rows = rows(&detail.payload, indexes);
        detail.picker = None;
        pending.remove(&detail.npc.name);
        *status = format!("{}: back to its own look", detail.npc.name);
        self.refresh_preview();
    }

    /// Draws the look in the preview: its record's own appearance, with
    /// every slot the tool reads taken from the bytes on screen, so an edit
    /// shows as it is applied. A record the install cannot resolve leaves
    /// the preview as it was and says why.
    fn refresh_preview(&mut self) {
        let Some(detail) = self.detail.as_ref() else {
            return;
        };
        let name = detail.npc.name.clone();
        let payload = detail.payload.clone();
        let Some(install) = self.install.as_ref() else {
            return;
        };
        let Some(catalog) = self.catalog.as_ref() else {
            return;
        };
        let appearance =
            match swtor_world::appearance::appearance_for_record(install, catalog, &name) {
                Ok(appearance) => with_edits(appearance, &payload),
                Err(e) => {
                    self.status = format!("{name}: no preview: {e}");
                    return;
                }
            };
        let outfit = looktool::scene::outfit(&appearance, &self.indexes);
        // Cache `skincolor` and `garmenthue` colour tables per install so
        // selecting or editing an NPC never re-parses their XMLs.
        if !self.colours.contains_key("skincolor") {
            let table = npcs::colours(install, "skincolor");
            self.colours.insert("skincolor", table);
        }
        if !self.colours.contains_key("garmenthue") {
            let table = npcs::colours(install, "garmenthue");
            self.colours.insert("garmenthue", table);
        }
        let skin = record::slots(&payload)
            .iter()
            .find(|slot| record::slot_name(slot.number) == "skincolor")
            .and_then(|slot| {
                self.colours
                    .get("skincolor")
                    .and_then(|t| t.as_ref())
                    .and_then(|table| table.get(slot.model))
            });
        let mut dyes: HashMap<String, swtor_world::materials::Dye> = HashMap::new();
        if let Some(table) = self.colours.get("garmenthue").and_then(|t| t.as_ref()) {
            for slot in record::slots(&payload) {
                let colour = |id: Option<&u32>| id.and_then(|id| table.get(*id));
                let primary = colour(slot.hues.first());
                let secondary = colour(slot.hues.get(1)).or(primary);
                if let (Some(primary), Some(secondary)) = (primary, secondary) {
                    // The game's own numbers for each hue, when the install
                    // has the hue's file.
                    let numbers = |id: Option<&u32>| {
                        id.and_then(|id| swtor_world::appearance::dye_palette(install, table, *id))
                    };
                    let first = numbers(slot.hues.first());
                    let second = if slot.hues.len() > 1 {
                        numbers(slot.hues.get(1))
                    } else {
                        first
                    };
                    let palettes = first.zip(second).map(|(a, b)| [a, b]);
                    dyes.insert(
                        record::slot_name(slot.number),
                        swtor_world::materials::Dye(primary, secondary, palettes),
                    );
                }
            }
        }
        let dye_of = |slot: &str| dyes.get(slot).copied();
        let scene =
            looktool::scene::build_with_skin(install, &outfit, &mut self.library, skin, &dye_of);
        if let Some(detail) = self.detail.as_mut() {
            detail.body = appearance.body_type.clone();
        }
        if !scene.notes.is_empty() {
            self.status = format!("{name}: {}", scene.notes.join("; "));
        }
        self.preview.set_scene(scene);
        self.needs_repaint = true;
    }
}

/// A record's appearance with every slot the tool reads replaced by the one
/// the payload holds now. Slots it does not understand are left as the
/// record has them, and a slot the record lacks is added.
fn with_edits(
    mut appearance: fmt_swtor::appearance::Appearance,
    payload: &[u8],
) -> fmt_swtor::appearance::Appearance {
    for slot in record::slots(payload) {
        if slot.extra {
            continue;
        }
        let name = record::slot_name(slot.number);
        let edited = fmt_swtor::appearance::Slot {
            slot: name.clone(),
            model: slot.model,
            material: slot.material,
            attachments: slot.attachments.clone(),
            hues: slot.hues.clone(),
        };
        match appearance
            .slots
            .iter_mut()
            .find(|existing| existing.slot == name)
        {
            Some(existing) => *existing = edited,
            None => appearance.slots.push(edited),
        }
    }
    appearance
}

/// What is drawn each frame: the two panels, the picker and the save window.
/// The window hands the whole screen in as one `Ui`; the panels take their
/// share of it in the order they are added.
impl eframe::App for Tool {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.poll_walk(ui);
        self.poll_pictures(ui);
        self.open_named_npc();
        if self.needs_repaint {
            self.needs_repaint = false;
            ui.ctx().request_repaint();
        }
        self.top_bar(ui);
        self.npc_panel(ui);
        self.preview_panel(ui);
        self.slot_panel(ui);
        self.picker_window(ui);
        self.save_window(ui);
        self.shoot(ui);
    }
}

impl Tool {
    /// `OPENHERO_SHOT=<file.ppm>` saves the window's own frame as a PPM once
    /// the look has been drawn, which is the pixels a screenshot of the
    /// window would hold.
    fn shoot(&mut self, ui: &mut egui::Ui) {
        let Some(path) = std::env::var_os("OPENHERO_SHOT") else {
            return;
        };
        ui.ctx().request_repaint();
        self.shot_frames += 1;
        // A shot is of a look, so it waits until one is drawn rather than
        // for a fixed frame: the window can be up before the NPC list and
        // its first look are read.
        if self.shot_frames < 120 || self.shot_asked || self.detail.is_none() {
            return;
        }
        self.shot_asked = true;
        let path = std::path::PathBuf::from(path);
        ui.ctx()
            .request_screenshot(move |image: std::sync::Arc<egui::ColorImage>| {
                let [width, height] = image.size;
                let mut bytes = format!("P6\n{width} {height}\n255\n").into_bytes();
                for pixel in &image.pixels {
                    let [red, green, blue, _] = pixel.to_array();
                    bytes.extend_from_slice(&[red, green, blue]);
                }
                match std::fs::write(&path, &bytes) {
                    Ok(()) => eprintln!("shot: {} ({width}x{height})", path.display()),
                    Err(e) => eprintln!("shot: {}: {e}", path.display()),
                }
            });
    }

    /// `OPENHERO_NPC=<npp.…>` opens that record as the window starts, which
    /// is how a look can be looked at without clicking through the list.
    fn open_named_npc(&mut self) {
        // The list is sorted once its last bucket is read, so a name found
        // in a part-read list would be opened from an index that names a
        // different NPC a moment later. Wait for the whole list.
        if self.detail.is_some() || self.walking.is_some() {
            return;
        }
        let Ok(name) = std::env::var("OPENHERO_NPC") else {
            return;
        };
        let Some(index) = self.npcs.iter().position(|npc| npc.name == name) else {
            return;
        };
        self.open_npc(index);
    }

    fn top_bar(&mut self, ui: &mut egui::Ui) {
        let mut reopen = false;
        let mut reload = false;
        egui::Panel::top("top").show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.heading("OpenHero look tool");
                ui.separator();
                ui.label("Install");
                ui.add(egui::TextEdit::singleline(&mut self.dir).desired_width(560.0));
                reopen = ui.button("Open").clicked();
                reload = ui
                    .add_enabled(!self.dir.is_empty(), egui::Button::new("Read NPCs"))
                    .clicked();
            });
            ui.horizontal(|ui| {
                let ready = self.pending.len();
                ui.label(format!(
                    "{ready} NPC{} ready to save",
                    if ready == 1 { "" } else { "s" }
                ));
                if ui
                    .add_enabled(ready > 0, egui::Button::new("Save mod…"))
                    .clicked()
                {
                    self.save_open = true;
                }
                if ui
                    .add_enabled(ready > 0, egui::Button::new("Drop them"))
                    .clicked()
                {
                    self.pending.clear();
                }
                if self.walking.is_some() {
                    ui.spinner();
                }
                if !self.status.is_empty() {
                    ui.separator();
                    ui.label(self.status.as_str());
                }
            });
            self.pictures_bar(ui);
        });
        if reopen {
            self.open_install(ui.ctx());
        } else if reload && self.install.is_some() {
            let ctx = ui.ctx().clone();
            self.start_walk(&ctx);
        }
    }

    fn npc_panel(&mut self, ui: &mut egui::Ui) {
        egui::Panel::left("npcs")
            .resizable(true)
            .default_size(360.0)
            .show(ui, |ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut self.filter).hint_text("Find an NPC by name"),
                );
                let filter = self.filter.trim().to_ascii_lowercase();
                if self.filtered_key.as_deref() != Some(filter.as_str()) {
                    self.filtered_npcs.clear();
                    if filter.is_empty() {
                        self.filtered_npcs.extend(0..self.npcs.len());
                    } else {
                        for (index, lower) in self.npc_lower.iter().enumerate() {
                            if lower.contains(&filter) {
                                self.filtered_npcs.push(index);
                            }
                        }
                    }
                    self.filtered_key = Some(filter);
                }
                ui.label(format!(
                    "{} of {} NPCs",
                    self.filtered_npcs.len(),
                    self.npcs.len()
                ));
                ui.separator();
                let mut open = None;
                let row_height = ui.text_style_height(&egui::TextStyle::Body) + 4.0;
                egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show_rows(ui, row_height, self.filtered_npcs.len(), |ui, row_range| {
                        for &index in &self.filtered_npcs[row_range] {
                            let name = &self.npcs[index].name;
                            let changed = self.pending.contains_key(name);
                            let response = if changed {
                                ui.selectable_label(
                                    self.selected == Some(index),
                                    format!("✎ {name}"),
                                )
                            } else {
                                ui.selectable_label(self.selected == Some(index), name.as_str())
                            };
                            if response.clicked() {
                                open = Some(index);
                            }
                        }
                    });
                if let Some(index) = open {
                    self.open_npc(index);
                }
            });
    }

    /// The window's own view of the look: the NPC's parts drawn in 3D, with
    /// the mouse to turn and zoom them.
    fn preview_panel(&mut self, ui: &mut egui::Ui) {
        egui::Panel::right("preview")
            .resizable(true)
            .default_size(400.0)
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.heading("The look");
                    if ui.button("Reset view").clicked() {
                        self.preview.reset_view();
                    }
                });
                if let Some(error) = self.preview.error() {
                    ui.colored_label(ui.visuals().error_fg_color, error);
                    return;
                }
                let size = egui::vec2(
                    ui.available_width(),
                    (ui.available_height() - 24.0).max(160.0),
                );
                let response = looktool::gl::show(ui, &self.preview, size);
                if response.hovered() || response.dragged() {
                    ui.ctx().request_repaint();
                }
                ui.small("Drag to turn the look, scroll to move in and out.");
            });
    }

    fn slot_panel(&mut self, ui: &mut egui::Ui) {
        let mut reset = false;
        egui::CentralPanel::default().show(ui, |ui| {
            let Tool {
                detail,
                pending,
                save_open,
                ..
            } = self;
            let Some(detail) = detail.as_mut() else {
                ui.label("Pick an NPC on the left to see the parts it wears.");
                return;
            };
            ui.horizontal(|ui| {
                ui.heading(detail.npc.name.as_str());
                if pending.contains_key(&detail.npc.name) {
                    ui.label("(changed)");
                }
                reset = ui.button("Reset").clicked();
                if ui.button("Save mod…").clicked() {
                    *save_open = true;
                }
            });
            ui.label(
                "Each row is one slot of the record's look. Change a slot to restyle it; \
                 the change is held until the mod is saved.",
            );
            ui.separator();
            let mut pick = None;
            egui::ScrollArea::vertical().show(ui, |ui| {
                egui::Grid::new("slots")
                    .num_columns(7)
                    .striped(true)
                    .show(ui, |ui| {
                        for heading in [
                            "slot",
                            "model",
                            "mesh in the install",
                            "material",
                            "accessories",
                            "colours",
                            "",
                        ] {
                            ui.strong(heading);
                        }
                        ui.end_row();
                        for (index, row) in detail.rows.iter().enumerate() {
                            ui.label(record::slot_name(row.slot.number));
                            ui.monospace(row.slot.model.to_string());
                            ui.label(&row.mesh);
                            ui.label(&row.material);
                            ui.label(&row.attachments);
                            let colours: Vec<String> =
                                row.slot.hues.iter().map(u32::to_string).collect();
                            ui.label(colours.join(", "));
                            if ui
                                .add_enabled(!row.slot.extra, egui::Button::new("Change…"))
                                .clicked()
                            {
                                pick = Some(index);
                            }
                            ui.end_row();
                        }
                    });
                if detail.rows.is_empty() {
                    ui.label(
                        "This record holds no slot this tool reads. Its look may come from \
                         a creature model, which is one mesh rather than parts.",
                    );
                }
            });
            if let Some(index) = pick {
                let row = &detail.rows[index];
                detail.picker = Some(Picker {
                    slot: row.slot.number,
                    model: row.slot.model,
                    material: row.slot.material,
                    attachments: row.slot.attachments.clone(),
                    hues: Hues::Keep,
                    filter: String::new(),
                    filtered_key: None,
                    filtered_entries: Vec::new(),
                });
            }
        });
        if reset {
            self.reset_npc();
        }
    }

    fn picker_window(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        let Tool {
            detail,
            indexes,
            pending,
            status,
            install,
            library,
            thumbs,
            ..
        } = self;
        let Some(detail) = detail.as_mut() else {
            return;
        };
        let Some(mut picker) = detail.picker.take() else {
            return;
        };
        let slot_name = record::slot_name(picker.slot);
        let index = indexes.get(&slot_name).and_then(|index| index.as_ref().map(Arc::clone));
        let mut open = true;
        let mut apply = false;
        let mut cancel = false;
        egui::Window::new(format!("Change the {slot_name} slot"))
            .open(&mut open)
            .collapsible(false)
            .default_width(640.0)
            .show(&ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label("Model id");
                    ui.add(egui::DragValue::new(&mut picker.model).range(0..=16_777_215));
                    match index.as_ref().and_then(|index| index.mesh(picker.model)) {
                        Some(mesh) => {
                            ui.label(short(&mesh));
                        }
                        None => {
                            ui.label("not in this slot's model list");
                        }
                    }
                });
                if let Some(entry) = index.as_ref().and_then(|index| index.entry(picker.model)) {
                    ui.horizontal(|ui| {
                        ui.label("Material");
                        egui::ComboBox::from_id_salt("material")
                            .selected_text(match picker.material {
                                Some(id) => id.to_string(),
                                None => "none".into(),
                            })
                            .show_ui(ui, |ui| {
                                ui.selectable_value(&mut picker.material, None, "none");
                                for (id, file) in &entry.materials {
                                    ui.selectable_value(
                                        &mut picker.material,
                                        Some(*id),
                                        format!("{id}  {}", short(file)),
                                    );
                                }
                            });
                    });
                }
                ui.separator();
                ui.label("Accessories: pieces of the same design that hang off this slot.");
                let mut remove = None;
                ui.horizontal_wrapped(|ui| {
                    for (at, id) in picker.attachments.iter().enumerate() {
                        let name = index
                            .as_ref()
                            .and_then(|index| index.extra(*id))
                            .map(|mesh| short(&mesh))
                            .unwrap_or_default();
                        if ui.button(format!("{id} {name} ✕")).clicked() {
                            remove = Some(at);
                        }
                    }
                });
                if let Some(at) = remove {
                    picker.attachments.remove(at);
                }
                ui.horizontal(|ui| {
                    ui.label("Colours");
                    if ui
                        .selectable_label(matches!(picker.hues, Hues::Keep), "the NPC's own")
                        .clicked()
                    {
                        picker.hues = Hues::Keep;
                    }
                    if ui
                        .selectable_label(matches!(picker.hues, Hues::Clear), "none")
                        .clicked()
                    {
                        picker.hues = Hues::Clear;
                    }
                });
                let (mut primary, mut secondary) = match picker.hues {
                    Hues::Set(primary, secondary) => (primary, secondary),
                    _ => (0, 0),
                };
                let mut tinted = false;
                ui.horizontal(|ui| {
                    ui.label("primary");
                    tinted |= ui
                        .add(egui::DragValue::new(&mut primary).range(0..=16_777_215))
                        .changed();
                    ui.label("secondary");
                    tinted |= ui
                        .add(egui::DragValue::new(&mut secondary).range(0..=16_777_215))
                        .changed();
                });
                if tinted {
                    picker.hues = Hues::Set(primary, secondary);
                }
                ui.separator();
                ui.horizontal(|ui| {
                    ui.label("Find a model");
                    ui.add(egui::TextEdit::singleline(&mut picker.filter).desired_width(280.0));
                });
                let filter = picker.filter.trim().to_ascii_lowercase();
                let body = detail.body.clone();
                if let Some(index) = &index
                    && picker.filtered_key.as_deref() != Some(filter.as_str())
                {
                    picker.filtered_entries.clear();
                    if filter.is_empty() {
                        picker.filtered_entries.extend(0..index.entries.len());
                    } else {
                        for (i, entry) in index.entries.iter().enumerate() {
                            if entry.mesh.to_ascii_lowercase().contains(&filter) {
                                picker.filtered_entries.push(i);
                            }
                        }
                    }
                    picker.filtered_key = Some(filter);
                }
                // A few pictures a frame keeps the list responsive while it
                // fills in.
                let mut budget = 3;
                let mut waiting = false;
                if let Some(index) = &index {
                    let count = picker.filtered_entries.len();
                    egui::ScrollArea::vertical()
                        .max_height(260.0)
                        .show_rows(ui, 46.0, count, |ui, row_range| {
                            for &entry_idx in &picker.filtered_entries[row_range] {
                                let entry = &index.entries[entry_idx];
                                ui.horizontal(|ui| {
                                    thumbnail(
                                        ui,
                                        &body,
                                        entry.model,
                                        index,
                                        install.as_deref(),
                                        library,
                                        thumbs,
                                        &mut budget,
                                    );
                                    if ui
                                        .selectable_label(
                                            picker.model == entry.model,
                                            format!("{}  {}", entry.model, short(&entry.mesh)),
                                        )
                                        .clicked()
                                    {
                                        picker.model = entry.model;
                                        picker.material =
                                            entry.materials.first().map(|(id, _)| *id);
                                        picker.attachments.clear();
                                        picker.hues = Hues::Keep;
                                    }
                                    if ui.small_button("+ accessory").clicked()
                                        && !picker.attachments.contains(&entry.model)
                                    {
                                        picker.attachments.push(entry.model);
                                    }
                                });
                            }
                        });
                    waiting = budget == 0 && count > 0;
                } else {
                    ui.label(
                        "This slot has no model list in the install: type the id it takes.",
                    );
                }
                if waiting {
                    ui.ctx().request_repaint();
                }
                ui.separator();
                ui.horizontal(|ui| {
                    apply = ui.button("Apply").clicked();
                    cancel = ui.button("Cancel").clicked();
                });
            });
        if !open || cancel {
            return;
        }
        if !apply {
            detail.picker = Some(picker);
            return;
        }
        let edit = Edit {
            model: picker.model,
            material: picker.material,
            attachments: picker.attachments.clone(),
            hues: picker.hues,
        };
        let row = detail
            .rows
            .iter()
            .find(|row| row.slot.number == picker.slot)
            .cloned();
        let Some(row) = row else {
            return;
        };
        match record::set(&detail.payload, &row.slot, &edit) {
            Ok(payload) => {
                detail.rows = rows(&payload, indexes);
                detail.payload = payload.clone();
                let mut line = format!(
                    "{}: the {slot_name} slot now wears model {}",
                    detail.npc.name, picker.model
                );
                // The viewer reads this file at its own pace, so a draft
                // can be looked at before it is saved into a mod.
                match looktool::preview::write(&detail.npc.name, &payload) {
                    Ok(path) => line.push_str(&format!("; the viewer follows {}", path.display())),
                    Err(e) => line.push_str(&format!("; no preview: {e}")),
                }
                *status = line;
                if payload == detail.original {
                    pending.remove(&detail.npc.name);
                } else {
                    pending.insert(detail.npc.name.clone(), payload);
                }
                self.refresh_preview();
            }
            Err(e) => *status = format!("{}: {e}", detail.npc.name),
        }
    }

    fn save_window(&mut self, ui: &mut egui::Ui) {
        if !self.save_open {
            return;
        }
        let ctx = ui.ctx().clone();
        let Tool {
            save_open,
            save_name,
            save_dir,
            mods_dir,
            mods_listed,
            pending,
            written,
            status,
            ..
        } = self;
        let mut open = *save_open;
        let mut write = false;
        egui::Window::new("Save the mod")
            .open(&mut open)
            .collapsible(false)
            .default_width(620.0)
            .show(&ctx, |ui| {
                ui.label("Name: this is the line the manager lists the mod under.");
                ui.text_edit_singleline(save_name);
                ui.label(
                    "Folder: the manager's own folder, found beside its program. A zip there \
                     is one it imports.",
                );
                ui.text_edit_singleline(save_dir);
                if *mods_dir != *save_dir {
                    *mods_dir = save_dir.clone();
                    *mods_listed = manager::zips(Path::new(save_dir));
                }
                let would_be = zip_file_name(save_name.trim());
                ui.label(format!(
                    "{} zip{} already in this folder:",
                    mods_listed.len(),
                    if mods_listed.len() == 1 { "" } else { "s" }
                ));
                egui::ScrollArea::vertical()
                    .id_salt("the folder's mods")
                    .max_height(120.0)
                    .show(ui, |ui| {
                        if mods_listed.is_empty() {
                            ui.label("(none there; is the folder right?)");
                        }
                        for name in mods_listed.iter() {
                            if *name == would_be {
                                ui.label(
                                    egui::RichText::new(format!("{name}  (this save replaces it)"))
                                        .strong(),
                                );
                            } else {
                                ui.label(name.as_str());
                            }
                        }
                    });
                let ready = pending.len();
                ui.label(format!(
                    "{ready} NPC{} in this mod",
                    if ready == 1 { "" } else { "s" }
                ));
                if ui
                    .add_enabled(ready > 0, egui::Button::new("Write the zip"))
                    .clicked()
                {
                    write = true;
                }
                for line in written.iter() {
                    ui.label(line.as_str());
                }
            });
        *save_open = open;
        if !open {
            // Closing the window keeps the folder for the next run, even
            // when nothing was written this time.
            if let Err(e) = looktool::settings::remember(save_dir) {
                *status = e;
            }
            return;
        }
        if !write {
            return;
        }
        let mod_ = Mod {
            name: save_name.trim().to_string(),
            description: Some("restyled in the OpenHero look tool".into()),
            nodes: pending
                .iter()
                .map(|(npc, payload)| Node {
                    npc: npc.clone(),
                    payload: payload.clone(),
                })
                .collect(),
        };
        let name = if mod_.name.is_empty() {
            "NPC Look".to_string()
        } else {
            mod_.name.clone()
        };
        let mod_ = Mod { name, ..mod_ };
        match mod_.write(Path::new(&save_dir)) {
            Ok(path) => {
                written.push(format!(
                    "{}: {} NPC{}",
                    path.display(),
                    mod_.nodes.len(),
                    if mod_.nodes.len() == 1 { "" } else { "s" }
                ));
                *status = match looktool::settings::remember(save_dir) {
                    Ok(()) => format!("wrote {}", path.display()),
                    Err(e) => format!("wrote {}; {e}", path.display()),
                };
            }
            Err(e) => *status = e,
        }
    }
}

/// The slot table's rows for a payload: each slot with the mesh, material
/// and accessories its own index names, as short file names.
fn rows(payload: &[u8], indexes: &HashMap<String, Option<Arc<Index>>>) -> Vec<Row> {
    record::slots(payload)
        .into_iter()
        .map(|slot| {
            let index = indexes
                .get(&record::slot_name(slot.number))
                .and_then(|index| index.as_ref());
            let mesh = match index {
                Some(index) => index
                    .mesh(slot.model)
                    .map(|path| short(&path))
                    .unwrap_or_else(|| "not in the list".to_string()),
                None => String::new(),
            };
            let material = index
                .and_then(|index| index.material(slot.model, slot.material))
                .map(|path| short(&path))
                .unwrap_or_default();
            let attachments: Vec<String> = slot
                .attachments
                .iter()
                .map(|id| {
                    index
                        .and_then(|index| index.extra(*id))
                        .map(|path| short(&path))
                        .unwrap_or_else(|| id.to_string())
                })
                .collect();
            Row {
                slot,
                mesh,
                material,
                attachments: attachments.join(", "),
            }
        })
        .collect()
}

/// The picker's small picture of one model, beside its row. A picture is
/// made the first time the model is seen, a few rows a frame, and kept for
/// the rest of the run; `budget` is how many more may be made this frame.
#[allow(clippy::too_many_arguments)]
fn thumbnail(
    ui: &mut egui::Ui,
    body: &str,
    model: u32,
    index: &Index,
    install: Option<&Install>,
    library: &mut Library,
    thumbs: &mut HashMap<String, Option<egui::TextureHandle>>,
    budget: &mut u32,
) {
    let size = egui::vec2(44.0, 44.0);
    // The index writes the body type as `[bt]`, and its gender as `[gen]`, so
    // the path is only a file once they are filled in.
    let fill = |path: String| fmt_swtor::appearance::for_body_type(&path, body);
    let Some((install, mesh)) = install.zip(index.mesh(model)) else {
        let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
        ui.painter()
            .rect_filled(rect, 2.0, ui.visuals().faint_bg_color);
        return;
    };
    let mesh = fill(mesh);
    let material = index.material(model, None).map(fill);
    let overrides: Vec<(i32, String)> = index
        .overrides(model)
        .into_iter()
        .map(|(at, path)| (at, fill(path)))
        .collect();
    // Named after the files it is drawn from, so the same model under
    // another slot or body type shares one picture and one cache file.
    let key = looktool::thumbcache::key(&mesh, material.as_deref(), &overrides);
    if let Some(texture) = thumbs.get(&key).and_then(|texture| texture.clone()) {
        ui.add(
            egui::Image::new(egui::load::SizedTexture::new(texture.id(), size))
                .fit_to_exact_size(size),
        );
        return;
    }
    let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
    ui.painter()
        .rect_filled(rect, 2.0, ui.visuals().faint_bg_color);
    // A picture the launch sweep already drew costs only a file read.
    let image = match looktool::thumbcache::read(&key) {
        Some(image) => Some(image),
        None => {
            if *budget == 0 {
                return;
            }
            *budget -= 1;
            let image =
                looktool::thumbs::image(install, &mesh, material.as_deref(), &overrides, library);
            if let Some(image) = &image {
                looktool::thumbcache::write(&key, image);
            }
            image
        }
    };
    let made = image.map(|image| {
        ui.ctx()
            .load_texture(format!("thumb {key}"), image, egui::TextureOptions::LINEAR)
    });
    thumbs.insert(key, made);
}

/// A file name without its folder or extension, for a table cell.
fn short(path: &str) -> String {
    let name = path.rsplit('/').next().unwrap_or(path);
    name.trim_end_matches(".gr2")
        .trim_end_matches(".mat")
        .to_string()
}
