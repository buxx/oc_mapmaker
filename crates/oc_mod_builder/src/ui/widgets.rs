//! Reusable widgets: unit fields, reference pickers, sound lists, links.

use std::{collections::HashMap, path::PathBuf};

use eframe::egui::{self, Color32, RichText, Ui};

use crate::{
    audio::Audio,
    model::{MagazineExt, ModProject, SpriteSheet, SpriteSheetExt},
    textures::Textures,
    validate::{Category, ItemRef, Relations},
};

pub const RED: Color32 = Color32::from_rgb(230, 90, 90);
pub const ORANGE: Color32 = Color32::from_rgb(230, 170, 60);
pub const GREEN: Color32 = Color32::from_rgb(110, 200, 110);
pub const BLUE: Color32 = Color32::from_rgb(110, 160, 240);

/// Names of every item, snapshot taken before mutable edition
#[derive(Default, Clone)]
pub struct Names {
    pub by_category: HashMap<Category, Vec<String>>,
    /// Distinct ammunition models
    pub models: Vec<String>,
    pub squad_illustrations: Vec<String>,
    pub individual_illustrations: Vec<String>,
    pub anti_tank_weapons: Vec<String>,
}

impl Names {
    pub fn build(p: &ModProject) -> Self {
        let mut by_category = HashMap::new();
        by_category.insert(Category::Natures, p.natures.iter().map(|x| x.name.clone()).collect());
        by_category.insert(
            Category::Ammunitions,
            p.ammunitions.iter().map(|x| x.name().to_string()).collect(),
        );
        by_category.insert(
            Category::Magazines,
            p.magazines.iter().map(|x| x.data().name.clone()).collect(),
        );
        by_category.insert(Category::Shells, p.shells.iter().map(|x| x.name.clone()).collect());
        by_category.insert(
            Category::Weapons,
            p.weapons.iter().map(|x| x.gun().name.clone()).collect(),
        );
        by_category.insert(Category::Grenades, p.grenades.iter().map(|x| x.name.clone()).collect());
        by_category.insert(Category::Supports, p.supports.iter().map(|x| x.name.clone()).collect());
        by_category.insert(Category::Vehicles, p.vehicles.iter().map(|x| x.name.clone()).collect());
        by_category.insert(Category::Squads, p.squads.iter().map(|x| x.label.clone()).collect());
        by_category.insert(Category::Sounds, p.sounds.clone());
        by_category.insert(Category::Sprites, p.sprites.clone());
        let mut models: Vec<String> = p.ammunitions.iter().map(|a| a.model().clone()).collect();
        models.sort();
        models.dedup();
        Self {
            by_category,
            models,
            squad_illustrations: p.illustrations.ingame_squads.sprites.clone(),
            individual_illustrations: p.illustrations.ingame_individuals.sprites.clone(),
            anti_tank_weapons: p
                .weapons
                .iter()
                .filter(|w| w.is_anti_tank())
                .map(|w| w.gun().name.clone())
                .collect(),
        }
    }

    pub fn of(&self, category: Category) -> &[String] {
        self.by_category
            .get(&category)
            .map(Vec::as_slice)
            .unwrap_or(&[])
    }

    pub fn name(&self, item: ItemRef) -> String {
        self.of(item.category)
            .get(item.index)
            .cloned()
            .unwrap_or_else(|| item.category.label().to_string())
    }

    pub fn find(&self, category: Category, name: &str) -> Option<ItemRef> {
        self.of(category)
            .iter()
            .position(|n| n == name)
            .map(|index| ItemRef { category, index })
    }
}

/// Context given to editors
pub struct Cx<'a> {
    pub names: &'a Names,
    pub relations: &'a Relations,
    pub audio: &'a mut Audio,
    pub textures: &'a mut Textures,
    pub sounds_dir: Option<PathBuf>,
    pub sprites_dir: Option<PathBuf>,
    pub goto: &'a mut Option<ItemRef>,
    pub illustrations: (SpriteSheet, SpriteSheet),
}

