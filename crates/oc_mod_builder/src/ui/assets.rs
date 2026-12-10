//! Sounds browser, sprites viewer and illustrations editor

use eframe::egui::{self, Align2, Color32, FontId, Sense, Stroke, Ui, vec2};

use super::widgets::{Cx, GREEN, ORANGE, RED};
use crate::{
    model::{ILLUSTRATIONS_PNG, ModProject, SpriteSheet, SpriteSheetExt, VEHICLE_COLUMNS, VEHICLES_PNG, Vehicle},
    validate::{Category, ItemRef, sound_usages},
};

// ---------------------------------------------------------------------------------------------
// Sounds
// ---------------------------------------------------------------------------------------------

#[derive(Default)]
pub struct SoundsState {
    pub filter: String,
    pub only_unused: bool,
    pub rename_from: String,
    pub rename_to: String,
    pub message: Option<String>,
}

pub fn sounds(ui: &mut Ui, p: &mut ModProject, state: &mut SoundsState, cx: &mut Cx) {
    ui.heading("🔊 Sounds");
    let Some(dir) = cx.sounds_dir.clone() else {
        ui.colored_label(ORANGE, "Save the mod to a directory to manage its sounds/ folder");
        return;
    };
    ui.horizontal(|ui| {
        ui.label(format!("{} files in {}", p.sounds.len(), dir.display()));
        if ui.button("📂 Open folder").clicked() {
            let _ = std::process::Command::new("xdg-open").arg(&dir).spawn();
        }
    });
    ui.horizontal(|ui| {
        ui.add(egui::TextEdit::singleline(&mut state.filter).hint_text("🔍 filter"));
        ui.checkbox(&mut state.only_unused, "Only unused");
        let mut volume = cx.audio.volume;
        if ui.add(egui::Slider::new(&mut volume, 0.0..=1.0).text("volume")).changed() {
            cx.audio.set_volume(volume);
        }
        if ui.button("■ Stop").clicked() {
            cx.audio.stop();
        }
    });
    ui.weak("Copy .ogg/.wav/.flac/.mp3 files into the sounds folder then use \"Reload assets\".");
    ui.horizontal(|ui| {
        ui.label("Rename sound file (and every reference):");
        let sounds = p.sounds.clone();
        super::widgets::ref_combo(ui, "rename_from", &mut state.rename_from, &sounds);
        ui.label("➡");
        ui.add(egui::TextEdit::singleline(&mut state.rename_to).desired_width(200.0));
        let valid = !state.rename_from.is_empty()
            && !state.rename_to.trim().is_empty()
            && !p.sounds.contains(&state.rename_to);
        if ui.add_enabled(valid, egui::Button::new("Rename")).clicked() {
            let from = state.rename_from.clone();
            let to = state.rename_to.trim().to_string();
            match std::fs::rename(dir.join(&from), dir.join(&to)) {
                Ok(()) => {
                    let n = crate::ops::rename_sound(p, &from, &to);
                    p.refresh_assets();
                    state.message = Some(format!("Renamed {from} ➡ {to} ({n} references updated, save the mod!)"));
                    state.rename_from.clear();
                    state.rename_to.clear();
                }
                Err(e) => state.message = Some(format!("Rename failed: {e}")),
            }
        }
    });
    if let Some(message) = &state.message {
        ui.colored_label(ORANGE, message);
    }
    ui.separator();
    let usages = sound_usages(p);
    let p = &*p;
    let filter = state.filter.to_lowercase();
    egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
        egui::Grid::new("sounds_grid")
            .num_columns(4)
            .striped(true)
            .spacing([10.0, 4.0])
            .show(ui, |ui| {
                ui.strong("");
                ui.strong("File");
                ui.strong("Duration");
                ui.strong("Used by");
                ui.end_row();
                for sound in &p.sounds {
                    if !sound.to_lowercase().contains(&filter) {
                        continue;
                    }
                    let used = usages.get(sound);
                    if state.only_unused && used.is_some() {
                        continue;
                    }
                    cx.play_button(ui, sound);
                    if used.is_some() {
                        ui.label(sound);
                    } else {
                        ui.colored_label(Color32::GRAY, sound).on_hover_text("Not used");
                    }
                    let response = ui.weak("…");
                    if (response.hovered() || cx.audio.is_playing(sound))
                        && let Some(d) = cx.audio.duration(&dir, sound)
                    {
                        {
                            ui.painter().text(
                                response.rect.left_center(),
                                Align2::LEFT_CENTER,
                                format!("{:.2} s", d.as_secs_f32()),
                                FontId::proportional(12.0),
                                GREEN,
                            );
                        }
                    }
                    ui.horizontal_wrapped(|ui| match used {
                        None => {
                            ui.weak("unused");
                        }
                        Some(list) => {
                            for (item, owner) in list {
                                if ui.link(format!("{} {owner}", item.category.icon())).clicked() {
                                    *cx.goto = Some(*item);
                                }
                            }
                        }
                    });
                    ui.end_row();
                }
            });
    });
    // Unknown referenced sounds
    let missing: Vec<&String> = usages.keys().filter(|s| !p.sounds.contains(s)).collect();
    if !missing.is_empty() {
        ui.separator();
        ui.colored_label(RED, format!("Referenced but missing sounds: {missing:?}"));
    }
}

