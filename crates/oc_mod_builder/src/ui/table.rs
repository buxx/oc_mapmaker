//! Editable comparison tables (balancing)

use eframe::egui::{self, DragValue, Ui};

use crate::{
    model::{MagazineExt, ModProject, WEAPON_TYPES, WeaponExt},
    validate::{Category, ItemRef},
};

pub fn has_table(category: Category) -> bool {
    matches!(
        category,
        Category::Weapons
            | Category::Vehicles
            | Category::Shells
            | Category::Magazines
            | Category::Natures
            | Category::Grenades
    )
}

fn header(ui: &mut Ui, columns: &[&str]) {
    for c in columns {
        ui.strong(*c);
    }
    ui.end_row();
}

fn name_link(ui: &mut Ui, name: &str, item: ItemRef, goto: &mut Option<ItemRef>) {
    if ui.link(name).clicked() {
        *goto = Some(item);
    }
}

pub fn show(ui: &mut Ui, p: &mut ModProject, category: Category, goto: &mut Option<ItemRef>) {
    let item = |index| ItemRef { category, index };
    egui::ScrollArea::both().auto_shrink([false, false]).show(ui, |ui| {
        egui::Grid::new(("table", category))
            .striped(true)
            .spacing([14.0, 4.0])
            .show(ui, |ui| match category {
                Category::Weapons => {
                    header(
                        ui,
                        &[
                            "Name", "Kind", "Interval (s)", "Velocity (m/s)", "Reload (s)", "Aim (s)",
                            "Inaccuracy", "Range (m)", "Weight (g)", "Magazine", "Rounds/min*",
                        ],
                    );
                    let magazines = p.magazines.clone();
                    for (i, w) in p.weapons.iter_mut().enumerate() {
                        name_link(ui, &w.gun().name.clone(), item(i), goto);
                        let mut type_ = w.weapon_type();
                        egui::ComboBox::from_id_salt(("kind", i))
                            .selected_text(format!("{type_:?}"))
                            .show_ui(ui, |ui| {
                                for k in WEAPON_TYPES {
                                    ui.selectable_value(&mut type_, k, format!("{k:?}"));
                                }
                            });
                        if type_ != w.weapon_type() {
                            w.set_weapon_type(type_);
                        }
                        let g = w.gun_mut();
                        ui.add(DragValue::new(&mut g.interval.0).speed(0.01).range(0.0..=100.0));
                        ui.add(DragValue::new(&mut g.velocity.0).speed(1.0).range(0.0..=5000.0));
                        ui.add(DragValue::new(&mut g.reload.0).speed(0.05).range(0.0..=100.0));
                        ui.add(DragValue::new(&mut g.aim.0).speed(0.05).range(0.0..=100.0));
                        ui.add(DragValue::new(&mut g.inaccuracy).speed(0.005).range(0.0..=1.0));
                        match &mut g.range {
                            Some(r) => {
                                ui.add(DragValue::new(&mut r.0).speed(1.0).range(0.0..=10_000.0));
                            }
                            None => {
                                ui.weak("∞");
                            }
                        }
                        ui.add(DragValue::new(&mut g.weight.0).speed(10).range(0..=1_000_000));
                        let capacity = g
                            .magazines
                            .first()
                            .and_then(|m| magazines.iter().find(|x| &x.data().name == m))
                            .map(|m| m.data().capacity as f32);
                        match capacity {
                            Some(c) => {
                                ui.label(format!("{c}"));
                                // Sustained rate including reloads (1 round per shot interval)
                                let cycle = c * g.interval.0 + g.reload.0;
                                ui.label(format!("{:.0}", c / cycle.max(0.01) * 60.0));
                            }
                            None => {
                                ui.weak("-");
                                ui.weak("-");
                            }
                        }
                        ui.end_row();
                    }
                }
                Category::Vehicles => {
                    header(
                        ui,
                        &[
                            "Name", "Row", "Width", "Length", "Height", "Speed", "Chassis °/s",
                            "Turret °/s", "Reload", "Aim", "Inaccuracy", "Armor",
                        ],
                    );
                    for (i, v) in p.vehicles.iter_mut().enumerate() {
                        name_link(ui, &v.name, item(i), goto);
                        ui.add(DragValue::new(&mut v.row));
                        ui.add(DragValue::new(&mut v.size.0.0).speed(0.05));
                        ui.add(DragValue::new(&mut v.size.1.0).speed(0.05));
                        ui.add(DragValue::new(&mut v.height.0).speed(0.05));
                        ui.add(DragValue::new(&mut v.speed.0).speed(0.1));
                        ui.add(DragValue::new(&mut v.chassis_rotation_speed.0).speed(0.5));
                        ui.add(DragValue::new(&mut v.turret_rotation_speed.0).speed(0.5));
                        ui.add(DragValue::new(&mut v.reload_duration.0).speed(0.1));
                        ui.add(DragValue::new(&mut v.aim_duration.0).speed(0.1));
                        ui.add(DragValue::new(&mut v.inaccuracy).speed(0.005).range(0.0..=1.0));
                        ui.add(DragValue::new(&mut v.penetration_resistance).speed(0.005).range(0.0..=1.0));
                        ui.end_row();
                    }
                }
                Category::Shells => {
                    header(
                        ui,
                        &[
                            "Name", "Velocity", "Kill", "Stunned", "Shrapnel", "Suppress",
                            "Destruction", "Destr. force", "Shrapnels", "Penetration",
                        ],
                    );
                    for (i, s) in p.shells.iter_mut().enumerate() {
                        name_link(ui, &s.name, item(i), goto);
                        ui.add(DragValue::new(&mut s.velocity.0).speed(1.0));
                        ui.add(DragValue::new(&mut s.kill_rayon.0).speed(0.1));
                        ui.add(DragValue::new(&mut s.stunned_rayon.0).speed(0.1));
                        ui.add(DragValue::new(&mut s.shrapnel_rayon.0).speed(0.1));
                        ui.add(DragValue::new(&mut s.suppress_rayon.0).speed(0.1));
                        ui.add(DragValue::new(&mut s.destruction_rayon.0).speed(0.1));
                        ui.add(DragValue::new(&mut s.destruction_force).speed(0.005).range(0.0..=1.0));
                        ui.add(DragValue::new(&mut s.shrapnel_quantity));
                        ui.add(DragValue::new(&mut s.penetration_force).speed(0.005).range(0.0..=1.0));
                        ui.end_row();
                    }
                }
                Category::Magazines => {
                    header(ui, &["Name", "Kind", "Capacity", "Weight (g)", "g/round", "Accept"]);
                    for (i, m) in p.magazines.iter_mut().enumerate() {
                        name_link(ui, &m.data().name.clone(), item(i), goto);
                        ui.label(format!("{:?}", m.magazine_type()));
                        let data = m.data_mut();
                        ui.add(DragValue::new(&mut data.capacity));
                        ui.add(DragValue::new(&mut data.weight.0).speed(5));
                        ui.label(format!(
                            "{:.1}",
                            data.weight.0 as f32 / data.capacity.max(1) as f32
                        ));
                        ui.label(data.accept.join(", "));
                        ui.end_row();
                    }
                }
                Category::Grenades => {
                    header(ui, &["Name", "Nature", "Blast", "Shrapnel", "Suppress", "Shrapnels", "Smoke (s)"]);
                    for (i, g) in p.grenades.iter_mut().enumerate() {
                        name_link(ui, &g.name, item(i), goto);
                        ui.label(format!("{:?}", g.nature));
                        ui.add(DragValue::new(&mut g.blast_rayon.0).speed(0.1));
                        ui.add(DragValue::new(&mut g.shrapnel_rayon.0).speed(0.1));
                        ui.add(DragValue::new(&mut g.suppress_rayon.0).speed(0.1));
                        ui.add(DragValue::new(&mut g.shrapnel_quantity));
                        ui.add(DragValue::new(&mut g.smoke_duration.0).speed(0.5));
                        ui.end_row();
                    }
                }
                Category::Natures => {
                    header(
                        ui,
                        &[
                            "Name", "Opacity", "Z (m)", "Crawl bonus", "Hide bonus", "Hiding save",
                            "Destr. resist.", "Penetr. resist.", "Deny", "Impact", "Crater",
                        ],
                    );
                    for (i, n) in p.natures.iter_mut().enumerate() {
                        name_link(ui, &n.name, item(i), goto);
                        ui.add(DragValue::new(&mut n.opacity).speed(0.005).range(0.0..=1.0));
                        ui.add(DragValue::new(&mut n.z.0).speed(0.05));
                        ui.add(DragValue::new(&mut n.crawling_opacity_bonus).speed(0.005).range(0.0..=1.0));
                        ui.add(DragValue::new(&mut n.hiding_opacity_bonus).speed(0.005).range(0.0..=1.0));
                        ui.add(DragValue::new(&mut n.hiding_save).speed(0.005).range(0.0..=1.0));
                        ui.add(DragValue::new(&mut n.destruction_resistance).speed(0.005).range(0.0..=1.0));
                        ui.add(DragValue::new(&mut n.penetration_resistance).speed(0.005).range(0.0..=1.0));
                        ui.label(format!("{:?}", n.deny));
                        ui.label(format!("{:?}", n.impact));
                        ui.label(format!("{:?}", n.crater));
                        ui.end_row();
                    }
                }
                _ => {}
            });
        if category == Category::Weapons {
            ui.weak("* sustained rate with the first magazine: capacity / (capacity × interval + reload)");
        }
    });
}
