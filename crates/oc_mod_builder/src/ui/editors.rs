//! Per item editors (editing `oc_mod` raw types)

use eframe::egui::{self, Color32, RichText, Ui};

use super::widgets::{
    self, BLUE, Cx, GREEN, ORANGE, RED, degrees_seconds, drag, explosion_diagram, grams, meters,
    meters_seconds, opt_ref_combo, ratio, ref_combo, ref_list, seconds, text,
};
use crate::{
    model::*,
    validate::{Category, ItemRef},
};

fn grid(ui: &mut Ui, id: &str, add: impl FnOnce(&mut Ui)) {
    egui::Grid::new(id)
        .num_columns(2)
        .spacing([12.0, 6.0])
        .striped(true)
        .show(ui, add);
}

fn enum_combo<T: PartialEq + Copy + std::fmt::Debug>(
    ui: &mut Ui,
    id: &str,
    value: &mut T,
    all: &[T],
) {
    egui::ComboBox::from_id_salt(ui.id().with(id))
        .selected_text(format!("{value:?}"))
        .show_ui(ui, |ui| {
            for v in all {
                ui.selectable_value(value, *v, format!("{v:?}"));
            }
        });
}

// ---------------------------------------------------------------------------------------------

pub fn mod_ron(ui: &mut Ui, m: &mut ModRon, cx: &mut Cx) {
    ui.heading("⚙ Mod (mod.ron)");
    grid(ui, "mod", |ui| {
        text(ui, "Name", &mut m.name);
        drag!(ui, "Version", &mut m.version, 1, 0..=u32::MAX, "");
        text(ui, "Side A name", &mut m.a_name);
        ui.label("Side A color");
        ui.color_edit_button_srgb(&mut m.a_color);
        ui.end_row();
        text(ui, "Side B name", &mut m.b_name);
        ui.label("Side B color");
        ui.color_edit_button_srgb(&mut m.b_color);
        ui.end_row();
        meters(
            ui,
            "Human default stand up fire height",
            &mut m.human_default_stand_up_fire_meters,
        );
    });
    ui.horizontal(|ui| {
        let a = Color32::from_rgb(m.a_color[0], m.a_color[1], m.a_color[2]);
        let b = Color32::from_rgb(m.b_color[0], m.b_color[1], m.b_color[2]);
        ui.label(RichText::new(format!("■ {}", m.a_name)).color(a).strong().size(18.0));
        ui.label(RichText::new("vs").size(18.0));
        ui.label(RichText::new(format!("■ {}", m.b_name)).color(b).strong().size(18.0));
    });
    ui.add_space(8.0);
    ui.heading("🔊 Sound groups");
    let g = &mut m.sound_groups_names;
    egui::Grid::new("groups")
        .num_columns(2)
        .striped(true)
        .spacing([12.0, 6.0])
        .show(ui, |ui| {
            for (label, help, list) in [
                ("die", "Played when an individual dies", &mut g.die),
                ("bullet_impact_ground", "Bullet hits a Ground nature", &mut g.bullet_impact_ground),
                ("bullet_wall_impact", "Bullet hits a Wall nature", &mut g.bullet_wall_impact),
                ("bullet_metal_impact", "Bullet hits a Metal nature", &mut g.bullet_metal_impact),
                ("unpin_grenade", "Grenade unpin", &mut g.unpin_grenade),
                ("ambient", "Background ambient loops", &mut g.ambient),
            ] {
                ui.label(label).on_hover_text(help);
                cx.sound_list(ui, label, list);
                ui.end_row();
            }
            for (label, one) in [
                ("main_click", &mut g.main_click),
                ("secondary_click", &mut g.secondary_click),
                ("deployment_start", &mut g.deployment_start),
                ("fight_start", &mut g.fight_start),
            ] {
                ui.label(label);
                cx.sound_option(ui, label, one);
                ui.end_row();
            }
        });
}

// ---------------------------------------------------------------------------------------------