// ---------------------------------------------------------------------------------------------
// Sprites
// ---------------------------------------------------------------------------------------------

#[derive(PartialEq, Clone, Copy)]
pub enum Overlay {
    None,
    Grid,
    Squads,
    Individuals,
    Vehicles,
}

pub struct SpritesState {
    pub selected: Option<String>,
    pub zoom: f32,
    pub overlay: Overlay,
    pub cell: [u32; 2],
    pub background: Color32,
}

impl Default for SpritesState {
    fn default() -> Self {
        Self {
            selected: None,
            zoom: 1.0,
            overlay: Overlay::None,
            cell: [32, 32],
            background: Color32::from_gray(40),
        }
    }
}

pub fn sprites(ui: &mut Ui, p: &ModProject, state: &mut SpritesState, cx: &mut Cx) {
    let Some(dir) = cx.sprites_dir.clone() else {
        ui.colored_label(ORANGE, "Save the mod to a directory to see its sprites/ folder");
        return;
    };
    egui::Panel::left("sprite_files")
        .resizable(true)
        .default_size(200.0)
        .show(ui, |ui| {
            ui.strong(format!("sprites/ ({})", p.sprites.len()));
            if ui.button("📂 Open folder").clicked() {
                let _ = std::process::Command::new("xdg-open").arg(&dir).spawn();
            }
            egui::ScrollArea::vertical().show(ui, |ui| {
                for file in &p.sprites {
                    let selected = state.selected.as_ref() == Some(file);
                    if ui.selectable_label(selected, file).clicked() {
                        state.selected = Some(file.clone());
                        state.overlay = match file.as_str() {
                            ILLUSTRATIONS_PNG => Overlay::Squads,
                            VEHICLES_PNG => Overlay::Vehicles,
                            _ => Overlay::None,
                        };
                    }
                }
            });
        });
    let Some(file) = state.selected.clone() else {
        ui.label("Select a sprite file");
        return;
    };
    let path = dir.join(&file);
    let tex = match cx.textures.get(ui.ctx(), &path) {
        Ok(tex) => tex,
        Err(e) => {
            ui.colored_label(RED, e);
            return;
        }
    };
    let [w, h] = tex.size();
    ui.horizontal_wrapped(|ui| {
        ui.strong(&file);
        ui.label(format!("{w}×{h} px"));
        ui.add(egui::Slider::new(&mut state.zoom, 0.25..=8.0).logarithmic(true).text("zoom"));
        ui.label("overlay");
        ui.selectable_value(&mut state.overlay, Overlay::None, "none");
        ui.selectable_value(&mut state.overlay, Overlay::Grid, "grid");
        ui.selectable_value(&mut state.overlay, Overlay::Squads, "squad illustrations");
        ui.selectable_value(&mut state.overlay, Overlay::Individuals, "individual illustrations");
        ui.selectable_value(&mut state.overlay, Overlay::Vehicles, "vehicles");
        if state.overlay == Overlay::Grid {
            ui.add(egui::DragValue::new(&mut state.cell[0]).range(1..=4096).prefix("w "));
            ui.add(egui::DragValue::new(&mut state.cell[1]).range(1..=4096).prefix("h "));
        }
        ui.label("bg");
        ui.color_edit_button_srgba(&mut state.background);
    });
    ui.separator();

    // Cells: (rect in px, label)
    let mut cells: Vec<((u32, u32, u32, u32), String)> = vec![];
    match state.overlay {
        Overlay::None => {}
        Overlay::Grid => {
            let [cw, ch] = state.cell;
            for row in 0..(h as u32).div_ceil(ch) {
                for col in 0..(w as u32).div_ceil(cw) {
                    cells.push(((col * cw, row * ch, cw, ch), format!("col {col}, row {row}")));
                }
            }
        }
        Overlay::Squads | Overlay::Individuals => {
            let sheet = if state.overlay == Overlay::Squads {
                &p.illustrations.ingame_squads
            } else {
                &p.illustrations.ingame_individuals
            };
            for (i, name) in sheet.sprites.iter().enumerate() {
                cells.push((sheet.rect(i), name.clone()));
            }
        }
        Overlay::Vehicles => {
            let frame = w as u32 / VEHICLE_COLUMNS;
            let rows = h as u32 / frame.max(1);
            let names = ["chassis", "chassis shadow", "turret", "turret shadow"];
            for row in 0..rows {
                let vehicles: Vec<&Vehicle> = p.vehicles.iter().filter(|v| v.row as u32 == row).collect();
                let vehicle = if vehicles.is_empty() {
                    "unused row".to_string()
                } else {
                    vehicles.iter().map(|v| v.name.as_str()).collect::<Vec<_>>().join(", ")
                };
                for (col, label) in names.iter().enumerate() {
                    cells.push((
                        (col as u32 * frame, row * frame, frame, frame),
                        format!("row {row}: {vehicle} ({label})"),
                    ));
                }
            }
        }
    }

    egui::ScrollArea::both().auto_shrink([false, false]).show(ui, |ui| {
        let size = vec2(w as f32, h as f32) * state.zoom;
        let (rect, response) = ui.allocate_exact_size(size, Sense::click());
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 0.0, state.background);
        painter.image(
            tex.id(),
            rect,
            egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
            Color32::WHITE,
        );
        let to_screen = |x: u32, y: u32| rect.min + vec2(x as f32, y as f32) * state.zoom;
        let hover = response.hover_pos();
        let mut hovered_label = None;
        for ((x, y, cw, ch), label) in &cells {
            let r = egui::Rect::from_min_max(to_screen(*x, *y), to_screen(x + cw, y + ch));
            let is_hover = hover.is_some_and(|p| r.contains(p));
            painter.rect_stroke(
                r,
                0.0,
                Stroke::new(if is_hover { 2.0 } else { 1.0 }, if is_hover { Color32::YELLOW } else { Color32::from_rgba_unmultiplied(0, 255, 255, 90) }),
                egui::StrokeKind::Inside,
            );
            if state.zoom >= 1.5 && state.overlay != Overlay::Grid {
                painter.text(
                    r.left_top() + vec2(2.0, 1.0),
                    Align2::LEFT_TOP,
                    label,
                    FontId::proportional(9.0),
                    Color32::from_rgba_unmultiplied(255, 255, 255, 200),
                );
            }
            if is_hover {
                hovered_label = Some(format!("{label}\n{x},{y} {cw}×{ch}"));
            }
        }
        if let Some(pos) = hover {
            let px = ((pos - rect.min) / state.zoom).floor();
            let text = match hovered_label {
                Some(label) => format!("{label}\npixel {},{}", px.x, px.y),
                None => format!("pixel {},{}", px.x, px.y),
            };
            response.on_hover_text_at_pointer(text);
        }
    });
}

