//! Relations graph: squads → weapons/vehicles/supports → magazines/grenades → ammunitions → shells

use std::collections::{BTreeSet, HashMap, VecDeque};

use eframe::egui::{self, Align2, Color32, FontId, Pos2, Rect, Sense, Stroke, Ui, vec2};

use super::widgets::Names;
use crate::validate::{Category, ItemRef, Relations};

#[derive(Default)]
pub struct GraphState {
    pub only_connected: bool,
    pub show_natures: bool,
}

const COLUMNS: [&[Category]; 5] = [
    &[Category::Squads],
    &[Category::Weapons, Category::Vehicles, Category::Supports],
    &[Category::Magazines, Category::Grenades],
    &[Category::Ammunitions],
    &[Category::Shells],
];

fn color(category: Category) -> Color32 {
    match category {
        Category::Squads => Color32::from_rgb(120, 170, 255),
        Category::Weapons => Color32::from_rgb(255, 160, 90),
        Category::Vehicles => Color32::from_rgb(200, 140, 255),
        Category::Supports => Color32::from_rgb(255, 120, 200),
        Category::Magazines => Color32::from_rgb(120, 220, 150),
        Category::Grenades => Color32::from_rgb(230, 230, 110),
        Category::Ammunitions => Color32::from_rgb(110, 220, 220),
        Category::Shells => Color32::from_rgb(255, 100, 100),
        Category::Natures => Color32::from_rgb(140, 200, 110),
        _ => Color32::GRAY,
    }
}

/// Items reachable from `focus` following edges forward, and backward
fn connected(relations: &Relations, focus: ItemRef) -> BTreeSet<ItemRef> {
    let mut result = BTreeSet::new();
    result.insert(focus);
    for forward in [true, false] {
        let mut queue = VecDeque::from([focus]);
        let mut seen = BTreeSet::from([focus]);
        while let Some(item) = queue.pop_front() {
            for (from, to, _) in &relations.edges {
                let next = if forward && *from == item {
                    *to
                } else if !forward && *to == item {
                    *from
                } else {
                    continue;
                };
                if seen.insert(next) {
                    queue.push_back(next);
                }
            }
        }
        result.extend(seen);
    }
    result
}