pub fn nature(ui: &mut Ui, n: &mut Nature, cx: &mut Cx, item: ItemRef) {
    ui.heading(format!("🌲 Nature: {}", n.name));
    grid(ui, "nature", |ui| {
        text(ui, "Name", &mut n.name);
        ratio(ui, "Opacity", &mut n.opacity);
        meters(ui, "Height (z)", &mut n.z);
        ui.label("Deny");
        ui.horizontal(|ui| {
            for kind in MATERIAL_KINDS {
                let mut denied = n.deny.contains(&kind);
                if ui.checkbox(&mut denied, format!("{kind:?}")).changed() {
                    if denied {
                        n.deny.push(kind);
                    } else {
                        n.deny.retain(|k| *k != kind);
                    }
                }
            }
        });
        ui.end_row();
        ratio(ui, "Crawling opacity bonus", &mut n.crawling_opacity_bonus);
        ratio(ui, "Hiding opacity bonus", &mut n.hiding_opacity_bonus);
        ratio(ui, "Hiding save", &mut n.hiding_save);
        ui.label("Movement (individual)");
        ui.horizontal(|ui| {
            let movement = &mut n.movement.individual;
            enum_combo(
                ui,
                "force",
                &mut movement.force,
                &[
                    MovementForce::None,
                    MovementForce::Walk,
                    MovementForce::Run,
                    MovementForce::Sneak,
                ],
            );
            ui.label("factor");
            ui.add(egui::DragValue::new(&mut movement.factor).speed(0.01).range(0.0..=2.0));
        });
        ui.end_row();
        ui.label("Projectile interception");
        ui.horizontal(|ui| {
            let current = match n.intercept.projectile {
                Interception::Never => None,
                Interception::Probability(p) => Some(p),
            };
            let mut enabled = current.is_some();
            ui.checkbox(&mut enabled, "probability");
            let next = if enabled {
                let mut v = current.unwrap_or(0.1);
                ui.add(egui::Slider::new(&mut v, 0.0..=1.0));
                Some(v)
            } else {
                None
            };
            if next != current {
                n.intercept.projectile = match next {
                    None => Interception::Never,
                    Some(v) => Interception::Probability(v),
                };
            }
        });
        ui.end_row();
        ui.label("Impact kind");
        enum_combo(
            ui,
            "impact",
            &mut n.impact,
            &[ImpactKind::Ground, ImpactKind::Wall, ImpactKind::Metal],
        );
        ui.end_row();
        ui.label("Crater");
        ui.horizontal(|ui| {
            for (label, value) in [
                ("None", None),
                ("Mud", Some(CraterType::Mud)),
                ("Concrete", Some(CraterType::Concrete)),
            ] {
                ui.radio_value(&mut n.crater, value, label);
            }
        });
        ui.end_row();
        ratio(ui, "Destruction resistance", &mut n.destruction_resistance);
        ui.label("Destroyed into");
        opt_ref_combo(
            ui,
            "destruction_alter",
            &mut n.destruction_alter,
            cx.names.of(Category::Natures),
        );
        ui.end_row();
        ui.label("Explosion protection");
        ui.checkbox(&mut n.explosion_protection, "");
        ui.end_row();
        ratio(ui, "Penetration resistance", &mut n.penetration_resistance);
        ui.label("Alters (debris kinds)").on_hover_text(
            "When an alteration of this kind happens on the map, this nature is used. Every alter \
             must be declared by at least one nature.",
        );
        ui.horizontal_wrapped(|ui| {
            for alter in alters() {
                let mut on = n.alters.contains(&alter);
                if ui.checkbox(&mut on, &alter).changed() {
                    if on {
                        n.alters.push(alter.clone());
                    } else {
                        n.alters.retain(|a| *a != alter);
                    }
                }
            }
        });
        ui.end_row();
    });
    ui.label(format!(
        "Hiding cover (opacity + hiding bonus + hiding save) = {:.2}",
        n.opacity + n.hiding_opacity_bonus + n.hiding_save
    ));
    cx.relations_section(ui, item);
}

// ---------------------------------------------------------------------------------------------

