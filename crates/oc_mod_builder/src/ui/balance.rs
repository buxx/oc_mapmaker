//! Weapon precision balance: compare fire spread and hit chance of weapons while editing their
//! values live.
//!
//! Fire is simulated with the game own functions (`oc_utils::random::deviated_aim` and
//! `deviated_perceived_target`) and the game `WorldConfig` values, on a flat ground, like the
//! in-game accuracy debug tool (`oc_battle_gui` `ingame/debug/accuracy.rs`): a shot hits when it
//! passes at target distance within the hit radius of the target point.

use std::collections::{BTreeSet, HashMap};

use eframe::egui::{
    self, Align2, Color32, DragValue, FontId, Pos2, Rect, RichText, Sense, Stroke, Ui, pos2, vec2,
};
use glam::Vec3;
use oc_root::{WEAPON_Z_PRONE, WEAPON_Z_STANDUP, WorldConfig};
use oc_utils::random::{deviated_aim, deviated_perceived_target};

use super::widgets::{GREEN, ORANGE, RED};
use crate::{
    model::{ModProject, WEAPON_TYPES, WeaponExt, WeaponType},
    validate::{Category, ItemRef},
};

/// Hit radius around the target point, as the in-game accuracy debug tool (`HIT_RADIUS`)
const DEFAULT_HIT_RADIUS: f32 = 0.35;
/// Number of distances computed for hit chance curves
const CURVE_STEPS: usize = 48;

// ---------------------------------------------------------------------------------------------
// Scenario
// ---------------------------------------------------------------------------------------------

/// Body posture, as `oc_individual::BodyGesture`
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Posture {
    StandUp,
    Walking,
    Running,
    Crawling,
    Prone,
}

impl Posture {
    const ALL: [Posture; 5] = [
        Posture::StandUp,
        Posture::Walking,
        Posture::Running,
        Posture::Crawling,
        Posture::Prone,
    ];

    fn name(self) -> &'static str {
        match self {
            Posture::StandUp => "Stand up",
            Posture::Walking => "Walking",
            Posture::Running => "Running",
            Posture::Crawling => "Crawling",
            Posture::Prone => "Prone",
        }
    }

    fn standing(self) -> bool {
        matches!(self, Posture::StandUp | Posture::Walking | Posture::Running)
    }

    /// Weapon height (m), as `BodyGesture::weapon_z`
    fn weapon_z(self) -> f32 {
        if self.standing() { WEAPON_Z_STANDUP.0 } else { WEAPON_Z_PRONE.0 }
    }

    /// Height of the aimed point (m), as `BodyGesture::target_z`
    fn target_z(self) -> f32 {
        if self.standing() { 0.75 } else { 0.30 }
    }

    /// Displayed silhouette (width, height) in meters, seen from the shooter
    fn silhouette(self) -> (f32, f32) {
        if self.standing() { (0.5, 1.8) } else { (0.5, 0.45) }
    }
}

/// `WorldConfig` values used by fire spread (game config, not part of the mod)
#[derive(Clone, PartialEq)]
struct Config {
    base: f32,
    suppress: f32,
    /// Indexed by `Posture as usize`
    gestures: [f32; 5],
    opacity_aim_error: f32,
    depth_factor: f32,
    lateral_factor: f32,
}

impl Config {
    fn game_defaults() -> Self {
        let w = WorldConfig::new(100, 100);
        Self {
            base: w.base_inaccuracy(),
            suppress: w.suppress_inaccuracy(),
            gestures: [
                w.standup_inaccuracy(),
                w.walking_inaccuracy(),
                w.running_inaccuracy(),
                w.crawling_inaccuracy(),
                w.prone_inaccuracy(),
            ],
            opacity_aim_error: w.opacity_aim_error(),
            depth_factor: w.inaccuracy_depth_factor(),
            lateral_factor: w.inaccuracy_lateral_factor(),
        }
    }
}

#[derive(Clone, PartialEq)]
struct Scenario {
    config: Config,
    shooter: Posture,
    target: Posture,
    /// Shooter suppression, 0..=1
    suppress: f32,
    /// Opaque meters on the line of fire (`FireOpacity`), making an aim error
    opaque: f32,
    hit_radius: f32,
    samples: u32,
    max_distance: f32,
}

