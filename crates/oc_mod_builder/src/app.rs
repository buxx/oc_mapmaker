//! Main window

use std::{
    path::{Path, PathBuf},
    time::Instant,
};

use eframe::egui::{self, Color32, RichText, Ui};

use crate::{
    audio::Audio,
    model::{AmmunitionExt, FileKind, MagazineExt, ModProject, WeaponExt},
    ops,
    textures::Textures,
    ui::{
        assets::{self, IllustrationsState, SoundsState, SpritesState},
        balance::{self, BalanceState},
        editors,
        graph::{self, GraphState},
        widgets::{Cx, GREEN, Names, ORANGE, RED},
    },
    validate::{self, Category, Issue, ItemRef, Relations, Severity},
};

const LAST_DIR_KEY: &str = "last_dir";

const CATEGORIES: [Category; 13] = [
    Category::Mod,
    Category::Natures,
    Category::Ammunitions,
    Category::Magazines,
    Category::Shells,
    Category::Weapons,
    Category::Grenades,
    Category::Supports,
    Category::Vehicles,
    Category::Squads,
    Category::Illustrations,
    Category::Sounds,
    Category::Sprites,
];

fn file_of(category: Category) -> Option<FileKind> {
    Some(match category {
        Category::Mod => FileKind::Mod,
        Category::Natures => FileKind::Natures,
        Category::Ammunitions => FileKind::Ammunitions,
        Category::Magazines => FileKind::Magazines,
        Category::Shells => FileKind::Shells,
        Category::Weapons => FileKind::Weapons,
        Category::Grenades => FileKind::Grenades,
        Category::Supports => FileKind::Supports,
        Category::Vehicles => FileKind::Vehicles,
        Category::Squads => FileKind::Squads,
        Category::Illustrations => FileKind::Illustrations,
        Category::Sounds | Category::Sprites => return None,
    })
}

#[derive(PartialEq, Clone, Copy)]
enum View {
    Editor,
    Ron,
    Graph,
    Table,
    /// Weapons precision comparison
    Balance,
}

#[derive(PartialEq, Clone, Copy)]
enum BrowserPurpose {
    Open,
    SaveAs,
}

struct Browser {
    purpose: BrowserPurpose,
    current: PathBuf,
    new_folder: String,
    path_text: String,
}

type DeferredAction = Box<dyn FnOnce(&mut App) + Send>;

pub struct App {
    project: ModProject,
    category: Category,
    selected: std::collections::HashMap<Category, usize>,
    filter: String,
    view: View,
    audio: Audio,
    textures: Textures,
    issues: Vec<Issue>,
    relations: Relations,
    names: Names,
    graph: GraphState,
    balance: BalanceState,
    sounds_state: SoundsState,
    sprites_state: SpritesState,
    illus_state: IllustrationsState,
    browser: Option<Browser>,
    status: Option<(String, bool)>,
    game_check: Option<Result<String, String>>,
    saved_snapshot: String,
    dirty: bool,
    last_dirty_check: Instant,
    /// Undo history: (snapshot text, project)
    history: Vec<ModProject>,
    future: Vec<ModProject>,
    last_state: (String, ModProject),
    rename: Option<(ItemRef, String)>,
    model_rename: (String, String),
    severity_filter: [bool; 3],
    confirm_discard: Option<DeferredAction>,
    shots: Option<Shots>,
}

/// Automatic screenshots of every view (`OC_MOD_BUILDER_SHOTS=<dir>`), for documentation/tests
struct Shots {
    dir: PathBuf,
    steps: Vec<(String, Category, View, Option<usize>)>,
    current: usize,
    frame: u32,
    requested: bool,
}