pub fn ammunition(ui: &mut Ui, a: &mut Ammunition, cx: &mut Cx, item: ItemRef) {
    ui.heading(format!("• Ammunition: {}", a.name()));
    grid(ui, "ammo", |ui| {
        ui.label("Kind");
        ui.horizontal(|ui| {
            let mut type_ = a.ammunition_type();
            ui.radio_value(&mut type_, AmmunitionType::Cartridge, "Cartridge");
            ui.radio_value(&mut type_, AmmunitionType::Warhead, "Warhead");
            a.set_ammunition_type(type_);
        });
        ui.end_row();
        text(ui, "Name", a.name_mut());
        ui.label("Model").on_hover_text(
            "Weapons (`amunitions`) and magazines (`accept`) reference ammunitions by model",
        );
        ui.horizontal(|ui| {
            let model = a.model_mut();
            ui.add(egui::TextEdit::singleline(model).desired_width(160.0));
            ref_combo(ui, "model", model, &cx.names.models);
        });
        ui.end_row();
        let shells = cx.names.of(Category::Shells).to_vec();
        if let Some(shell) = a.shell_name_mut() {
            ui.label("Shell (explosion)");
            ui.horizontal(|ui| {
                ref_combo(ui, "shell", shell, &shells);
                cx.link_name(ui, Category::Shells, &shell.clone());
            });
            ui.end_row();
        }
    });
    cx.relations_section(ui, item);
}

// ---------------------------------------------------------------------------------------------

pub fn magazine(ui: &mut Ui, m: &mut Magazine, cx: &mut Cx, item: ItemRef) {
    ui.heading(format!("☰ Magazine: {}", m.data().name));
    grid(ui, "magazine", |ui| {
        ui.label("Kind");
        ui.horizontal(|ui| {
            let mut type_ = m.magazine_type();
            ui.radio_value(&mut type_, MagazineType::Cartridge, "Cartridge")
                .on_hover_text("Magazine / clip / belt");
            ui.radio_value(&mut type_, MagazineType::Round, "Round")
                .on_hover_text("Single round loaded one by one (anti-tank)");
            if type_ != m.magazine_type() {
                m.set_magazine_type(type_);
            }
        });
        ui.end_row();
        let data = m.data_mut();
        text(ui, "Name", &mut data.name);
        drag!(ui, "Capacity", &mut data.capacity, 1, 0..=10_000, " rounds");
        grams(ui, "Weight (full)", &mut data.weight);
    });
    ui.add_space(6.0);
    ui.strong("Accepted ammunition models");
    let models = cx.names.models.clone();
    ref_list(ui, "accept", &mut m.data_mut().accept, &models, true, |_, _| {});
    cx.relations_section(ui, item);
}

// ---------------------------------------------------------------------------------------------

pub fn shell(ui: &mut Ui, s: &mut Shell, cx: &mut Cx, item: ItemRef) {
    ui.heading(format!("💥 Shell: {}", s.name));
    grid(ui, "shell", |ui| {
        text(ui, "Name", &mut s.name);
        meters_seconds(ui, "Velocity", &mut s.velocity);
        meters(ui, "Kill radius", &mut s.kill_rayon);
        meters(ui, "Stunned radius", &mut s.stunned_rayon);
        meters(ui, "Shrapnel radius", &mut s.shrapnel_rayon);
        meters(ui, "Suppress radius", &mut s.suppress_rayon);
        meters(ui, "Destruction radius", &mut s.destruction_rayon);
        ratio(ui, "Destruction force", &mut s.destruction_force);
        drag!(ui, "Shrapnel quantity", &mut s.shrapnel_quantity, 1, 0..=10_000, "");
        ratio(ui, "Penetration force", &mut s.penetration_force);
        ui.label("Explosion sounds");
        cx.sound_list(ui, "sounds", &mut s.sounds);
        ui.end_row();
    });
    explosion_diagram(
        ui,
        &[
            ("suppress", s.suppress_rayon.0, BLUE),
            ("shrapnel", s.shrapnel_rayon.0, ORANGE),
            ("stunned", s.stunned_rayon.0, Color32::YELLOW),
            ("destruction", s.destruction_rayon.0, Color32::from_rgb(180, 120, 255)),
            ("kill", s.kill_rayon.0, RED),
        ],
    );
    cx.relations_section(ui, item);
}

// ---------------------------------------------------------------------------------------------