// ---------------------------------------------------------------------------------------------
// Illustrations
// ---------------------------------------------------------------------------------------------

#[derive(Default)]
pub struct IllustrationsState {
    pub new_name: [String; 2],
}

pub fn illustrations(ui: &mut Ui, p: &mut ModProject, state: &mut IllustrationsState, cx: &mut Cx) {
    ui.heading("🖼 Illustrations (illustrations.ron ➡ sprites/illustrations.png)");
    ui.label(
        "Sprites are read from a sheet: sprite i is at (start_x + (i % columns) × width, \
         start_y + (i / columns) × height). A \"default\" sprite is required.",
    );
    let usage = illustration_usages(p);
    let path = cx.sprites_dir.as_ref().map(|d| d.join(ILLUSTRATIONS_PNG));
    ui.columns(2, |cols| {
        for (col, (title, squad)) in [("Squads (ingame_squads)", true), ("Individuals (ingame_individuals)", false)]
            .into_iter()
            .enumerate()
        {
            let ui = &mut cols[col];
            ui.push_id(col, |ui| {
                ui.strong(title);
                let sheet = if squad {
                    &mut p.illustrations.ingame_squads
                } else {
                    &mut p.illustrations.ingame_individuals
                };
                sheet_editor(ui, sheet);
                ui.horizontal(|ui| {
                    ui.add(egui::TextEdit::singleline(&mut state.new_name[col]).hint_text("new sprite name"));
                    if ui.button("➕ Add").clicked() && !state.new_name[col].trim().is_empty() {
                        sheet.sprites.push(state.new_name[col].trim().to_string());
                        state.new_name[col].clear();
                    }
                });
                let sheet_copy = sheet.clone();
                let mut remove = None;
                let mut swap = None;
                egui::ScrollArea::vertical().id_salt("sprites").max_height(600.0).show(ui, |ui| {
                    for (i, name) in sheet.sprites.iter_mut().enumerate() {
                        ui.horizontal(|ui| {
                            if let Some(path) = &path {
                                super::widgets::sprite(ui, cx.textures, path, sheet_copy.rect(i), if squad { 40.0 } else { 30.0 });
                            }
                            ui.label(format!("{i:>2}"));
                            ui.add(egui::TextEdit::singleline(name).desired_width(150.0));
                            if ui.small_button("⏶").clicked() && i > 0 {
                                swap = Some((i - 1, i));
                            }
                            if ui.small_button("⏷").clicked() {
                                swap = Some((i, i + 1));
                            }
                            if ui.small_button("🗙").clicked() {
                                remove = Some(i);
                            }
                            let users = usage.get(&(squad, name.clone())).cloned().unwrap_or_default();
                            if users.is_empty() {
                                ui.weak("unused");
                            } else {
                                ui.menu_button(format!("{} users", users.len()), |ui| {
                                    for (item, label) in users {
                                        if ui.link(label).clicked() {
                                            *cx.goto = Some(item);
                                        }
                                    }
                                });
                            }
                        });
                    }
                });
                if let Some(i) = remove {
                    sheet.sprites.remove(i);
                }
                if let Some((a, b)) = swap
                    && b < sheet.sprites.len()
                {
                    sheet.sprites.swap(a, b);
                }
            });
        }
    });
}