impl Cx<'_> {
    /// Clickable link to an item
    pub fn link(&mut self, ui: &mut Ui, item: ItemRef) {
        let text = format!("{} {}", item.category.icon(), self.names.name(item));
        if ui.link(text).clicked() {
            *self.goto = Some(item);
        }
    }

    /// Clickable link to a named item, red when unknown
    pub fn link_name(&mut self, ui: &mut Ui, category: Category, name: &str) {
        match self.names.find(category, name) {
            Some(item) => self.link(ui, item),
            None => {
                ui.colored_label(RED, format!("⚠ {name}"))
                    .on_hover_text(format!("Unknown {}", category.label()));
            }
        }
    }

    /// Show relations of an item (what it uses / what uses it)
    pub fn relations_section(&mut self, ui: &mut Ui, item: ItemRef) {
        let outgoing: Vec<_> = self.relations.outgoing(item).cloned().collect();
        let incoming: Vec<_> = self.relations.incoming(item).cloned().collect();
        ui.separator();
        ui.columns(2, |cols| {
            cols[0].strong("➡ Uses");
            if outgoing.is_empty() {
                cols[0].weak("nothing");
            }
            for (_, to, label) in outgoing {
                cols[0].horizontal(|ui| {
                    ui.weak(label);
                    self.link(ui, to);
                });
            }
            cols[1].strong("⬅ Used by");
            if incoming.is_empty() {
                cols[1].weak("nobody");
            }
            for (from, _, label) in incoming {
                cols[1].horizontal(|ui| {
                    self.link(ui, from);
                    ui.weak(label);
                });
            }
        });
    }

    /// ▶ / ■ button for a sound
    pub fn play_button(&mut self, ui: &mut Ui, sound: &str) {
        let Some(dir) = self.sounds_dir.clone() else {
            ui.add_enabled(false, egui::Button::new("▶"));
            return;
        };
        let playing = self.audio.is_playing(sound);
        let exists = self.names.of(Category::Sounds).iter().any(|s| s == sound);
        let button = ui
            .add_enabled(exists, egui::Button::new(if playing { "■" } else { "▶" }).small())
            .on_hover_text(if playing { "Stop" } else { "Play" });
        if button.clicked() {
            if playing {
                self.audio.stop();
            } else {
                self.audio.play(&dir, sound);
            }
        }
        if playing {
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(100));
        }
    }

    /// Editable list of sounds
    pub fn sound_list(&mut self, ui: &mut Ui, id: &str, sounds: &mut Vec<String>) -> bool {
        let mut changed = false;
        let mut remove = None;
        ui.vertical(|ui| {
            for (i, sound) in sounds.iter().enumerate() {
                ui.horizontal(|ui| {
                    self.play_button(ui, sound);
                    let known = self.names.of(Category::Sounds).contains(sound);
                    if known {
                        ui.label(sound);
                    } else {
                        ui.colored_label(RED, format!("⚠ {sound}"))
                            .on_hover_text("Not found in sounds/");
                    }
                    if ui.small_button("🗙").on_hover_text("Remove").clicked() {
                        remove = Some(i);
                    }
                });
            }
            ui.horizontal(|ui| {
                if !sounds.is_empty() && ui.small_button("🔀 Play random").clicked() {
                    let i = (ui.ctx().input(|i| i.time) * 1000.0) as usize % sounds.len();
                    if let Some(dir) = self.sounds_dir.clone() {
                        self.audio.play(&dir, &sounds[i]);
                    }
                }
                if let Some(sound) = self.sound_picker(ui, id) {
                    sounds.push(sound);
                    changed = true;
                }
            });
        });
        if let Some(i) = remove {
            sounds.remove(i);
            changed = true;
        }
        changed
    }

    /// Optional single sound
    pub fn sound_option(&mut self, ui: &mut Ui, id: &str, sound: &mut Option<String>) -> bool {
        let mut changed = false;
        ui.horizontal(|ui| {
            match sound.clone() {
                Some(s) => {
                    self.play_button(ui, &s);
                    if self.names.of(Category::Sounds).contains(&s) {
                        ui.label(&s);
                    } else {
                        ui.colored_label(RED, format!("⚠ {s}"));
                    }
                    if ui.small_button("🗙").clicked() {
                        *sound = None;
                        changed = true;
                    }
                }
                None => {
                    ui.weak("None");
                }
            }
            if let Some(s) = self.sound_picker(ui, id) {
                *sound = Some(s);
                changed = true;
            }
        });
        changed
    }

    /// "+ sound" popup with search and preview
    pub fn sound_picker(&mut self, ui: &mut Ui, id: &str) -> Option<String> {
        let mut picked = None;
        let filter_id = ui.id().with(id).with("filter");
        let mut filter: String = ui.data_mut(|d| d.get_temp(filter_id).unwrap_or_default());
        egui::ComboBox::from_id_salt(ui.id().with(id))
            .selected_text("➕ sound")
            .height(400.0)
            .width(260.0)
            .show_ui(ui, |ui| {
                ui.add(egui::TextEdit::singleline(&mut filter).hint_text("🔍 filter"));
                let filter_lower = filter.to_lowercase();
                let sounds: Vec<String> = self
                    .names
                    .of(Category::Sounds)
                    .iter()
                    .filter(|s| s.to_lowercase().contains(&filter_lower))
                    .cloned()
                    .collect();
                for sound in sounds {
                    ui.horizontal(|ui| {
                        self.play_button(ui, &sound);
                        if ui.selectable_label(false, &sound).clicked() {
                            picked = Some(sound.clone());
                        }
                    });
                }
            });
        ui.data_mut(|d| d.insert_temp(filter_id, filter));
        picked
    }

    /// Thumbnail of an illustration (`squad` sheet or individuals sheet)
    pub fn illustration(&mut self, ui: &mut Ui, squad: bool, name: &str, size: f32) {
        let sheet = if squad {
            &self.illustrations.0
        } else {
            &self.illustrations.1
        };
        let Some(index) = sheet.position(name) else {
            ui.colored_label(RED, "⚠ no sprite");
            return;
        };
        let rect = sheet.rect(index);
        let Some(dir) = &self.sprites_dir else {
            return;
        };
        let path = dir.join(crate::model::ILLUSTRATIONS_PNG);
        sprite(ui, self.textures, &path, rect, size);
    }
}