pub fn weapon(
    ui: &mut Ui,
    w: &mut Weapon,
    cx: &mut Cx,
    item: ItemRef,
    magazines: &[Magazine],
    ammunitions: &[Ammunition],
) {
    ui.heading(format!("🔫 Weapon: {}", w.gun().name));
    let mut type_ = w.weapon_type();
    grid(ui, "weapon_kind", |ui| {
        ui.label("Kind");
        enum_combo(ui, "kind", &mut type_, &WEAPON_TYPES);
        ui.end_row();
    });
    if type_ != w.weapon_type() {
        w.set_weapon_type(type_);
    }
    let anti_tank = w.is_anti_tank();
    let gun = w.gun_mut();
    grid(ui, "weapon", |ui| {
        text(ui, "Name", &mut gun.name);
        seconds(ui, "Interval between shots", &mut gun.interval);
        meters_seconds(ui, "Projectile velocity", &mut gun.velocity);
        seconds(ui, "Reload duration", &mut gun.reload);
        ui.label("Reload sound");
        cx.sound_option(ui, "reload_sound", &mut gun.reload_sound);
        ui.end_row();
        seconds(ui, "Aim duration", &mut gun.aim);
        ratio(ui, "Inaccuracy", &mut gun.inaccuracy);
        ui.label("Range");
        ui.horizontal(|ui| {
            let mut limited = gun.range.is_some();
            ui.checkbox(&mut limited, "limited");
            if limited {
                let mut r = gun.range.unwrap_or(Meters(100.0));
                ui.add(egui::DragValue::new(&mut r.0).speed(1.0).range(0.0..=10_000.0).suffix(" m"));
                if gun.range != Some(r) {
                    gun.range = Some(r);
                }
            } else {
                gun.range = None;
                ui.weak("unlimited");
            }
        });
        ui.end_row();
        grams(ui, "Weight", &mut gun.weight);
    });
    if anti_tank {
        ui.colored_label(ORANGE, "Anti-tank weapon (give it with `anti_tank` in squads)");
    }

    ui.add_space(6.0);
    ui.strong("Ammunition models fired");
    let models = cx.names.models.clone();
    ref_list(ui, "amunitions", &mut gun.amunitions, &models, false, |ui, model| {
        let names: Vec<&str> = ammunitions
            .iter()
            .filter(|a| a.model() == model)
            .map(|a| a.name())
            .collect();
        ui.weak(format!("= {}", names.join(", ")));
    });

    ui.add_space(6.0);
    ui.strong("Magazines");
    let magazine_names = cx.names.of(Category::Magazines).to_vec();
    let fired = gun.amunitions.clone();
    ref_list(ui, "magazines", &mut gun.magazines, &magazine_names, false, |ui, name| {
        if let Some(m) = magazines.iter().find(|m| m.data().name == name) {
            let ok = m.data().accept.iter().any(|a| fired.contains(a));
            if ok {
                ui.colored_label(GREEN, format!("✔ {} rounds", m.data().capacity));
            } else {
                ui.colored_label(ORANGE, "⚠ accepts none of fired models");
            }
        }
    });
    let suggestions: Vec<&str> = magazines
        .iter()
        .filter(|m| m.data().accept.iter().any(|a| fired.contains(a)))
        .map(|m| m.data().name.as_str())
        .filter(|n| !gun.magazines.iter().any(|g| g == n))
        .collect();
    if !suggestions.is_empty() {
        ui.horizontal_wrapped(|ui| {
            ui.weak("Compatible magazines:");
            for s in suggestions {
                if ui.small_button(format!("➕ {s}")).clicked() {
                    gun.magazines.push(s.to_string());
                }
            }
        });
    }

    ui.add_space(6.0);
    ui.strong("Shot modes");
    let mut remove = None;
    for (i, shot) in gun.shots.iter_mut().enumerate() {
        egui::Frame::group(ui.style()).show(ui, |ui| {
            ui.horizontal(|ui| {
                let mut kind = shot.kind();
                enum_combo(ui, &format!("shot{i}"), &mut kind, &ShotKind::ALL);
                shot.set_kind(kind);
                if let Some(interval) = shot.interval_mut() {
                    ui.label("burst interval");
                    ui.add(
                        egui::DragValue::new(&mut interval.0)
                            .speed(0.01)
                            .range(0.0..=10.0)
                            .suffix(" s"),
                    );
                }
                if ui.small_button("🗙 remove mode").clicked() {
                    remove = Some(i);
                }
            });
            cx.sound_list(ui, &format!("shot_sounds{i}"), shot.sounds_mut());
        });
    }
    if let Some(i) = remove {
        gun.shots.remove(i);
    }
    if ui.button("➕ Add shot mode").clicked() {
        gun.shots
            .push(new_shot_mode(ShotKind::Single, Seconds(0.1), vec![]));
    }

    ui.add_space(6.0);
    ui.collapsing("🎨 Individual sprite sheet for this kind", |ui| {
        if let Some(dir) = cx.sprites_dir.clone() {
            let path = dir.join(weapon_sprite(type_));
            if let Ok(tex) = cx.textures.get(ui.ctx(), &path) {
                let [tw, th] = tex.size();
                widgets::sprite(ui, cx.textures, &path, (0, 0, tw as u32, th as u32), 300.0);
            } else {
                ui.colored_label(RED, format!("sprites/{} not found", weapon_sprite(type_)));
            }
        }
    });
    cx.relations_section(ui, item);
}