fn sheet_editor(ui: &mut Ui, sheet: &mut SpriteSheet) {
    egui::Grid::new("sheet").num_columns(4).show(ui, |ui| {
        ui.label("start x");
        ui.add(egui::DragValue::new(&mut sheet.start_x));
        ui.label("start y");
        ui.add(egui::DragValue::new(&mut sheet.start_y));
        ui.end_row();
        ui.label("sprite width");
        ui.add(egui::DragValue::new(&mut sheet.sprite_width).range(1..=1024));
        ui.label("sprite height");
        ui.add(egui::DragValue::new(&mut sheet.sprite_height).range(1..=1024));
        ui.end_row();
        ui.label("columns");
        ui.add(egui::DragValue::new(&mut sheet.columns).range(1..=256));
        ui.end_row();
    });
}

fn illustration_usages(p: &ModProject) -> std::collections::HashMap<(bool, String), Vec<(ItemRef, String)>> {
    let mut map: std::collections::HashMap<(bool, String), Vec<(ItemRef, String)>> = Default::default();
    for (i, s) in p.squads.iter().enumerate() {
        let item = ItemRef {
            category: Category::Squads,
            index: i,
        };
        map.entry((true, s.illustration.clone()))
            .or_default()
            .push((item, s.label.clone()));
        for ind in &s.individuals {
            map.entry((false, ind.illustration.clone()))
                .or_default()
                .push((item, s.label.clone()));
        }
    }
    for list in map.values_mut() {
        list.dedup();
    }
    map
}