impl Shots {
    fn new(dir: PathBuf, project: &ModProject) -> Self {
        let find = |cat: Category, name: &str| -> Option<usize> {
            crate::ui::widgets::Names::build(project)
                .of(cat)
                .iter()
                .position(|n| n == name)
                .or(Some(0))
        };
        let steps = vec![
            ("mod".into(), Category::Mod, View::Editor, None),
            ("weapon".into(), Category::Weapons, View::Editor, find(Category::Weapons, "M1 Garand")),
            ("weapon_ron".into(), Category::Weapons, View::Ron, find(Category::Weapons, "M1 Garand")),
            ("magazine".into(), Category::Magazines, View::Editor, find(Category::Magazines, "Garand8x")),
            ("ammunition".into(), Category::Ammunitions, View::Editor, find(Category::Ammunitions, "M6A3")),
            ("shell".into(), Category::Shells, View::Editor, Some(0)),
            ("grenade".into(), Category::Grenades, View::Editor, Some(0)),
            ("support".into(), Category::Supports, View::Editor, Some(0)),
            ("vehicle".into(), Category::Vehicles, View::Editor, Some(0)),
            ("squad".into(), Category::Squads, View::Editor, Some(0)),
            ("nature".into(), Category::Natures, View::Editor, find(Category::Natures, "BrickWall")),
            ("illustrations".into(), Category::Illustrations, View::Editor, None),
            ("sounds".into(), Category::Sounds, View::Editor, None),
            ("sprites".into(), Category::Sprites, View::Editor, None),
            ("graph".into(), Category::Weapons, View::Graph, find(Category::Weapons, "M1 Garand")),
            ("balance".into(), Category::Weapons, View::Balance, find(Category::Weapons, "M1 Garand")),
        ];
        Self {
            dir,
            steps,
            current: 0,
            frame: 0,
            requested: false,
        }
    }
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>, initial: Option<PathBuf>) -> Self {
        let last = cc
            .storage
            .and_then(|s| s.get_string(LAST_DIR_KEY))
            .map(PathBuf::from);
        let mut app = Self {
            project: ModProject::new_empty(),
            category: Category::Mod,
            selected: Default::default(),
            filter: String::new(),
            view: View::Editor,
            audio: Audio::new(),
            textures: Textures::default(),
            issues: vec![],
            relations: Relations::default(),
            names: Names::default(),
            graph: GraphState::default(),
            balance: BalanceState::default(),
            sounds_state: SoundsState::default(),
            sprites_state: SpritesState::default(),
            illus_state: IllustrationsState::default(),
            browser: None,
            status: None,
            game_check: None,
            saved_snapshot: String::new(),
            dirty: false,
            last_dirty_check: Instant::now(),
            history: vec![],
            future: vec![],
            last_state: (String::new(), ModProject::default()),
            rename: None,
            model_rename: Default::default(),
            severity_filter: [true, true, false],
            confirm_discard: None,
            shots: None,
        };
        let to_open = initial.or(last).filter(|p| p.join("mod.ron").exists());
        match to_open {
            Some(dir) => app.open(&dir),
            None => app.saved_snapshot = app.snapshot(),
        }
        app.reset_history();
        if let Some(dir) = std::env::var_os("OC_MOD_BUILDER_SHOTS") {
            let dir = PathBuf::from(dir);
            let _ = std::fs::create_dir_all(&dir);
            app.shots = Some(Shots::new(dir, &app.project));
            app.sprites_state.selected = Some(crate::model::ILLUSTRATIONS_PNG.into());
            app.sprites_state.overlay = crate::ui::assets::Overlay::Squads;
        }
        app
    }

    fn reset_history(&mut self) {
        self.history.clear();
        self.future.clear();
        self.last_state = (self.snapshot(), self.project.clone());
    }

    /// Record an undo step if project changed since last call
    fn track_history(&mut self, snapshot: &str) {
        if snapshot != self.last_state.0 {
            let previous = std::mem::replace(
                &mut self.last_state,
                (snapshot.to_string(), self.project.clone()),
            );
            self.history.push(previous.1);
            if self.history.len() > 200 {
                self.history.remove(0);
            }
            self.future.clear();
        }
    }

    fn restore(&mut self, mut state: ModProject) {
        // Keep current location and assets
        state.dir = self.project.dir.clone();
        state.sounds = self.project.sounds.clone();
        state.sprites = self.project.sprites.clone();
        self.project = state;
        self.last_state = (self.snapshot(), self.project.clone());
        self.last_dirty_check = Instant::now() - std::time::Duration::from_secs(1);
    }

    fn undo(&mut self) {
        let snapshot = self.snapshot();
        self.track_history(&snapshot);
        if let Some(previous) = self.history.pop() {
            self.future.push(self.project.clone());
            self.restore(previous);
        }
    }

    fn redo(&mut self) {
        if let Some(next) = self.future.pop() {
            self.history.push(self.project.clone());
            self.restore(next);
        }
    }

    fn snapshot(&self) -> String {
        FileKind::ALL
            .iter()
            .map(|k| self.project.file_text(*k).unwrap_or_default())
            .collect()
    }

    fn set_status(&mut self, text: impl Into<String>, ok: bool) {
        self.status = Some((text.into(), ok));
    }

    fn open(&mut self, dir: &Path) {
        match ModProject::load(dir) {
            Ok(project) => {
                let broken = project.broken.len();
                self.project = project;
                self.textures.clear();
                self.selected.clear();
                self.game_check = None;
                self.saved_snapshot = self.snapshot();
                self.dirty = false;
                self.reset_history();
                if broken > 0 {
                    self.set_status(
                        format!("Opened {} ({broken} file(s) can't be parsed, see RON view)", dir.display()),
                        false,
                    );
                } else {
                    self.set_status(format!("Opened {}", dir.display()), true);
                }
            }
            Err(e) => self.set_status(format!("Can't open {}: {e}", dir.display()), false),
        }
    }

    fn save_to(&mut self, dir: &Path) {
        match self.project.save(dir) {
            Ok(files) => {
                self.saved_snapshot = self.snapshot();
                self.dirty = false;
                self.textures.clear();
                self.set_status(format!("Saved {} files into {}", files.len(), dir.display()), true);
            }
            Err(e) => self.set_status(format!("Save failed: {e}"), false),
        }
    }

    fn save(&mut self) {
        match self.project.dir.clone() {
            Some(dir) => self.save_to(&dir),
            None => self.open_browser(BrowserPurpose::SaveAs),
        }
    }

    fn open_browser(&mut self, purpose: BrowserPurpose) {
        let start = self
            .project
            .dir
            .as_ref()
            .and_then(|d| d.parent().map(Path::to_path_buf))
            .or_else(|| std::env::current_dir().ok())
            .unwrap_or_else(|| PathBuf::from("/"));
        self.browser = Some(Browser {
            purpose,
            path_text: start.display().to_string(),
            current: start,
            new_folder: String::new(),
        });
    }

    /// Validate mod with the game loader (`oc_mod::Mod::load`), on the current (unsaved) state
    fn game_validate(&mut self) {
        self.game_check = Some(crate::validate::game_check(&self.project));
    }

    fn guard_discard(&mut self, action: impl FnOnce(&mut App) + Send + 'static) {
        if self.dirty {
            self.confirm_discard = Some(Box::new(action));
        } else {
            action(self);
        }
    }

    // -----------------------------------------------------------------------------------------

    fn menu_bar(&mut self, ui: &mut Ui) {
        egui::MenuBar::new().ui(ui, |ui| {
            ui.menu_button("File", |ui| {
                if ui.button("🗋 New mod").clicked() {
                    self.guard_discard(|app| {
                        app.project = ModProject::new_empty();
                        app.selected.clear();
                        app.textures.clear();
                        app.saved_snapshot = app.snapshot();
                        app.reset_history();
                        app.set_status("New mod: use \"Save as\" to choose its directory", true);
                    });
                }
                if ui.button("📂 Open mod directory…").clicked() {
                    self.open_browser(BrowserPurpose::Open);
                }
                if ui.button("💾 Save (Ctrl+S)").clicked() {
                    self.save();
                }
                if ui.button("💾 Save as… (copies sounds & sprites)").clicked() {
                    self.open_browser(BrowserPurpose::SaveAs);
                }
                ui.separator();
                if ui.button("⟳ Reload from disk").clicked()
                    && let Some(dir) = self.project.dir.clone()
                {
                    self.guard_discard(move |app| app.open(&dir));
                }
                if ui.button("⟳ Reload assets (sounds/sprites)").clicked() {
                    self.project.refresh_assets();
                    self.textures.clear();
                }
                if ui.button("📂 Open mod folder in file manager").clicked()
                    && let Some(dir) = &self.project.dir
                {
                    let _ = std::process::Command::new("xdg-open").arg(dir).spawn();
                }
            });
            ui.menu_button("Edit", |ui| {
                if ui.add_enabled(!self.history.is_empty() || self.dirty, egui::Button::new("⟲ Undo (Ctrl+Z)")).clicked() {
                    self.undo();
                }
                if ui.add_enabled(!self.future.is_empty(), egui::Button::new("⟳ Redo (Ctrl+Y)")).clicked() {
                    self.redo();
                }
            });
            ui.menu_button("Mod", |ui| {
                if ui.button("✔ Validate with game loader").clicked() {
                    self.game_validate();
                }
                if ui.button("🕸 Relations graph").clicked() {
                    self.view = View::Graph;
                }
                if ui.button("🎯 Weapons precision balance").clicked() {
                    self.category = Category::Weapons;
                    self.view = View::Balance;
                }
            });
            ui.separator();
            if ui.add_enabled(!self.history.is_empty(), egui::Button::new("⟲")).on_hover_text("Undo (Ctrl+Z)").clicked() {
                self.undo();
            }
            if ui.add_enabled(!self.future.is_empty(), egui::Button::new("⟳")).on_hover_text("Redo (Ctrl+Y)").clicked() {
                self.redo();
            }
            if ui.button("💾 Save").clicked() {
                self.save();
            }
            if ui.button("✔ Game check").on_hover_text("Load current state with oc_mod::Mod::load").clicked() {
                self.game_validate();
            }
            ui.separator();
            let title = match &self.project.dir {
                Some(d) => d.display().to_string(),
                None => "(unsaved new mod)".to_string(),
            };
            ui.label(RichText::new(format!("📦 {}  —  {}", self.project.mod_ron.name, title)).strong());
            if self.dirty {
                ui.colored_label(ORANGE, "● modified");
            }
            let errors = self.issues.iter().filter(|i| i.severity == Severity::Error).count();
            let warnings = self.issues.iter().filter(|i| i.severity == Severity::Warning).count();
            ui.colored_label(if errors > 0 { RED } else { GREEN }, format!("{errors} errors"));
            ui.colored_label(if warnings > 0 { ORANGE } else { GREEN }, format!("{warnings} warnings"));
            if let Some(playing) = self.audio.playing().map(str::to_string) {
                ui.separator();
                if ui.button(format!("■ {playing}")).clicked() {
                    self.audio.stop();
                }
            }
        });
    }

    fn categories_panel(&mut self, ui: &mut Ui) {
        ui.add_space(4.0);
        for category in CATEGORIES {
            let count = match category {
                Category::Mod | Category::Illustrations => None,
                Category::Sounds => Some(self.project.sounds.len()),
                Category::Sprites => Some(self.project.sprites.len()),
                c => Some(self.names.of(c).len()),
            };
            let errors = self
                .issues
                .iter()
                .filter(|i| i.category == category && i.severity == Severity::Error)
                .count();
            let warnings = self
                .issues
                .iter()
                .filter(|i| i.category == category && i.severity == Severity::Warning)
                .count();
            let mut text = format!("{} {}", category.icon(), category.label());
            if let Some(count) = count {
                text.push_str(&format!(" ({count})"));
            }
            ui.horizontal(|ui| {
                if ui
                    .selectable_label(self.category == category, RichText::new(text).size(15.0))
                    .clicked()
                {
                    self.category = category;
                    if matches!(self.view, View::Graph | View::Balance) {
                        self.view = View::Editor;
                    }
                }
                if errors > 0 {
                    ui.colored_label(RED, format!("⛔{errors}"));
                }
                if warnings > 0 {
                    ui.colored_label(ORANGE, format!("⚠{warnings}"));
                }
            });
        }
        ui.separator();
        ui.selectable_value(&mut self.view, View::Graph, RichText::new("🕸 Relations graph").size(15.0));
        if ui
            .selectable_label(self.view == View::Balance, RichText::new("🎯 Weapons balance").size(15.0))
            .on_hover_text("Compare weapons precision and edit their values live")
            .clicked()
        {
            self.category = Category::Weapons;
            self.view = View::Balance;
        }
        ui.separator();
        ui.weak("Volume");
        let mut volume = self.audio.volume;
        if ui.add(egui::Slider::new(&mut volume, 0.0..=1.0)).changed() {
            self.audio.set_volume(volume);
        }
        if let Some(e) = &self.audio.error {
            ui.colored_label(RED, e);
        }
    }

    fn list_panel(&mut self, ui: &mut Ui) {
        let category = self.category;
        ui.horizontal(|ui| {
            ui.strong(category.label());
            if ui.button("➕").on_hover_text("Add").clicked()
                && let Some(i) = ops::add(&mut self.project, category)
            {
                self.selected.insert(category, i);
                self.filter.clear();
            }
            let selected = self.selected.get(&category).copied();
            if let Some(i) = selected {
                if ui.button("🗐").on_hover_text("Duplicate").clicked()
                    && let Some(j) = ops::duplicate(&mut self.project, category, i)
                {
                    self.selected.insert(category, j);
                }
                if ui.button("⏶").on_hover_text("Move up").clicked() && i > 0 {
                    ops::swap(&mut self.project, category, i, i - 1);
                    self.selected.insert(category, i - 1);
                }
                if ui.button("⏷").on_hover_text("Move down").clicked()
                    && i + 1 < ops::len(&mut self.project, category)
                {
                    ops::swap(&mut self.project, category, i, i + 1);
                    self.selected.insert(category, i + 1);
                }
                if ui.button("✏").on_hover_text("Rename and update references").clicked() {
                    let item = ItemRef { category, index: i };
                    self.rename = Some((item, self.names.name(item)));
                }
                if ui.button("🗑").on_hover_text("Delete").clicked() {
                    ops::remove(&mut self.project, category, i);
                    let len = ops::len(&mut self.project, category);
                    if len == 0 {
                        self.selected.remove(&category);
                    } else {
                        self.selected.insert(category, i.min(len - 1));
                    }
                }
            }
        });
        ui.add(egui::TextEdit::singleline(&mut self.filter).hint_text("🔍 filter"));
        ui.separator();
        let names = self.names.of(category).to_vec();
        let filter = self.filter.to_lowercase();
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            for (i, name) in names.iter().enumerate() {
                if !name.to_lowercase().contains(&filter) {
                    continue;
                }
                let has_error = self.issues.iter().any(|x| {
                    x.category == category && x.index == Some(i) && x.severity == Severity::Error
                });
                let has_warning = self.issues.iter().any(|x| {
                    x.category == category && x.index == Some(i) && x.severity == Severity::Warning
                });
                let sub = self.item_subtitle(category, i);
                let mut text = RichText::new(name);
                if has_error {
                    text = text.color(RED);
                } else if has_warning {
                    text = text.color(ORANGE);
                }
                let selected = self.selected.get(&category) == Some(&i);
                let response = ui.selectable_label(selected, text);
                if !sub.is_empty() {
                    let response = response.on_hover_text(sub);
                    if response.clicked() {
                        self.selected.insert(category, i);
                    }
                } else if response.clicked() {
                    self.selected.insert(category, i);
                }
            }
        });
    }

    fn item_subtitle(&self, category: Category, i: usize) -> String {
        let p = &self.project;
        match category {
            Category::Weapons => p.weapons.get(i).map(|w| format!("{} — {}", w.weapon_type().name(), w.gun().amunitions.join(", "))),
            Category::Magazines => p.magazines.get(i).map(|m| format!("{:?} ×{} — {}", m.magazine_type(), m.data().capacity, m.data().accept.join(", "))),
            Category::Ammunitions => p.ammunitions.get(i).map(|a| format!("{:?} model {}", a.ammunition_type(), a.model())),
            Category::Squads => p.squads.get(i).map(|s| format!("{} men", s.individuals.iter().map(|i| i.count).sum::<u32>())),
            _ => None,
        }
        .unwrap_or_default()
    }

    fn issues_panel(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            ui.strong("Checks");
            ui.toggle_value(&mut self.severity_filter[0], RichText::new("⛔ errors").color(RED));
            ui.toggle_value(&mut self.severity_filter[1], RichText::new("⚠ warnings").color(ORANGE));
            ui.toggle_value(&mut self.severity_filter[2], "ℹ info");
            ui.separator();
            match &self.game_check {
                None => {
                    ui.weak("Game loader not run (✔ Game check)");
                }
                Some(Ok(text)) => {
                    ui.colored_label(GREEN, format!("✔ {text}"));
                }
                Some(Err(e)) => {
                    ui.colored_label(RED, format!("⛔ Game loader: {e}"));
                }
            }
            if let Some((text, ok)) = &self.status {
                ui.separator();
                ui.colored_label(if *ok { GREEN } else { RED }, text);
            }
        });
        ui.separator();
        let mut goto = None;
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            for issue in &self.issues {
                let index = match issue.severity {
                    Severity::Error => 0,
                    Severity::Warning => 1,
                    Severity::Info => 2,
                };
                if !self.severity_filter[index] {
                    continue;
                }
                let (icon, color) = match issue.severity {
                    Severity::Error => ("⛔", RED),
                    Severity::Warning => ("⚠", ORANGE),
                    Severity::Info => ("ℹ", Color32::GRAY),
                };
                ui.horizontal(|ui| {
                    ui.colored_label(color, icon);
                    if ui.link(format!("{} {}", issue.category.icon(), issue.category.label())).clicked() {
                        goto = Some((issue.category, issue.index));
                    }
                    ui.label(&issue.message);
                });
            }
        });
        if let Some((category, index)) = goto {
            self.category = category;
            self.view = View::Editor;
            if let Some(index) = index {
                self.selected.insert(category, index);
            }
        }
    }

    fn central(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            ui.selectable_value(&mut self.view, View::Editor, "✏ Editor");
            if let Some(kind) = file_of(self.category) {
                ui.selectable_value(&mut self.view, View::Ron, format!("📄 {}", kind.file_name()));
            }
            if crate::ui::table::has_table(self.category) {
                ui.selectable_value(&mut self.view, View::Table, "📊 Table");
            }
            if self.category == Category::Weapons {
                ui.selectable_value(&mut self.view, View::Balance, "🎯 Precision balance");
            }
            ui.selectable_value(&mut self.view, View::Graph, "🕸 Relations graph");
        });
        ui.separator();
        if self.view == View::Table && !crate::ui::table::has_table(self.category) {
            self.view = View::Editor;
        }
        if self.view == View::Balance && self.category != Category::Weapons {
            self.view = View::Editor;
        }

        let mut goto: Option<ItemRef> = None;
        let category = self.category;
        let selected = self.selected.get(&category).copied();

        match self.view {
            View::Graph => {
                let focus = selected.map(|index| ItemRef { category, index });
                if let Some(item) = graph::show(ui, &mut self.graph, &self.names, &self.relations, focus) {
                    self.category = item.category;
                    self.selected.insert(item.category, item.index);
                }
                return;
            }
            View::Ron => {
                self.ron_view(ui);
                return;
            }
            View::Table => {
                let mut goto = None;
                crate::ui::table::show(ui, &mut self.project, category, &mut goto);
                if let Some(item) = goto {
                    self.selected.insert(item.category, item.index);
                    self.view = View::Editor;
                }
                return;
            }
            View::Balance => {
                let mut focus = self.selected.get(&Category::Weapons).copied();
                let goto = balance::show(ui, &mut self.balance, &mut self.project, &mut focus);
                match focus {
                    Some(i) => self.selected.insert(Category::Weapons, i),
                    None => self.selected.remove(&Category::Weapons),
                };
                if let Some(item) = goto {
                    self.selected.insert(item.category, item.index);
                    self.view = View::Editor;
                }
                return;
            }
            View::Editor => {}
        }

        let illustrations = (
            self.project.illustrations.ingame_squads.clone(),
            self.project.illustrations.ingame_individuals.clone(),
        );
        let App {
            project,
            audio,
            textures,
            names,
            relations,
            sounds_state,
            sprites_state,
            illus_state,
            model_rename,
            ..
        } = self;
        let mut cx = Cx {
            names,
            relations,
            audio,
            textures,
            sounds_dir: project.sounds_dir(),
            sprites_dir: project.sprites_dir(),
            goto: &mut goto,
            illustrations,
        };

        if category == Category::Sprites {
            assets::sprites(ui, project, sprites_state, &mut cx);
        } else {
            egui::ScrollArea::vertical()
                .auto_shrink([false, false])
                .id_salt(("editor", category, selected))
                .show(ui, |ui| {
                    match category {
                        Category::Mod => editors::mod_ron(ui, &mut project.mod_ron, &mut cx),
                        Category::Illustrations => assets::illustrations(ui, project, illus_state, &mut cx),
                        Category::Sounds => assets::sounds(ui, project, sounds_state, &mut cx),
                        _ => {
                            let Some(i) = selected.filter(|i| *i < ops::len(project, category)) else {
                                ui.label("Select an item in the list, or add one with ➕");
                                return;
                            };
                            let item = ItemRef { category, index: i };
                            match category {
                                Category::Natures => editors::nature(ui, &mut project.natures[i], &mut cx, item),
                                Category::Ammunitions => {
                                    editors::ammunition(ui, &mut project.ammunitions[i], &mut cx, item);
                                    ui.separator();
                                    ui.horizontal(|ui| {
                                        let model = project.ammunitions[i].model().clone();
                                        ui.label(format!("Rename model '{model}' everywhere (ammunitions, magazines, weapons) ➡"));
                                        ui.add(egui::TextEdit::singleline(&mut model_rename.1).desired_width(160.0));
                                        if ui.button("Apply").clicked() && !model_rename.1.trim().is_empty() {
                                            let new = model_rename.1.trim().to_string();
                                            ops::rename_model(project, &model, &new);
                                            *model_rename = Default::default();
                                        }
                                    });
                                }
                                Category::Magazines => editors::magazine(ui, &mut project.magazines[i], &mut cx, item),
                                Category::Shells => editors::shell(ui, &mut project.shells[i], &mut cx, item),
                                Category::Weapons => {
                                    let magazines = project.magazines.clone();
                                    let ammunitions = project.ammunitions.clone();
                                    editors::weapon(ui, &mut project.weapons[i], &mut cx, item, &magazines, &ammunitions)
                                }
                                Category::Grenades => editors::grenade(ui, &mut project.grenades[i], &mut cx, item),
                                Category::Supports => editors::support(ui, &mut project.supports[i], &mut cx, item),
                                Category::Vehicles => editors::vehicle(ui, &mut project.vehicles[i], &mut cx, item),
                                Category::Squads => {
                                    let weapons = project.weapons.clone();
                                    let magazines = project.magazines.clone();
                                    let ammunitions = project.ammunitions.clone();
                                    let vehicles = project.vehicles.clone();
                                    editors::squad(
                                        ui,
                                        &mut project.squads[i],
                                        &mut cx,
                                        item,
                                        editors::SquadData {
                                            weapons: &weapons,
                                            magazines: &magazines,
                                            ammunitions: &ammunitions,
                                            vehicles: &vehicles,
                                        },
                                    )
                                }
                                _ => {}
                            }
                        }
                    }
                });
        }

        if let Some(item) = goto {
            self.category = item.category;
            if ops::is_list(item.category) {
                self.selected.insert(item.category, item.index);
            }
            self.view = View::Editor;
        }
    }

    fn ron_view(&mut self, ui: &mut Ui) {
        let Some(kind) = file_of(self.category) else {
            return;
        };
        if let Some(broken) = self.project.broken.get_mut(&kind) {
            ui.colored_label(RED, format!("{} can't be parsed:", kind.file_name()));
            ui.colored_label(RED, &broken.error);
            ui.label("Fix the text below then click \"Parse\". Until fixed, this file is saved as is.");
            let mut parse = false;
            ui.horizontal(|ui| {
                parse = ui.button("⟳ Parse").clicked();
            });
            egui::ScrollArea::vertical().show(ui, |ui| {
                ui.add(
                    egui::TextEdit::multiline(&mut broken.text)
                        .code_editor()
                        .desired_width(f32::INFINITY),
                );
            });
            if parse {
                let text = broken.text.clone();
                match self.project.parse_file(kind, &text) {
                    Ok(()) => {
                        self.project.broken.remove(&kind);
                        self.set_status(format!("{} parsed", kind.file_name()), true);
                    }
                    Err(e) => {
                        if let Some(b) = self.project.broken.get_mut(&kind) {
                            b.error = e;
                        }
                    }
                }
            }
            return;
        }
        match self.project.file_text(kind) {
            Ok(mut text) => {
                ui.horizontal(|ui| {
                    ui.label(format!("Content written on save ({} lines). Comments of original files are not kept.", text.lines().count()));
                    if ui.button("📋 Copy").clicked() {
                        ui.ctx().copy_text(text.clone());
                    }
                    if ui.button("✏ Edit as text").on_hover_text("Edit this file as raw RON text").clicked() {
                        self.project.broken.insert(
                            kind,
                            crate::model::BrokenFile {
                                text: text.clone(),
                                error: "Editing as text".into(),
                            },
                        );
                    }
                });
                egui::ScrollArea::both().auto_shrink([false, false]).show(ui, |ui| {
                    ui.add(
                        egui::TextEdit::multiline(&mut text)
                            .code_editor()
                            .interactive(false)
                            .desired_width(f32::INFINITY),
                    );
                });
            }
            Err(e) => {
                ui.colored_label(RED, format!("Serialization error: {e}"));
            }
        }
    }

    fn browser_window(&mut self, ctx: &egui::Context) {
        let Some(browser) = &mut self.browser else {
            return;
        };
        let mut open = true;
        let mut chosen: Option<PathBuf> = None;
        let title = match browser.purpose {
            BrowserPurpose::Open => "📂 Open mod directory",
            BrowserPurpose::SaveAs => "💾 Save mod into directory",
        };
        egui::Window::new(title)
            .open(&mut open)
            .default_size([560.0, 480.0])
            .collapsible(false)
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    if ui.button("⬆").on_hover_text("Parent").clicked()
                        && let Some(parent) = browser.current.parent()
                    {
                        browser.current = parent.to_path_buf();
                        browser.path_text = browser.current.display().to_string();
                    }
                    let r = ui.add(egui::TextEdit::singleline(&mut browser.path_text).desired_width(420.0));
                    if r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                        let p = PathBuf::from(&browser.path_text);
                        if p.is_dir() {
                            browser.current = p;
                        }
                    }
                });
                let is_mod = browser.current.join("mod.ron").exists();
                if is_mod {
                    ui.colored_label(GREEN, "📦 This directory is a mod");
                }
                egui::ScrollArea::vertical().max_height(320.0).show(ui, |ui| {
                    let mut entries: Vec<PathBuf> = std::fs::read_dir(&browser.current)
                        .map(|r| r.filter_map(|e| e.ok()).map(|e| e.path()).filter(|p| p.is_dir()).collect())
                        .unwrap_or_default();
                    entries.sort();
                    for path in entries {
                        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("?").to_string();
                        if name.starts_with('.') {
                            continue;
                        }
                        let label = if path.join("mod.ron").exists() {
                            RichText::new(format!("📦 {name}")).color(GREEN)
                        } else {
                            RichText::new(format!("📁 {name}"))
                        };
                        let r = ui.selectable_label(false, label);
                        if r.double_clicked() && browser.purpose == BrowserPurpose::Open && path.join("mod.ron").exists() {
                            chosen = Some(path.clone());
                        } else if r.clicked() {
                            browser.current = path.clone();
                            browser.path_text = path.display().to_string();
                        }
                    }
                });
                ui.separator();
                match browser.purpose {
                    BrowserPurpose::Open => {
                        if ui.add_enabled(is_mod, egui::Button::new("Open this mod")).clicked() {
                            chosen = Some(browser.current.clone());
                        }
                    }
                    BrowserPurpose::SaveAs => {
                        ui.horizontal(|ui| {
                            ui.label("New folder:");
                            ui.text_edit_singleline(&mut browser.new_folder);
                            if ui.button("Save into new folder").clicked() && !browser.new_folder.trim().is_empty() {
                                chosen = Some(browser.current.join(browser.new_folder.trim()));
                            }
                        });
                        if ui.button(format!("Save into {}", browser.current.display())).clicked() {
                            chosen = Some(browser.current.clone());
                        }
                        if is_mod {
                            ui.colored_label(ORANGE, "⚠ Existing mod files will be overwritten");
                        }
                    }
                }
            });
        let purpose = browser.purpose;
        if let Some(dir) = chosen {
            self.browser = None;
            match purpose {
                BrowserPurpose::Open => self.guard_discard(move |app| app.open(&dir)),
                BrowserPurpose::SaveAs => self.save_to(&dir),
            }
        } else if !open {
            self.browser = None;
        }
    }

    fn rename_window(&mut self, ctx: &egui::Context) {
        let Some((item, new)) = &mut self.rename else {
            return;
        };
        let item = *item;
        let mut apply = false;
        let mut close = false;
        egui::Window::new("✏ Rename").collapsible(false).show(ctx, |ui| {
            ui.label(format!("Rename {} '{}'", item.category.label(), self.names.name(item)));
            let r = ui.text_edit_singleline(new);
            r.request_focus();
            if r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                apply = true;
            }
            ui.weak("Every reference (weapons, squads, supports, …) is updated.");
            ui.horizontal(|ui| {
                apply |= ui.button("Rename").clicked();
                close = ui.button("Cancel").clicked();
            });
        });
        if apply {
            let new = new.clone();
            let n = ops::rename(&mut self.project, item.category, item.index, &new);
            self.set_status(format!("Renamed to '{new}', {n} reference(s) updated"), true);
            close = true;
        }
        if close {
            self.rename = None;
        }
    }

    fn shots_step(&mut self, ctx: &egui::Context) {
        let Some(shots) = &mut self.shots else {
            return;
        };
        let Some((name, category, view, index)) = shots.steps.get(shots.current).cloned() else {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            return;
        };
        self.category = category;
        self.view = view;
        if let Some(index) = index {
            self.selected.insert(category, index);
        }
        let image = ctx.input(|i| {
            i.events.iter().find_map(|e| match e {
                egui::Event::Screenshot { image, .. } => Some(image.clone()),
                _ => None,
            })
        });
        if let Some(image) = image {
            let [w, h] = image.size;
            let raw: Vec<u8> = image.pixels.iter().flat_map(|c| c.to_array()).collect();
            if let Some(buffer) = image::RgbaImage::from_raw(w as u32, h as u32, raw) {
                let _ = buffer.save(shots.dir.join(format!("{:02}_{name}.png", shots.current)));
            }
            shots.current += 1;
            shots.frame = 0;
            shots.requested = false;
        } else if !shots.requested {
            shots.frame += 1;
            if shots.frame > 8 {
                ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(Default::default()));
                shots.requested = true;
            }
        }
        ctx.request_repaint();
    }

    fn discard_window(&mut self, ctx: &egui::Context) {
        if self.confirm_discard.is_none() {
            return;
        }
        let mut choice = None;
        egui::Modal::new(egui::Id::new("discard")).show(ctx, |ui| {
            ui.heading("Unsaved changes");
            ui.label("Current mod has unsaved changes. Discard them?");
            ui.horizontal(|ui| {
                if ui.button("Discard").clicked() {
                    choice = Some(true);
                }
                if ui.button("Cancel").clicked() {
                    choice = Some(false);
                }
            });
        });
        match choice {
            Some(true) => {
                if let Some(action) = self.confirm_discard.take() {
                    self.dirty = false;
                    action(self);
                }
            }
            Some(false) => self.confirm_discard = None,
            None => {}
        }
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();

        // Derived data, from previous frame edits
        self.names = Names::build(&self.project);
        self.relations = Relations::build(&self.project);
        self.issues = validate::validate(&self.project);
        if self.last_dirty_check.elapsed().as_millis() > 400 {
            let snapshot = self.snapshot();
            self.track_history(&snapshot);
            self.dirty = snapshot != self.saved_snapshot;
            self.last_dirty_check = Instant::now();
            ctx.request_repaint_after(std::time::Duration::from_millis(500));
        }

        self.shots_step(&ctx);

        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::S)) {
            self.save();
        }
        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND | egui::Modifiers::SHIFT, egui::Key::Z))
            || ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::Y))
        {
            self.redo();
        } else if ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::Z)) {
            self.undo();
        }

        egui::Panel::top("menu").show(ui, |ui| self.menu_bar(ui));
        egui::Panel::bottom("issues")
            .resizable(true)
            .default_size(150.0)
            .show(ui, |ui| self.issues_panel(ui));
        egui::Panel::left("categories")
            .resizable(false)
            .exact_size(190.0)
            .show(ui, |ui| self.categories_panel(ui));
        if ops::is_list(self.category) && !matches!(self.view, View::Graph | View::Balance) {
            egui::Panel::left("items")
                .resizable(true)
                .default_size(260.0)
                .show(ui, |ui| self.list_panel(ui));
        }
        egui::CentralPanel::default().show(ui, |ui| self.central(ui));

        self.browser_window(&ctx);
        self.rename_window(&ctx);
        self.discard_window(&ctx);

        let title = format!(
            "OpenCombat mod builder — {}{}",
            self.project.mod_ron.name,
            if self.dirty { " *" } else { "" }
        );
        ctx.send_viewport_cmd(egui::ViewportCommand::Title(title));
    }

    fn save(&mut self, storage: &mut dyn eframe::Storage) {
        if self.shots.is_some() {
            return;
        }
        if let Some(dir) = &self.project.dir {
            storage.set_string(LAST_DIR_KEY, dir.display().to_string());
        }
    }
}