// ---------------------------------------------------------------------------------------------

pub fn grenade(ui: &mut Ui, g: &mut Grenade, cx: &mut Cx, item: ItemRef) {
    ui.heading(format!("💣 Grenade: {}", g.name));
    grid(ui, "grenade", |ui| {
        text(ui, "Name", &mut g.name);
        ui.label("Nature");
        ui.horizontal(|ui| {
            ui.radio_value(&mut g.nature, GrenadeNature::Frag, "Frag");
            ui.radio_value(&mut g.nature, GrenadeNature::Smoke, "Smoke");
        });
        ui.end_row();
        if g.nature == GrenadeNature::Frag {
            meters(ui, "Blast radius", &mut g.blast_rayon);
            meters(ui, "Shrapnel radius", &mut g.shrapnel_rayon);
            meters(ui, "Suppress radius", &mut g.suppress_rayon);
            drag!(ui, "Shrapnel quantity", &mut g.shrapnel_quantity, 1, 0..=10_000, "");
        } else {
            seconds(ui, "Smoke duration", &mut g.smoke_duration);
            seconds(ui, "Smoke fade duration", &mut g.smoke_fade_duration);
        }
        ui.label("Sounds");
        cx.sound_list(ui, "sounds", &mut g.sounds);
        ui.end_row();
    });
    if g.nature == GrenadeNature::Frag {
        explosion_diagram(
            ui,
            &[
                ("suppress", g.suppress_rayon.0, BLUE),
                ("shrapnel", g.shrapnel_rayon.0, ORANGE),
                ("blast (kill & stun)", g.blast_rayon.0, RED),
            ],
        );
    }
    cx.relations_section(ui, item);
}

// ---------------------------------------------------------------------------------------------

pub fn support(ui: &mut Ui, s: &mut Support, cx: &mut Cx, item: ItemRef) {
    ui.heading(format!("📡 Support: {}", s.name));
    grid(ui, "support", |ui| {
        text(ui, "Name", &mut s.name);
        ui.label("Shell");
        ref_combo(ui, "shell", &mut s.shell, cx.names.of(Category::Shells));
        ui.end_row();
        drag!(ui, "Series", &mut s.series, 1, 0..=100, "");
        drag!(ui, "Shells by serie", &mut s.shells_by_serie, 1, 0..=100, "");
        meters(ui, "Dispersion radius", &mut s.radius);
        seconds(ui, "Prepare", &mut s.prepare);
        seconds(ui, "Interval between series", &mut s.serie_interval);
        seconds(ui, "Interval between shells", &mut s.shell_interval);
        seconds(ui, "Wait before next call", &mut s.between_wait);
    });
    let duration = s.prepare.0
        + s.series as f32 * s.shells_by_serie.saturating_sub(1) as f32 * s.shell_interval.0
        + s.series.saturating_sub(1) as f32 * s.serie_interval.0;
    ui.label(format!(
        "Total: {} shells in ~{duration:.1} s",
        s.series * s.shells_by_serie
    ));
    // Timeline
    let (rect, _) = ui.allocate_exact_size(
        egui::vec2(ui.available_width().min(600.0), 30.0),
        egui::Sense::hover(),
    );
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 3.0, Color32::from_gray(25));
    let scale = rect.width() / duration.max(0.1);
    let mut t = s.prepare.0;
    for _ in 0..s.series {
        for _ in 0..s.shells_by_serie {
            let x = rect.left() + t * scale;
            painter.line_segment(
                [egui::pos2(x, rect.top() + 4.0), egui::pos2(x, rect.bottom() - 4.0)],
                egui::Stroke::new(2.0, ORANGE),
            );
            t += s.shell_interval.0;
        }
        t += s.serie_interval.0 - s.shell_interval.0;
    }
    cx.relations_section(ui, item);
}