impl Default for Scenario {
    fn default() -> Self {
        Self {
            config: Config::game_defaults(),
            shooter: Posture::Prone,
            target: Posture::StandUp,
            suppress: 0.0,
            opaque: 0.0,
            hit_radius: DEFAULT_HIT_RADIUS,
            samples: 256,
            max_distance: 400.0,
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Impact {
    Hit,
    Miss,
    /// Hits the ground before the target
    Ground,
}

impl Impact {
    fn color(self) -> Color32 {
        match self {
            Impact::Hit => GREEN,
            Impact::Miss => RED,
            Impact::Ground => Color32::from_rgb(190, 140, 80),
        }
    }
}

impl Scenario {
    /// Fire spread (degrees) of a weapon, as the game `inaccuracy` of an individual fire (xp
    /// inaccuracy is not implemented in the game: 0)
    fn spread(&self, weapon_inaccuracy: f32) -> f32 {
        let c = &self.config;
        c.base + c.gestures[self.shooter as usize] + weapon_inaccuracy + self.suppress * c.suppress
    }

    fn line_of_fire(&self, distance: f32) -> (Vec3, Vec3) {
        (
            Vec3::new(0.0, 0.0, self.shooter.weapon_z()),
            Vec3::new(distance, 0.0, self.target.target_z()),
        )
    }

    /// Aim error radius (m) from target opacity
    fn aim_error(&self) -> f32 {
        self.opaque * self.config.opacity_aim_error
    }

    /// Spread disc radius (m) at `distance`, without lateral factor
    fn radius(&self, distance: f32, spread: f32) -> f32 {
        let (from, target) = self.line_of_fire(distance);
        from.distance(target) * spread.to_radians().tan()
    }

    /// Shot `k` (1..) at `distance`: its impact and where it passes at target distance (lateral,
    /// height), in meters
    fn shot(&self, distance: f32, spread: f32, k: u32) -> (Impact, f32, f32) {
        let c = &self.config;
        let (from, target) = self.line_of_fire(distance);
        let perceived = deviated_perceived_target(
            from,
            target,
            0.0,
            self.aim_error(),
            c.lateral_factor,
            (halton(k, 7), halton(k, 11)),
        );
        let aimed = deviated_aim(
            from,
            perceived,
            0.0,
            spread,
            c.depth_factor,
            c.lateral_factor,
            (halton(k, 2), halton(k, 3), halton(k, 5)),
        );
        let direction = aimed - from;
        let horizontal = direction.truncate().length();
        if horizontal <= f32::EPSILON {
            return (Impact::Ground, 0.0, 0.0);
        }
        let point = from + direction * (distance / horizontal);
        if point.z < 0.0 {
            // Straight line from above the ground: it hit the ground before target
            let ground = from + direction * (from.z / -direction.z);
            return (Impact::Ground, ground.y, 0.0);
        }
        let impact = if point.distance(target) <= self.hit_radius {
            Impact::Hit
        } else {
            Impact::Miss
        };
        (impact, point.y, point.z)
    }

    fn hit_chance(&self, distance: f32, spread: f32) -> f32 {
        if distance <= 0.0 {
            return 1.0;
        }
        let hits = (1..=self.samples)
            .filter(|k| self.shot(distance, spread, *k).0 == Impact::Hit)
            .count();
        hits as f32 / self.samples.max(1) as f32
    }

    fn curve_distance(&self, step: usize) -> f32 {
        self.max_distance * step as f32 / CURVE_STEPS as f32
    }
}

/// Halton low discrepancy sequence value (in `[0, 1)`) for `index` and `base`
fn halton(mut index: u32, base: u32) -> f32 {
    let (mut result, mut fraction) = (0., 1.);
    while index > 0 {
        fraction /= base as f32;
        result += fraction * (index % base) as f32;
        index /= base;
    }
    result
}

// ---------------------------------------------------------------------------------------------
// State
// ---------------------------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq)]
enum Sort {
    Mod,
    Name,
    HitChance,
}

pub struct BalanceState {
    scenario: Scenario,
    /// Distance (m) of the compared fire
    distance: f32,
    /// Weapons (by name) not displayed in charts
    hidden: BTreeSet<String>,
    types: [bool; 5],
    sort: Sort,
    /// Hit chance curves by spread (bits), for `curves_for` scenario
    curves: HashMap<u32, Vec<f32>>,
    curves_for: Option<Scenario>,
}

impl Default for BalanceState {
    fn default() -> Self {
        Self {
            scenario: Scenario::default(),
            distance: 100.0,
            hidden: BTreeSet::new(),
            types: [true, true, false, false, false],
            sort: Sort::Mod,
            curves: HashMap::new(),
            curves_for: None,
        }
    }
}

impl BalanceState {
    fn curve(&mut self, spread: f32) -> &Vec<f32> {
        if self.curves_for.as_ref() != Some(&self.scenario) {
            self.curves.clear();
            self.curves_for = Some(self.scenario.clone());
        }
        let scenario = &self.scenario;
        self.curves.entry(spread.to_bits()).or_insert_with(|| {
            (0..=CURVE_STEPS)
                .map(|i| scenario.hit_chance(scenario.curve_distance(i), spread))
                .collect()
        })
    }
}

fn type_index(t: WeaponType) -> usize {
    WEAPON_TYPES.iter().position(|x| *x == t).unwrap_or(0)
}

fn weapon_color(index: usize) -> Color32 {
    // Golden angle hues: neighbours get distinct colors
    let hue = (index as f32 * 0.381_966).fract();
    egui::ecolor::Hsva::new(hue, 0.7, 0.95, 1.0).into()
}

/// Displayed weapon
struct Row {
    index: usize,
    name: String,
    spread: f32,
    hit: f32,
    visible: bool,
    color: Color32,
}

// ---------------------------------------------------------------------------------------------
// UI
// ---------------------------------------------------------------------------------------------

/// Show the balance view. `focus` is the weapon whose shots are displayed (synced with the editor
/// selection). Return a weapon to open in the editor.
pub fn show(
    ui: &mut Ui,
    state: &mut BalanceState,
    project: &mut ModProject,
    focus: &mut Option<usize>,
) -> Option<ItemRef> {
    let mut goto = None;
    if focus.is_some_and(|i| i >= project.weapons.len()) {
        *focus = None;
    }

    scenario_controls(ui, state);
    ui.separator();

    let rows: Vec<Row> = project
        .weapons
        .iter()
        .enumerate()
        .filter(|(_, w)| state.types[type_index(w.weapon_type())])
        .map(|(index, w)| {
            let spread = state.scenario.spread(w.gun().inaccuracy);
            Row {
                index,
                name: w.gun().name.clone(),
                spread,
                hit: state.scenario.hit_chance(state.distance, spread),
                visible: !state.hidden.contains(&w.gun().name),
                color: weapon_color(index),
            }
        })
        .collect();

    egui::Panel::left("balance_weapons")
        .resizable(true)
        .default_size(640.0)
        .show(ui, |ui| {
            weapons_table(ui, state, project, &rows, focus, &mut goto);
        });

    egui::ScrollArea::vertical()
        .id_salt("balance_charts")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            hit_chart(ui, state, &rows, *focus);
            ui.add_space(8.0);
            target_view(ui, state, &rows, *focus);
        });

    goto
}

fn posture_combo(ui: &mut Ui, id: &str, value: &mut Posture, only_standing_or_prone: bool) {
    egui::ComboBox::from_id_salt(id)
        .selected_text(value.name())
        .show_ui(ui, |ui| {
            for p in Posture::ALL {
                if only_standing_or_prone && !matches!(p, Posture::StandUp | Posture::Prone) {
                    continue;
                }
                ui.selectable_value(value, p, p.name());
            }
        });
}

fn scenario_controls(ui: &mut Ui, state: &mut BalanceState) {
    let s = &mut state.scenario;
    ui.horizontal_wrapped(|ui| {
        ui.label("Distance");
        ui.add(
            DragValue::new(&mut state.distance)
                .speed(1.0)
                .range(1.0..=s.max_distance)
                .suffix(" m"),
        );
        ui.separator();
        ui.label("Shooter");
        posture_combo(ui, "balance_shooter", &mut s.shooter, false);
        ui.label("suppressed");
        let mut percent = s.suppress * 100.0;
        if ui
            .add(DragValue::new(&mut percent).speed(1.0).range(0.0..=100.0).suffix(" %"))
            .changed()
        {
            s.suppress = percent / 100.0;
        }
        ui.separator();
        ui.label("Target");
        posture_combo(ui, "balance_target", &mut s.target, true);
        ui.label("behind")
            .on_hover_text("Opaque meters on the line of fire: the shooter aims at a perceived target around the real one");
        ui.add(DragValue::new(&mut s.opaque).speed(0.1).range(0.0..=100.0).suffix(" opaque m"));
        ui.separator();
        ui.label("Types");
        for (i, t) in WEAPON_TYPES.iter().enumerate() {
            ui.toggle_value(&mut state.types[i], t.name());
        }
    });

    egui::CollapsingHeader::new("⚙ Simulation and game config (WorldConfig, not saved in the mod)")
        .id_salt("balance_config")
        .show(ui, |ui| {
            let c = &mut s.config;
            egui::Grid::new("balance_config_grid")
                .num_columns(6)
                .spacing([12.0, 4.0])
                .show(ui, |ui| {
                    let drag = |ui: &mut Ui, label: &str, v: &mut f32, speed: f64, suffix: &str| {
                        ui.label(label);
                        ui.add(DragValue::new(v).speed(speed).range(0.0..=1000.0).suffix(suffix));
                    };
                    drag(ui, "Base inaccuracy", &mut c.base, 0.01, "°");
                    drag(ui, "Suppressed (100 %)", &mut c.suppress, 0.01, "°");
                    drag(ui, "Opacity aim error", &mut c.opacity_aim_error, 0.005, " m/opaque m");
                    ui.end_row();
                    for p in Posture::ALL {
                        drag(ui, p.name(), &mut c.gestures[p as usize], 0.01, "°");
                        if p == Posture::Running {
                            ui.end_row();
                        }
                    }
                    ui.end_row();
                    drag(ui, "Lateral factor", &mut c.lateral_factor, 0.05, "×");
                    drag(ui, "Depth factor", &mut c.depth_factor, 0.1, "×");
                    drag(ui, "Hit radius", &mut s.hit_radius, 0.01, " m");
                    ui.end_row();
                    ui.label("Samples");
                    ui.add(DragValue::new(&mut s.samples).speed(4).range(16..=4096));
                    ui.label("Chart max distance");
                    ui.add(DragValue::new(&mut s.max_distance).speed(5.0).range(20.0..=3000.0).suffix(" m"));
                    ui.end_row();
                });
            ui.horizontal(|ui| {
                if ui.button("⟲ Game defaults").clicked() {
                    *c = Config::game_defaults();
                    s.hit_radius = DEFAULT_HIT_RADIUS;
                }
                ui.weak(
                    "Spread = base + posture + weapon inaccuracy + suppressed × suppression (degrees). \
                     Shots are simulated with oc_utils::random::deviated_aim on a flat ground.",
                );
            });
        });
    state.distance = state.distance.min(s.max_distance);
}

fn weapons_table(
    ui: &mut Ui,
    state: &mut BalanceState,
    project: &mut ModProject,
    rows: &[Row],
    focus: &mut Option<usize>,
    goto: &mut Option<ItemRef>,
) {
    ui.horizontal(|ui| {
        ui.strong("Weapons");
        ui.label("sort");
        ui.selectable_value(&mut state.sort, Sort::Mod, "mod order");
        ui.selectable_value(&mut state.sort, Sort::Name, "name");
        ui.selectable_value(&mut state.sort, Sort::HitChance, "hit chance");
        ui.separator();
        if ui.small_button("show all").clicked() {
            state.hidden.clear();
        }
        if ui.small_button("hide all").clicked() {
            state.hidden.extend(rows.iter().map(|r| r.name.clone()));
        }
    });
    let mut order: Vec<&Row> = rows.iter().collect();
    match state.sort {
        Sort::Mod => {}
        Sort::Name => order.sort_by(|a, b| a.name.cmp(&b.name)),
        Sort::HitChance => order.sort_by(|a, b| b.hit.total_cmp(&a.hit)),
    }

    let distance = state.distance;
    egui::ScrollArea::both()
        .id_salt("balance_table")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            egui::Grid::new("balance_grid")
                .striped(true)
                .spacing([10.0, 4.0])
                .show(ui, |ui| {
                    for title in ["", "Name", "Inaccuracy", "Spread", "Disc at distance", "Hit", "Aim", "Interval"] {
                        ui.strong(title);
                    }
                    ui.end_row();
                    for row in order {
                        let mut visible = row.visible;
                        if ui.checkbox(&mut visible, "").on_hover_text("Show in charts").changed() {
                            if visible {
                                state.hidden.remove(&row.name);
                            } else {
                                state.hidden.insert(row.name.clone());
                            }
                        }
                        let focused = *focus == Some(row.index);
                        ui.horizontal(|ui| {
                            let (rect, _) = ui.allocate_exact_size(vec2(12.0, 12.0), Sense::hover());
                            ui.painter().rect_filled(rect, 2.0, row.color);
                            let text = RichText::new(&row.name);
                            let r = ui
                                .selectable_label(focused, if focused { text.strong() } else { text })
                                .on_hover_text("Click: show its shots. Double click: open in editor");
                            if r.double_clicked() {
                                *goto = Some(ItemRef { category: Category::Weapons, index: row.index });
                            } else if r.clicked() {
                                *focus = Some(row.index);
                            }
                        });
                        let gun = project.weapons[row.index].gun_mut();
                        ui.add(DragValue::new(&mut gun.inaccuracy).speed(0.005).range(0.0..=10.0).max_decimals(3))
                            .on_hover_text("Weapon inaccuracy (degrees), saved in the mod");
                        ui.label(format!("{:.2}°", row.spread));
                        let radius = state.scenario.radius(distance, row.spread);
                        ui.label(format!(
                            "{:.2} × {:.2} m",
                            2.0 * radius * state.scenario.config.lateral_factor,
                            2.0 * radius
                        ))
                        .on_hover_text("Spread disc width × height at target distance");
                        let color = if row.hit >= 0.5 {
                            GREEN
                        } else if row.hit >= 0.2 {
                            ORANGE
                        } else {
                            RED
                        };
                        ui.colored_label(color, format!("{:.0} %", row.hit * 100.0));
                        ui.add(DragValue::new(&mut gun.aim.0).speed(0.05).range(0.0..=60.0).suffix(" s"))
                            .on_hover_text("Aim duration, saved in the mod");
                        ui.add(DragValue::new(&mut gun.interval.0).speed(0.01).range(0.0..=60.0).suffix(" s"))
                            .on_hover_text("Interval between shots, saved in the mod");
                        ui.end_row();
                    }
                });
            if rows.is_empty() {
                ui.label("No weapon of the selected types");
            }
            ui.add_space(6.0);
            ui.weak(format!(
                "Hit: chance a shot passes within {} m of the target point at {distance:.0} m. \
                 Edited values are mod values (undo with Ctrl+Z).",
                state.scenario.hit_radius
            ));
        });
}