/// Draw a sub-rectangle `(x, y, w, h)` of an image, scaled to `height`
pub fn sprite(ui: &mut Ui, textures: &mut Textures, path: &PathBuf, rect: (u32, u32, u32, u32), height: f32) {
    match textures.get(ui.ctx(), path) {
        Ok(tex) => {
            let [w, h] = tex.size();
            let (x, y, sw, sh) = rect;
            let uv = egui::Rect::from_min_max(
                egui::pos2(x as f32 / w as f32, y as f32 / h as f32),
                egui::pos2((x + sw) as f32 / w as f32, (y + sh) as f32 / h as f32),
            );
            let scale = height / sh.max(1) as f32;
            let size = egui::vec2(sw as f32 * scale, sh as f32 * scale);
            let response = ui.add(egui::Image::new((tex.id(), size)).uv(uv).bg_fill(Color32::from_gray(40)));
            response.on_hover_text(format!("{x},{y} {sw}x{sh}"));
        }
        Err(e) => {
            ui.colored_label(RED, "⚠ image").on_hover_text(e);
        }
    }
}

/// Combo to pick one name among `options`. Unknown current value is shown in red.
pub fn ref_combo(ui: &mut Ui, id: impl std::hash::Hash + std::fmt::Debug, value: &mut String, options: &[String]) -> bool {
    let mut changed = false;
    let known = options.contains(value);
    let text = if known {
        RichText::new(value.as_str())
    } else if value.is_empty() {
        RichText::new("(choose)").color(ORANGE)
    } else {
        RichText::new(format!("⚠ {value}")).color(RED)
    };
    let filter_id = ui.id().with(&id).with("filter");
    let mut filter: String = ui.data_mut(|d| d.get_temp(filter_id).unwrap_or_default());
    egui::ComboBox::from_id_salt(ui.id().with(id))
        .selected_text(text)
        .width(220.0)
        .height(400.0)
        .show_ui(ui, |ui| {
            if options.len() > 12 {
                ui.add(egui::TextEdit::singleline(&mut filter).hint_text("🔍 filter"));
            }
            let lower = filter.to_lowercase();
            for option in options.iter().filter(|o| o.to_lowercase().contains(&lower)) {
                if ui.selectable_label(option == value, option).clicked() {
                    *value = option.clone();
                    changed = true;
                }
            }
        });
    ui.data_mut(|d| d.insert_temp(filter_id, filter));
    changed
}

/// Combo for an optional name
pub fn opt_ref_combo(
    ui: &mut Ui,
    id: impl std::hash::Hash + std::fmt::Debug,
    value: &mut Option<String>,
    options: &[String],
) -> bool {
    let mut changed = false;
    let text = match value {
        None => RichText::new("None").weak(),
        Some(v) if options.contains(v) => RichText::new(v.as_str()),
        Some(v) => RichText::new(format!("⚠ {v}")).color(RED),
    };
    egui::ComboBox::from_id_salt(ui.id().with(id))
        .selected_text(text)
        .width(220.0)
        .height(400.0)
        .show_ui(ui, |ui| {
            if ui.selectable_label(value.is_none(), "None").clicked() {
                *value = None;
                changed = true;
            }
            for option in options {
                if ui
                    .selectable_label(value.as_ref() == Some(option), option)
                    .clicked()
                {
                    *value = Some(option.clone());
                    changed = true;
                }
            }
        });
    changed
}