// ---------------------------------------------------------------------------------------------

pub fn vehicle(ui: &mut Ui, v: &mut Vehicle, cx: &mut Cx, item: ItemRef) {
    ui.heading(format!("🚜 Vehicle: {}", v.name));
    if let Some(dir) = cx.sprites_dir.clone() {
        let path = dir.join(VEHICLES_PNG);
        match cx.textures.get(ui.ctx(), &path) {
            Ok(tex) => {
                let frame = tex.size()[0] as u32 / VEHICLE_COLUMNS;
                ui.horizontal(|ui| {
                    for (col, label) in ["chassis", "chassis shadow", "turret", "turret shadow"]
                        .into_iter()
                        .enumerate()
                    {
                        ui.vertical(|ui| {
                            widgets::sprite(
                                ui,
                                cx.textures,
                                &path,
                                (col as u32 * frame, v.row as u32 * frame, frame, frame),
                                96.0,
                            );
                            ui.weak(label);
                        });
                    }
                });
                let rows = tex.size()[1] as u32 / frame.max(1);
                if v.row as u32 >= rows {
                    ui.colored_label(
                        RED,
                        format!("Row {} outside vehicles.png ({rows} rows)", v.row),
                    );
                }
            }
            Err(e) => {
                ui.colored_label(RED, e);
            }
        }
    }
    grid(ui, "vehicle", |ui| {
        text(ui, "Name", &mut v.name);
        drag!(ui, "Sprite row (vehicles.png)", &mut v.row, 1, 0..=255, "");
        ui.label("Crew");
        ui.horizontal_wrapped(|ui| {
            let mut remove = None;
            for (i, role) in v.crew.iter().enumerate() {
                if ui.small_button(format!("{role:?} 🗙")).clicked() {
                    remove = Some(i);
                }
            }
            if let Some(i) = remove {
                v.crew.remove(i);
            }
            egui::ComboBox::from_id_salt("add_crew")
                .selected_text("➕ role")
                .show_ui(ui, |ui| {
                    for role in CREW_ROLES {
                        if ui.selectable_label(false, format!("{role:?}")).clicked() {
                            v.crew.push(role);
                        }
                    }
                });
        });
        ui.end_row();
        meters(ui, "Width", &mut v.size.0);
        meters(ui, "Length", &mut v.size.1);
        meters(ui, "Height", &mut v.height);
        meters_seconds(ui, "Speed", &mut v.speed);
        degrees_seconds(ui, "Chassis rotation speed", &mut v.chassis_rotation_speed);
        degrees_seconds(ui, "Turret rotation speed", &mut v.turret_rotation_speed);
        seconds(ui, "Reload duration", &mut v.reload_duration);
        seconds(ui, "Aim duration", &mut v.aim_duration);
        ratio(ui, "Inaccuracy", &mut v.inaccuracy);
        ratio(ui, "Penetration resistance", &mut v.penetration_resistance);
        ui.label("Fire sounds");
        cx.sound_list(ui, "fire_sounds", &mut v.fire_sounds);
        ui.end_row();
    });
    ui.strong("Compatible shells");
    let shells = cx.names.of(Category::Shells).to_vec();
    ref_list(ui, "compatible_shell", &mut v.compatible_shell, &shells, false, |_, _| {});
    cx.relations_section(ui, item);
}