/// Hit chance by distance chart. Click or drag to change the compared distance.
fn hit_chart(ui: &mut Ui, state: &mut BalanceState, rows: &[Row], focus: Option<usize>) {
    ui.strong("Hit chance by distance");
    let width = ui.available_width().max(300.0);
    let (rect, response) = ui.allocate_exact_size(vec2(width, 280.0), Sense::click_and_drag());
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 4.0, Color32::from_gray(22));
    let plot = Rect::from_min_max(rect.min + vec2(44.0, 10.0), rect.max - vec2(12.0, 24.0));
    let max = state.scenario.max_distance;
    let x_of = |d: f32| plot.left() + d / max * plot.width();
    let y_of = |p: f32| plot.bottom() - p * plot.height();
    let font = FontId::proportional(11.0);
    let grid = Stroke::new(1.0, Color32::from_gray(50));

    for p in [0.0, 0.25, 0.5, 0.75, 1.0] {
        let y = y_of(p);
        painter.line_segment([pos2(plot.left(), y), pos2(plot.right(), y)], grid);
        painter.text(pos2(plot.left() - 6.0, y), Align2::RIGHT_CENTER, format!("{:.0}%", p * 100.0), font.clone(), Color32::GRAY);
    }
    let tick = nice_step(max / 8.0);
    let mut d = 0.0;
    while d <= max + 0.01 {
        let x = x_of(d);
        painter.line_segment([pos2(x, plot.top()), pos2(x, plot.bottom())], grid);
        painter.text(pos2(x, plot.bottom() + 4.0), Align2::CENTER_TOP, format!("{d:.0} m"), font.clone(), Color32::GRAY);
        d += tick;
    }

    // Focused weapon drawn last (over others)
    let mut ordered: Vec<&Row> = rows.iter().filter(|r| r.visible || focus == Some(r.index)).collect();
    ordered.sort_by_key(|r| focus == Some(r.index));
    for row in ordered {
        let focused = focus == Some(row.index);
        let curve = state.curve(row.spread).clone();
        let points: Vec<Pos2> = curve
            .iter()
            .enumerate()
            .map(|(i, p)| pos2(x_of(state.scenario.curve_distance(i)), y_of(*p)))
            .collect();
        let stroke = Stroke::new(if focused { 3.0 } else { 1.5 }, row.color);
        painter.add(egui::Shape::line(points, stroke));
    }

    let x = x_of(state.distance);
    painter.line_segment([pos2(x, plot.top()), pos2(x, plot.bottom())], Stroke::new(1.5, Color32::WHITE));
    painter.text(pos2(x + 4.0, plot.top()), Align2::LEFT_TOP, format!("{:.0} m", state.distance), font.clone(), Color32::WHITE);

    if let Some(pos) = response.interact_pointer_pos()
        && (response.clicked() || response.dragged())
    {
        state.distance = ((pos.x - plot.left()) / plot.width() * max).clamp(1.0, max).round();
    }
    if let Some(pos) = response.hover_pos()
        && plot.contains(pos)
    {
        let d = (pos.x - plot.left()) / plot.width() * max;
        painter.line_segment([pos2(pos.x, plot.top()), pos2(pos.x, plot.bottom())], Stroke::new(1.0, Color32::from_gray(90)));
        let mut lines: Vec<(f32, String, Color32)> = rows
            .iter()
            .filter(|r| r.visible)
            .map(|r| {
                let p = state.scenario.hit_chance(d, r.spread);
                (p, format!("{:.0}%  {}", p * 100.0, r.name), r.color)
            })
            .collect();
        lines.sort_by(|a, b| b.0.total_cmp(&a.0));
        response.on_hover_ui_at_pointer(|ui| {
            ui.strong(format!("{d:.0} m"));
            for (_, text, color) in lines.into_iter().take(16) {
                ui.colored_label(color, text);
            }
        });
    }
}