/// Draw graph. Returns clicked item.
pub fn show(
    ui: &mut Ui,
    state: &mut GraphState,
    names: &Names,
    relations: &Relations,
    focus: Option<ItemRef>,
) -> Option<ItemRef> {
    let mut clicked = None;
    ui.horizontal(|ui| {
        ui.checkbox(&mut state.only_connected, "Only items connected to selection");
        ui.checkbox(&mut state.show_natures, "Show natures destruction graph");
        ui.weak("Click a node to select it. Hover to highlight its links.");
    });
    ui.horizontal_wrapped(|ui| {
        for cat in COLUMNS.iter().flat_map(|c| c.iter()) {
            ui.colored_label(color(*cat), format!("■ {}", cat.label()));
        }
    });

    let focus_set = focus.map(|f| connected(relations, f));
    let visible = |item: &ItemRef| -> bool {
        !state.only_connected || focus_set.as_ref().is_none_or(|s| s.contains(item))
    };

    let columns: Vec<Vec<&[Category]>> = if state.show_natures {
        vec![vec![&[Category::Natures]]]
    } else {
        COLUMNS.iter().map(|c| vec![*c]).collect()
    };

    // Layout nodes
    let node_w = 210.0;
    let node_h = 18.0;
    let gap_x = 90.0;
    let gap_y = 4.0;
    let mut positions: HashMap<ItemRef, Rect> = HashMap::new();
    let mut max_y: f32 = 0.0;
    let column_count = if state.show_natures { 2 } else { columns.len() };
    egui::ScrollArea::both().auto_shrink([false, false]).show(ui, |ui| {
        let origin = ui.cursor().min + vec2(8.0, 8.0);
        if state.show_natures {
            // Two columns: nature, destroyed into
            let natures = names.of(Category::Natures);
            for (i, _) in natures.iter().enumerate() {
                let item = ItemRef {
                    category: Category::Natures,
                    index: i,
                };
                if !visible(&item) {
                    continue;
                }
                let has_out = relations.outgoing(item).next().is_some();
                let col = if has_out { 0 } else { 1 };
                let y = positions
                    .values()
                    .filter(|r| (r.left() - origin.x - col as f32 * (node_w + gap_x)).abs() < 1.0)
                    .count() as f32
                    * (node_h + gap_y);
                let min = origin + vec2(col as f32 * (node_w + gap_x), y);
                positions.insert(item, Rect::from_min_size(min, vec2(node_w, node_h)));
                max_y = max_y.max(y + node_h);
            }
        } else {
            for (col, groups) in columns.iter().enumerate() {
                let mut y = 0.0;
                for categories in groups {
                    for category in categories.iter() {
                        for (index, _) in names.of(*category).iter().enumerate() {
                            let item = ItemRef {
                                category: *category,
                                index,
                            };
                            if !visible(&item) {
                                continue;
                            }
                            let min = origin + vec2(col as f32 * (node_w + gap_x), y);
                            positions.insert(item, Rect::from_min_size(min, vec2(node_w, node_h)));
                            y += node_h + gap_y;
                        }
                        y += 12.0;
                    }
                }
                max_y = max_y.max(y);
            }
        }

        let size = vec2(
            column_count as f32 * (node_w + gap_x) + 16.0,
            max_y + 16.0,
        );
        let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
        let painter = ui.painter_at(rect.expand(2.0));

        let pointer = ui.ctx().pointer_hover_pos();
        let hovered = pointer.and_then(|p| {
            positions
                .iter()
                .find(|(_, r)| r.contains(p))
                .map(|(item, _)| *item)
        });
        let highlight = hovered.map(|h| connected(relations, h)).or(focus_set.clone());

        // Edges
        for (from, to, label) in &relations.edges {
            let (Some(a), Some(b)) = (positions.get(from), positions.get(to)) else {
                continue;
            };
            let lit = highlight
                .as_ref()
                .is_some_and(|h| h.contains(from) && h.contains(to));
            let (start, end) = if a.center().x <= b.center().x {
                (a.right_center(), b.left_center())
            } else {
                (a.left_center(), b.right_center())
            };
            let (start, end) = if (a.center().x - b.center().x).abs() < 1.0 {
                (a.right_center(), b.right_center())
            } else {
                (start, end)
            };
            let base = color(from.category);
            let stroke = if lit {
                Stroke::new(1.8, base)
            } else if highlight.is_some() {
                Stroke::new(0.5, base.gamma_multiply(0.12))
            } else {
                Stroke::new(0.7, base.gamma_multiply(0.35))
            };
            let dx = ((end.x - start.x).abs() * 0.5).max(40.0);
            let bend = if (a.center().x - b.center().x).abs() < 1.0 { dx } else { 0.0 };
            let curve = egui::epaint::CubicBezierShape::from_points_stroke(
                [
                    start,
                    Pos2::new(start.x + dx.min((end.x - start.x).abs() * 0.5 + bend), start.y),
                    Pos2::new(end.x - dx.min((end.x - start.x).abs() * 0.5) + bend, end.y),
                    end,
                ],
                false,
                Color32::TRANSPARENT,
                stroke,
            );
            painter.add(curve);
            if lit && hovered.is_some_and(|h| h == *from || h == *to) {
                let mid = start + (end - start) * 0.5;
                painter.text(
                    mid,
                    Align2::CENTER_BOTTOM,
                    *label,
                    FontId::proportional(10.0),
                    Color32::WHITE,
                );
            }
        }

        // Nodes
        for (item, r) in &positions {
            let base = color(item.category);
            let lit = highlight.as_ref().is_none_or(|h| h.contains(item));
            let selected = focus == Some(*item);
            let fill = if selected {
                base.gamma_multiply(0.6)
            } else if lit {
                base.gamma_multiply(0.25)
            } else {
                Color32::from_gray(30)
            };
            painter.rect(
                *r,
                3.0,
                fill,
                Stroke::new(if selected { 2.0 } else { 1.0 }, if lit { base } else { base.gamma_multiply(0.3) }),
                egui::StrokeKind::Inside,
            );
            let text_color = if lit { Color32::WHITE } else { Color32::from_gray(110) };
            let name = names.name(*item);
            let galley = painter.layout(
                name,
                FontId::proportional(11.5),
                text_color,
                node_w - 8.0,
            );
            painter.galley(r.left_top() + vec2(4.0, 2.0), galley, text_color);
            let response = ui.interact(*r, ui.id().with(("node", *item)), Sense::click());
            if response.clicked() {
                clicked = Some(*item);
            }
        }
        if hovered.is_some() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
    });
    clicked
}