// ---------------------------------------------------------------------------------------------

pub struct SquadData<'a> {
    pub weapons: &'a [Weapon],
    pub magazines: &'a [Magazine],
    pub ammunitions: &'a [Ammunition],
    pub vehicles: &'a [Vehicle],
}

pub fn squad(ui: &mut Ui, s: &mut SquadPreset, cx: &mut Cx, item: ItemRef, data: SquadData) {
    ui.horizontal(|ui| {
        cx.illustration(ui, true, &s.illustration.clone(), 50.0);
        ui.heading(format!("👥 Squad: {}", s.label));
    });
    grid(ui, "squad", |ui| {
        text(ui, "Label", &mut s.label);
        ui.label("Illustration");
        let options = cx.names.squad_illustrations.clone();
        ref_combo(ui, "illustration", &mut s.illustration, &options);
        ui.end_row();
        ui.label("Vehicle");
        ui.horizontal(|ui| {
            opt_ref_combo(ui, "vehicle", &mut s.vehicle, cx.names.of(Category::Vehicles));
            if let Some(v) = s.vehicle.clone() {
                cx.link_name(ui, Category::Vehicles, &v);
            }
        });
        ui.end_row();
    });
    if s.vehicle.is_some() || !s.shells.is_empty() {
        ui.strong("Vehicle shells");
        let compatible: Vec<String> = s
            .vehicle
            .as_ref()
            .and_then(|v| data.vehicles.iter().find(|x| &x.name == v))
            .map(|v| v.compatible_shell.clone())
            .unwrap_or_else(|| cx.names.of(Category::Shells).to_vec());
        let mut remove = None;
        for (i, shells) in s.shells.iter_mut().enumerate() {
            ui.horizontal(|ui| {
                ref_combo(ui, ("shells", i), &mut shells.name, &compatible);
                ui.add(egui::DragValue::new(&mut shells.count).range(0..=1000).suffix(" shells"));
                if ui.small_button("🗙").clicked() {
                    remove = Some(i);
                }
            });
        }
        if let Some(i) = remove {
            s.shells.remove(i);
        }
        if ui.small_button("➕ shells").clicked() {
            s.shells.push(ShellsCount {
                name: compatible.first().cloned().unwrap_or_default(),
                count: 20,
            });
        }
    }

    // Summary
    let men: u32 = s.individuals.iter().map(|i| i.count).sum();
    let mut weight = 0u32;
    for ind in &s.individuals {
        let mut w = 0;
        for name in [&ind.weapons.main, &ind.weapons.anti_tank].into_iter().flatten() {
            if let Some(x) = data.weapons.iter().find(|x| &x.gun().name == name) {
                w += x.gun().weight.0;
            }
        }
        for m in &ind.magazines {
            if let Some(x) = data.magazines.iter().find(|x| x.data().name == m.name) {
                w += x.data().weight.0 * m.count;
            }
        }
        weight += w * ind.count;
    }
    ui.label(format!(
        "{men} men, carried equipment {:.1} kg total ({:.1} kg/man)",
        weight as f32 / 1000.0,
        weight as f32 / 1000.0 / men.max(1) as f32
    ));

    ui.add_space(6.0);
    ui.strong("Individuals");
    let mut remove = None;
    let mut duplicate = None;
    let weapons = cx.names.of(Category::Weapons).to_vec();
    let anti_tank = cx.names.anti_tank_weapons.clone();
    let grenades = cx.names.of(Category::Grenades).to_vec();
    let indiv_illus = cx.names.individual_illustrations.clone();
    for (i, ind) in s.individuals.iter_mut().enumerate() {
        egui::Frame::group(ui.style()).show(ui, |ui| {
            ui.push_id(i, |ui| {
                ui.horizontal(|ui| {
                    cx.illustration(ui, false, &ind.illustration.clone(), 40.0);
                    ui.vertical(|ui| {
                        ui.horizontal(|ui| {
                            ui.add(egui::DragValue::new(&mut ind.count).range(1..=100).prefix("× "));
                            ui.label("illustration");
                            ref_combo(ui, "illus", &mut ind.illustration, &indiv_illus);
                            if ui.small_button("🗐").on_hover_text("Duplicate").clicked() {
                                duplicate = Some(i);
                            }
                            if ui.small_button("🗙").on_hover_text("Remove").clicked() {
                                remove = Some(i);
                            }
                        });
                        ui.horizontal(|ui| {
                            ui.label("xp");
                            ui.add(egui::Slider::new(&mut ind.xp[0], 0..=255).text("skill"));
                            ui.add(egui::Slider::new(&mut ind.xp[1], 0..=255).text("spread"));
                        });
                    });
                });
                egui::Grid::new("ind").num_columns(2).show(ui, |ui| {
                    ui.label("Main weapon");
                    ui.horizontal(|ui| {
                        opt_ref_combo(ui, "main", &mut ind.weapons.main, &weapons);
                        if let Some(w) = ind.weapons.main.clone() {
                            cx.link_name(ui, Category::Weapons, &w);
                        }
                    });
                    ui.end_row();
                    ui.label("Anti-tank weapon");
                    ui.horizontal(|ui| {
                        opt_ref_combo(ui, "anti_tank", &mut ind.weapons.anti_tank, &anti_tank);
                        if let Some(w) = ind.weapons.anti_tank.clone() {
                            cx.link_name(ui, Category::Weapons, &w);
                        }
                    });
                    ui.end_row();
                    ui.label("Grenades");
                    ui.vertical(|ui| {
                        ref_list(ui, "grenades", &mut ind.weapons.grenades, &grenades, false, |_, _| {});
                    });
                    ui.end_row();
                });
                ui.label("Magazines");
                let carried: Vec<&Weapon> = [&ind.weapons.main, &ind.weapons.anti_tank]
                    .into_iter()
                    .flatten()
                    .filter_map(|n| data.weapons.iter().find(|w| &w.gun().name == n))
                    .collect();
                let compatible: Vec<String> = carried
                    .iter()
                    .flat_map(|w| w.gun().magazines.iter().cloned())
                    .collect();
                let all = cx.names.of(Category::Magazines).to_vec();
                let mut remove_mag = None;
                for (j, mag) in ind.magazines.iter_mut().enumerate() {
                    ui.horizontal(|ui| {
                        ui.add(egui::DragValue::new(&mut mag.count).range(0..=1000).prefix("× "));
                        let options = if compatible.is_empty() { &all } else { &compatible };
                        ref_combo(ui, ("mag", j), &mut mag.name, options);
                        if !compatible.contains(&mag.name) {
                            ui.colored_label(ORANGE, "⚠ fits no carried weapon");
                        }
                        let accepted: Vec<String> = data
                            .magazines
                            .iter()
                            .find(|m| m.data().name == mag.name)
                            .map(|m| {
                                data.ammunitions
                                    .iter()
                                    .filter(|a| m.data().accept.contains(a.model()))
                                    .map(|a| a.name().to_string())
                                    .collect()
                            })
                            .unwrap_or_default();
                        ui.label("ammo");
                        opt_ref_combo(ui, ("ammo", j), &mut mag.ammunition, &accepted);
                        if ui.small_button("🗙").clicked() {
                            remove_mag = Some(j);
                        }
                    });
                }
                if let Some(j) = remove_mag {
                    ind.magazines.remove(j);
                }
                ui.horizontal_wrapped(|ui| {
                    for name in &compatible {
                        if !ind.magazines.iter().any(|m| &m.name == name)
                            && ui.small_button(format!("➕ {name}")).clicked()
                        {
                            ind.magazines.push(SquadMagazine {
                                count: 4,
                                name: name.clone(),
                                ammunition: None,
                            });
                        }
                    }
                    if ui.small_button("➕ other magazine").clicked() {
                        ind.magazines.push(SquadMagazine {
                            count: 1,
                            name: String::new(),
                            ammunition: None,
                        });
                    }
                });
            });
        });
    }
    if let Some(i) = remove {
        s.individuals.remove(i);
    }
    if let Some(i) = duplicate {
        let copy = s.individuals[i].clone();
        s.individuals.insert(i + 1, copy);
    }
    if ui.button("➕ Add individual").clicked() {
        s.individuals.push(new_individual());
    }
    cx.relations_section(ui, item);
}