/// Round step (1, 2, 5 × 10^n) near `raw`
fn nice_step(raw: f32) -> f32 {
    let magnitude = 10f32.powf(raw.max(1e-3).log10().floor());
    let n = raw / magnitude;
    let step = if n < 1.5 {
        1.0
    } else if n < 3.5 {
        2.0
    } else if n < 7.5 {
        5.0
    } else {
        10.0
    };
    step * magnitude
}

/// Plane perpendicular to the line of fire, at target distance: spread discs of weapons,
/// target silhouette and shots of the focused weapon
fn target_view(ui: &mut Ui, state: &mut BalanceState, rows: &[Row], focus: Option<usize>) {
    let s = &state.scenario;
    let distance = state.distance;
    let lateral = s.config.lateral_factor.max(0.0);
    let focused = focus.and_then(|i| rows.iter().find(|r| r.index == i));
    ui.horizontal(|ui| {
        ui.strong(format!("Seen from the shooter, at {distance:.0} m"));
        match focused {
            Some(row) => {
                let shots: Vec<Impact> = (1..=s.samples).map(|k| s.shot(distance, row.spread, k).0).collect();
                let count = |i: Impact| shots.iter().filter(|x| **x == i).count() as f32 / shots.len().max(1) as f32 * 100.0;
                ui.colored_label(row.color, format!("■ {}", row.name));
                ui.colored_label(Impact::Hit.color(), format!("hit {:.0} %", count(Impact::Hit)));
                ui.colored_label(Impact::Miss.color(), format!("miss {:.0} %", count(Impact::Miss)));
                ui.colored_label(Impact::Ground.color(), format!("ground before {:.0} %", count(Impact::Ground)));
            }
            None => {
                ui.weak("(click a weapon name to show its shots)");
            }
        }
    });

    // Fit to the focused weapon disc (or the widest visible one)
    let aim_error = s.aim_error();
    let half_width = |row: &Row| (s.radius(distance, row.spread) + aim_error) * lateral.max(1.0);
    let fit = match focused {
        Some(row) => half_width(row),
        None => rows.iter().filter(|r| r.visible).map(half_width).fold(0.0, f32::max),
    };
    let (silhouette_w, silhouette_h) = s.target.silhouette();
    let half_x = (fit * 1.1).max(1.5);
    let top = (s.target.target_z() + fit / lateral.max(1.0) * 1.2).max(silhouette_h + 0.4);
    let bottom = -0.3 * top.max(1.0);

    let width = ui.available_width().max(300.0);
    let height = (width * (top - bottom) / (2.0 * half_x)).clamp(160.0, 420.0);
    let (rect, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 4.0, Color32::from_gray(22));
    let scale = (rect.width() / (2.0 * half_x)).min(rect.height() / (top - bottom));
    let center_x = rect.center().x;
    let ground_y = rect.bottom() + bottom * scale;
    let to_screen = |x: f32, z: f32| pos2(center_x + x * scale, ground_y - z * scale);

    painter.rect_filled(
        Rect::from_min_max(pos2(rect.left(), ground_y), rect.max),
        0.0,
        Color32::from_rgb(60, 48, 32),
    );
    painter.line_segment([pos2(rect.left(), ground_y), pos2(rect.right(), ground_y)], Stroke::new(1.0, Color32::from_rgb(120, 95, 60)));

    // Silhouette and hit circle
    painter.rect_filled(
        Rect::from_min_max(to_screen(-silhouette_w / 2.0, silhouette_h), to_screen(silhouette_w / 2.0, 0.0)),
        2.0,
        Color32::from_gray(70),
    );
    let target_point = to_screen(0.0, s.target.target_z());
    painter.circle_stroke(target_point, s.hit_radius * scale, Stroke::new(1.5, GREEN));

    for row in rows.iter().filter(|r| r.visible || focus == Some(r.index)) {
        let r = s.radius(distance, row.spread) + aim_error;
        let points: Vec<Pos2> = (0..=64)
            .map(|i| {
                let a = i as f32 / 64.0 * std::f32::consts::TAU;
                to_screen(r * lateral * a.cos(), s.target.target_z() + r * a.sin())
            })
            .collect();
        let width = if focus == Some(row.index) { 2.5 } else { 1.0 };
        painter.add(egui::Shape::line(points, Stroke::new(width, row.color)));
    }

    if let Some(row) = focused {
        for k in 1..=s.samples {
            let (impact, x, z) = s.shot(distance, row.spread, k);
            painter.circle_filled(to_screen(x, z), 2.0, impact.color());
        }
    }

    let font = FontId::proportional(11.0);
    painter.text(
        rect.left_top() + vec2(6.0, 4.0),
        Align2::LEFT_TOP,
        format!("width {:.1} m", 2.0 * half_x),
        font.clone(),
        Color32::GRAY,
    );
    painter.text(
        target_point + vec2(s.hit_radius * scale + 4.0, 0.0),
        Align2::LEFT_CENTER,
        "hit radius",
        font,
        GREEN,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_spread_always_hits() {
        let mut s = Scenario::default();
        s.config.base = 0.0;
        s.config.gestures = [0.0; 5];
        assert_eq!(s.spread(0.0), 0.0);
        assert_eq!(s.hit_chance(300.0, 0.0), 1.0);
    }

    #[test]
    fn hit_chance_decreases_with_distance_and_inaccuracy() {
        let s = Scenario::default();
        let spread = s.spread(0.2);
        let near = s.hit_chance(20.0, spread);
        let far = s.hit_chance(150.0, spread);
        assert!(near > far, "{near} <= {far}");
        assert!(s.hit_chance(50.0, s.spread(0.1)) >= s.hit_chance(50.0, s.spread(0.5)));
    }

    #[test]
    fn suppression_and_posture_add_spread() {
        let mut s = Scenario::default();
        let calm = s.spread(0.2);
        s.suppress = 0.5;
        assert!((s.spread(0.2) - calm - 0.5 * s.config.suppress).abs() < 1e-6);
        s.suppress = 0.0;
        s.shooter = Posture::Running;
        assert!(s.spread(0.2) > calm);
    }
}