/// List of names, each picked among `options`; `free` permits typing new values
pub fn ref_list(
    ui: &mut Ui,
    id: &str,
    values: &mut Vec<String>,
    options: &[String],
    free: bool,
    mut extra: impl FnMut(&mut Ui, &str),
) -> bool {
    let mut changed = false;
    let mut remove = None;
    let mut swap = None;
    for (i, value) in values.iter_mut().enumerate() {
        ui.horizontal(|ui| {
            if free {
                let color = if options.contains(value) { None } else { Some(ORANGE) };
                let mut edit = egui::TextEdit::singleline(value).desired_width(160.0);
                if let Some(color) = color {
                    edit = edit.text_color(color);
                }
                changed |= ui.add(edit).changed();
            }
            changed |= ref_combo(ui, (id, i), value, options);
            if ui.small_button("⏶").clicked() && i > 0 {
                swap = Some((i - 1, i));
            }
            if ui.small_button("🗙").on_hover_text("Remove").clicked() {
                remove = Some(i);
            }
            extra(ui, value);
        });
    }
    if let Some(i) = remove {
        values.remove(i);
        changed = true;
    }
    if let Some((a, b)) = swap {
        values.swap(a, b);
        changed = true;
    }
    let mut new = String::new();
    ui.horizontal(|ui| {
        ui.label("➕");
        if ref_combo(ui, (id, "add"), &mut new, options) {
            values.push(new.clone());
            changed = true;
        }
    });
    changed
}

macro_rules! drag {
    ($ui:expr, $label:expr, $value:expr, $speed:expr, $range:expr, $suffix:expr) => {{
        $ui.label($label);
        let r = $ui.add(
            egui::DragValue::new($value)
                .speed($speed)
                .range($range)
                .suffix($suffix),
        );
        $ui.end_row();
        r.changed()
    }};
}
pub(crate) use drag;

pub fn meters(ui: &mut Ui, label: &str, v: &mut crate::model::Meters) -> bool {
    drag!(ui, label, &mut v.0, 0.05, 0.0..=10_000.0, " m")
}
pub fn seconds(ui: &mut Ui, label: &str, v: &mut crate::model::Seconds) -> bool {
    drag!(ui, label, &mut v.0, 0.05, 0.0..=10_000.0, " s")
}
pub fn meters_seconds(ui: &mut Ui, label: &str, v: &mut crate::model::MetersSeconds) -> bool {
    drag!(ui, label, &mut v.0, 1.0, 0.0..=10_000.0, " m/s")
}
pub fn degrees_seconds(ui: &mut Ui, label: &str, v: &mut crate::model::DegreesPerSeconds) -> bool {
    drag!(ui, label, &mut v.0, 0.5, 0.0..=3600.0, " °/s")
}
pub fn grams(ui: &mut Ui, label: &str, v: &mut crate::model::Grams) -> bool {
    ui.label(label);
    let r = ui.add(egui::DragValue::new(&mut v.0).speed(10).range(0..=1_000_000).suffix(" g"));
    ui.label(format!("{:.2} kg", v.0 as f32 / 1000.0));
    ui.end_row();
    r.changed()
}
pub fn ratio(ui: &mut Ui, label: &str, v: &mut f32) -> bool {
    ui.label(label);
    let r = ui.add(egui::Slider::new(v, 0.0..=1.0).step_by(0.005));
    ui.end_row();
    r.changed()
}
pub fn text(ui: &mut Ui, label: &str, v: &mut String) -> bool {
    ui.label(label);
    let r = ui.add(egui::TextEdit::singleline(v).desired_width(280.0));
    ui.end_row();
    r.changed()
}

/// Draw explosion radiuses as concentric circles
pub fn explosion_diagram(ui: &mut Ui, circles: &[(&str, f32, Color32)]) {
    let max = circles.iter().map(|c| c.1).fold(1.0_f32, f32::max);
    let size = 220.0;
    ui.horizontal(|ui| {
        let (rect, _) = ui.allocate_exact_size(egui::vec2(size, size), egui::Sense::hover());
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 4.0, Color32::from_gray(25));
        let center = rect.center();
        let mut sorted: Vec<_> = circles.to_vec();
        sorted.sort_by(|a, b| b.1.total_cmp(&a.1));
        for (_, radius, color) in &sorted {
            let r = radius / max * (size / 2.0 - 4.0);
            painter.circle(
                center,
                r,
                color.gamma_multiply(0.25),
                egui::Stroke::new(1.5, *color),
            );
        }
        painter.circle_filled(center, 2.0, Color32::WHITE);
        ui.vertical(|ui| {
            for (label, radius, color) in circles {
                ui.colored_label(*color, format!("■ {label}: {radius} m"));
            }
            ui.weak(format!("Scale: diagram radius = {max} m"));
        });
    });
}
