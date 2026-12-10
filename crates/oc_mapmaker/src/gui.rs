//! egui front end.

use std::{path::PathBuf, thread::JoinHandle};

use anyhow::Result;
use eframe::egui::{self, Color32, ColorImage, Stroke, TextureHandle, TextureOptions, Vec2};
use oc_mapmaker::{
    pack,
    params::{PARAMS_FILE, Params},
    progress::{Cancelled, Progress},
};
use walkers::{HttpOptions, HttpTiles, MapMemory, lat_lon, sources::OpenStreetMap};

const STORAGE_KEY: &str = "oc_mapmaker_params";

pub fn run(params: Option<Params>) -> Result<()> {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("OpenCombat map maker")
            .with_inner_size([1400.0, 900.0]),
        ..Default::default()
    };
    eframe::run_native(
        "oc_mapmaker",
        options,
        Box::new(move |cc| Ok(Box::new(App::new(cc, params)))),
    )
    .map_err(|e| anyhow::anyhow!("{e}"))
}

#[derive(PartialEq, Eq, Clone, Copy)]
enum Tab {
    Map,
    Preview,
    Background,
    Exteriors,
    Interiors,
    Terrain,
}

impl Tab {
    const ALL: [(Tab, &'static str, &'static str); 6] = [
        (Tab::Map, "🗺 OSM", ""),
        (Tab::Preview, "Preview", "preview.png"),
        (Tab::Background, "Background", "background.png"),
        (Tab::Exteriors, "Exteriors", "exteriors.png"),
        (Tab::Interiors, "Interiors", "interiors.png"),
        (Tab::Terrain, "Terrain", "terrain_preview.png"),
    ];
}

struct App {
    params: Params,
    climates: Vec<(String, String)>,
    tiles: HttpTiles,
    memory: MapMemory,
    worker: Option<JoinHandle<Result<()>>>,
    progress: Progress,
    last_error: Option<String>,
    force_extract: bool,
    tab: Tab,
    textures: Vec<(Tab, TextureHandle)>,
    zoom: f32,
}

impl App {
    fn new(cc: &eframe::CreationContext, params: Option<Params>) -> Self {
        let params = params
            .or_else(|| {
                cc.storage
                    .and_then(|s| eframe::get_value::<Params>(s, STORAGE_KEY))
            })
            .unwrap_or_default();
        let http = HttpOptions {
            cache: directories_cache(),
            user_agent: Some(walkers::HeaderValue::from_static(
                "OpenCombat-oc_mapmaker (https://github.com/buxx/OpenCombat)",
            )),
            ..Default::default()
        };
        let mut memory = MapMemory::default();
        memory.center_at(lat_lon(params.area.lat, params.area.lon));
        let _ = memory.set_zoom(15.0);
        let climates = pack::list(&params.resources);
        Self {
            params,
            climates,
            tiles: HttpTiles::with_options(OpenStreetMap, http, cc.egui_ctx.clone()),
            memory,
            worker: None,
            progress: Progress::default(),
            last_error: None,
            force_extract: false,
            tab: Tab::Map,
            textures: vec![],
            zoom: 0.5,
        }
    }

    fn running(&self) -> bool {
        self.worker.is_some()
    }

    fn start(&mut self, extract_only: bool) {
        let params = self.params.clone();
        let force = self.force_extract;
        let progress = Progress::default();
        self.progress = progress.clone();
        self.last_error = None;
        self.worker = Some(std::thread::spawn(move || {
            if extract_only {
                oc_mapmaker::data::extract(&params, force, &progress)
            } else {
                oc_mapmaker::run(&params, force, &progress)
            }
        }));
    }

    fn poll_worker(&mut self, ctx: &egui::Context) {
        if self.worker.as_ref().is_some_and(|w| w.is_finished()) {
            let worker = self.worker.take().expect("checked");
            match worker.join() {
                Ok(Ok(())) => {
                    self.load_textures(ctx);
                    if self.tab == Tab::Map && !self.textures.is_empty() {
                        self.tab = Tab::Preview;
                    }
                }
                Ok(Err(error)) if error.is::<Cancelled>() => {
                    self.progress.log("Stopped by user");
                    self.last_error = Some("Stopped".into());
                }
                Ok(Err(error)) => {
                    self.progress.log(format!("ERROR: {error:#}"));
                    self.last_error = Some(format!("{error:#}"));
                }
                Err(_) => self.last_error = Some("worker panicked".into()),
            }
        }
        if self.running() {
            ctx.request_repaint_after(std::time::Duration::from_millis(200));
        }
    }

    /// Stop button (when a generation is running).
    fn stop_button(&self, ui: &mut egui::Ui) {
        if !self.running() {
            return;
        }
        if self.progress.is_cancelled() {
            ui.label("Stopping…");
        } else if ui
            .add(egui::Button::new(
                egui::RichText::new("■ Stop")
                    .strong()
                    .color(Color32::LIGHT_RED),
            ))
            .on_hover_text("Stop download and generation (downloaded OSM layers are kept)")
            .clicked()
        {
            self.progress.log("Stop requested");
            self.progress.cancel();
        }
    }

    fn load_textures(&mut self, ctx: &egui::Context) {
        self.textures.clear();
        for (tab, _, file) in Tab::ALL {
            if file.is_empty() {
                continue;
            }
            let path = self.params.output.join(file);
            let Ok(image) = image::open(&path) else {
                continue;
            };
            let image = image.to_rgba8();
            let size = [image.width() as usize, image.height() as usize];
            let color = ColorImage::from_rgba_unmultiplied(size, image.as_raw());
            let options = if tab == Tab::Terrain {
                TextureOptions::NEAREST
            } else {
                TextureOptions::LINEAR
            };
            self.textures
                .push((tab, ctx.load_texture(file, color, options)));
        }
    }

    fn side_panel(&mut self, ui: &mut egui::Ui) {
        let enabled = !self.running();
        ui.add_enabled_ui(enabled, |ui| {
            ui.heading("Output");
            egui::Grid::new("output").num_columns(2).show(ui, |ui| {
                ui.label("Map name");
                if ui.text_edit_singleline(&mut self.params.name).changed() {
                    self.params.output = PathBuf::from("mapmaking/output").join(&self.params.name);
                }
                ui.end_row();
                ui.label("Folder");
                let mut output = self.params.output.display().to_string();
                if ui.text_edit_singleline(&mut output).changed() {
                    self.params.output = PathBuf::from(output);
                }
                ui.end_row();
                ui.label("Resources");
                let mut resources = self.params.resources.display().to_string();
                if ui.text_edit_singleline(&mut resources).changed() {
                    self.params.resources = PathBuf::from(resources);
                    self.climates = pack::list(&self.params.resources);
                }
                ui.end_row();
            });
            ui.horizontal(|ui| {
                if ui.button("Load parameters from folder").clicked() {
                    match Params::load(&self.params.output.join(PARAMS_FILE)) {
                        Ok(params) => {
                            self.params = params;
                            self.memory
                                .center_at(lat_lon(self.params.area.lat, self.params.area.lon));
                            self.load_textures(ui.ctx());
                        }
                        Err(error) => self.last_error = Some(format!("{error:#}")),
                    }
                }
                if ui.button("Open folder").clicked() {
                    let _ = std::fs::create_dir_all(&self.params.output);
                    let _ = std::process::Command::new("xdg-open")
                        .arg(&self.params.output)
                        .spawn();
                }
            });

            ui.separator();
            ui.heading("Area");
            ui.label("Right click on the OSM map to set the center.");
            egui::Grid::new("area").num_columns(2).show(ui, |ui| {
                let area = &mut self.params.area;
                ui.label("Latitude");
                ui.add(
                    egui::DragValue::new(&mut area.lat)
                        .speed(0.0001)
                        .range(-85.0..=85.0)
                        .max_decimals(6),
                );
                ui.end_row();
                ui.label("Longitude");
                ui.add(
                    egui::DragValue::new(&mut area.lon)
                        .speed(0.0001)
                        .range(-180.0..=180.0)
                        .max_decimals(6),
                );
                ui.end_row();
                ui.label("Width (m)");
                ui.add(
                    egui::DragValue::new(&mut area.width_m)
                        .speed(10.0)
                        .range(50.0..=4000.0),
                );
                ui.end_row();
                ui.label("Height (m)");
                ui.add(
                    egui::DragValue::new(&mut area.height_m)
                        .speed(10.0)
                        .range(50.0..=4000.0),
                );
                ui.end_row();
            });
            let (pw, ph) = self.params.area.pixels();
            ui.label(format!("Image: {pw} x {ph} px (5 px/m)"));
            if pw * ph > 6000 * 6000 {
                ui.colored_label(
                    Color32::YELLOW,
                    "Large map: generation needs a lot of memory.",
                );
            }
            if ui.button("Center OSM view on area").clicked() {
                self.memory
                    .center_at(lat_lon(self.params.area.lat, self.params.area.lon));
            }

            ui.separator();
            ui.heading("Climate");
            let current = self
                .climates
                .iter()
                .find(|(id, _)| *id == self.params.climate)
                .map(|(_, name)| name.clone())
                .unwrap_or_else(|| format!("{} (missing!)", self.params.climate));
            egui::ComboBox::from_id_salt("climate")
                .selected_text(current)
                .show_ui(ui, |ui| {
                    for (id, name) in &self.climates {
                        ui.selectable_value(&mut self.params.climate, id.clone(), name);
                    }
                });
            ui.horizontal(|ui| {
                ui.label("Seed");
                ui.add(egui::DragValue::new(&mut self.params.seed));
            });

            ui.separator();
            let p = &mut self.params;
            egui::CollapsingHeader::new("Ground").show(ui, |ui| {
                slider(
                    ui,
                    "Variation scale (m)",
                    &mut p.ground.variation_scale_m,
                    10.0..=200.0,
                );
                slider(
                    ui,
                    "Variation strength",
                    &mut p.ground.variation_strength,
                    0.0..=1.0,
                );
                slider(ui, "Edges width (m)", &mut p.ground.edge_width_m, 0.0..=8.0);
                slider(
                    ui,
                    "Field margins (m)",
                    &mut p.ground.field_margin_m,
                    0.0..=6.0,
                );
            });
            egui::CollapsingHeader::new("Roads").show(ui, |ui| {
                slider(ui, "Width factor", &mut p.roads.width_factor, 0.5..=2.0);
                slider(ui, "Verge (m)", &mut p.roads.verge_m, 0.0..=3.0);
                slider(ui, "Border shading", &mut p.roads.shading, 0.0..=1.0);
                ui.checkbox(&mut p.roads.ruts, "Wheel ruts on tracks");
            });
            egui::CollapsingHeader::new("Buildings").show(ui, |ui| {
                slider(
                    ui,
                    "Level height (m)",
                    &mut p.buildings.level_height_m,
                    2.0..=5.0,
                );
                slider(
                    ui,
                    "Default levels",
                    &mut p.buildings.default_levels,
                    1.0..=6.0,
                );
                slider(
                    ui,
                    "Min area (m²)",
                    &mut p.buildings.min_area_m2,
                    0.0..=50.0,
                );
                slider(ui, "Interior walls (m)", &mut p.buildings.wall_m, 0.2..=1.5);
            });
            egui::CollapsingHeader::new("Trees").show(ui, |ui| {
                slider(
                    ui,
                    "Forest spacing (m)",
                    &mut p.trees.forest_spacing_m,
                    2.0..=20.0,
                );
                slider(
                    ui,
                    "Orchard spacing (m)",
                    &mut p.trees.orchard_spacing_m,
                    3.0..=20.0,
                );
                slider(
                    ui,
                    "Row spacing (m)",
                    &mut p.trees.row_spacing_m,
                    3.0..=20.0,
                );
                slider(ui, "Crown min (m)", &mut p.trees.crown_min_m, 2.0..=15.0);
                slider(ui, "Crown max (m)", &mut p.trees.crown_max_m, 3.0..=20.0);
                p.trees.crown_max_m = p.trees.crown_max_m.max(p.trees.crown_min_m + 0.5);
                slider(
                    ui,
                    "Scattered (/ha)",
                    &mut p.trees.scattered_per_ha,
                    0.0..=10.0,
                );
                slider(
                    ui,
                    "Along hedges (m, 0=none)",
                    &mut p.trees.hedge_tree_spacing_m,
                    0.0..=60.0,
                );
                ui.checkbox(&mut p.trees.only_data_trees, "Only trees of the data");
                ui.checkbox(&mut p.trees.canopy, "Forest canopy painted in background");
                slider(
                    ui,
                    "Canopy crown min (m)",
                    &mut p.trees.canopy_crown_min_m,
                    2.0..=15.0,
                );
                slider(
                    ui,
                    "Canopy crown max (m)",
                    &mut p.trees.canopy_crown_max_m,
                    3.0..=20.0,
                );
                p.trees.canopy_crown_max_m = p
                    .trees
                    .canopy_crown_max_m
                    .max(p.trees.canopy_crown_min_m + 0.5);
                slider(
                    ui,
                    "Canopy decor spacing (m)",
                    &mut p.trees.canopy_tree_spacing_m,
                    4.0..=40.0,
                );
                slider(
                    ui,
                    "Dense underbrush",
                    &mut p.trees.dense_underbrush,
                    0.0..=1.0,
                );
                slider(
                    ui,
                    "Forest light border (m)",
                    &mut p.trees.forest_edge_m,
                    0.0..=20.0,
                );
            });
            egui::CollapsingHeader::new("Shadows").show(ui, |ui| {
                slider(ui, "Length factor", &mut p.shadows.length_factor, 0.0..=1.5);
                slider(ui, "Trees opacity", &mut p.shadows.tree_opacity, 0.0..=1.0);
                slider(
                    ui,
                    "Buildings opacity",
                    &mut p.shadows.building_opacity,
                    0.0..=1.0,
                );
                slider(
                    ui,
                    "Hedges opacity",
                    &mut p.shadows.hedge_opacity,
                    0.0..=1.0,
                );
                slider(ui, "Softness (m)", &mut p.shadows.softness_m, 0.0..=3.0);
            });
            egui::CollapsingHeader::new("Relief").show(ui, |ui| {
                slider(ui, "Hillshade", &mut p.relief.hillshade, 0.0..=1.0);
                slider(ui, "Exaggeration", &mut p.relief.exaggeration, 0.5..=10.0);
            });
            egui::CollapsingHeader::new("Extraction").show(ui, |ui| {
                ui.label("Overpass URL");
                ui.text_edit_singleline(&mut p.extraction.overpass_url);
                ui.horizontal(|ui| {
                    ui.label("Elevation zoom");
                    ui.add(egui::DragValue::new(&mut p.extraction.height_zoom).range(10..=15));
                });
                ui.horizontal(|ui| {
                    ui.label("Margin (m)");
                    ui.add(egui::DragValue::new(&mut p.extraction.margin_m).range(0.0..=300.0));
                });
                ui.horizontal(|ui| {
                    ui.label("Resume after error, wait (s)");
                    ui.add(egui::DragValue::new(&mut p.extraction.retry_wait_s).range(5..=3600));
                });
                ui.horizontal(|ui| {
                    ui.label("Max resumes (0 = unlimited)");
                    ui.add(egui::DragValue::new(&mut p.extraction.max_retries).range(0..=1000));
                });
                ui.label("Existing vector data folder (empty = download OSM)");
                let mut source = p
                    .extraction
                    .source_dir
                    .as_ref()
                    .map(|d| d.display().to_string())
                    .unwrap_or_default();
                if ui.text_edit_singleline(&mut source).changed() {
                    p.extraction.source_dir =
                        (!source.trim().is_empty()).then(|| source.trim().into());
                }
            });
            if ui.button("Reset parameters (keep area)").clicked() {
                let area = self.params.area;
                let (name, output) = (self.params.name.clone(), self.params.output.clone());
                self.params = Params {
                    area,
                    name,
                    output,
                    ..Default::default()
                };
            }

            ui.separator();
            ui.checkbox(&mut self.force_extract, "Force OSM re-download");
            ui.horizontal(|ui| {
                if ui.button("⬇ Extract OSM only").clicked() {
                    self.start(true);
                }
                if ui
                    .add(egui::Button::new(
                        egui::RichText::new("▶ Generate map").strong(),
                    ))
                    .clicked()
                {
                    self.start(false);
                }
            });
        });
        self.stop_button(ui);
    }

    fn map_view(&mut self, ui: &mut egui::Ui) {
        let area = self.params.area;
        let bbox = area.bbox();
        let mut clicked = None;
        let center = lat_lon(area.lat, area.lon);
        walkers::Map::new(Some(&mut self.tiles), &mut self.memory, center).show(
            ui,
            |ui, response, projector, _| {
                let a = projector.project(lat_lon(bbox.north, bbox.west)).to_pos2();
                let b = projector.project(lat_lon(bbox.south, bbox.east)).to_pos2();
                let rect = egui::Rect::from_two_pos(a, b);
                ui.painter().rect(
                    rect,
                    0.0,
                    Color32::from_rgba_unmultiplied(255, 120, 0, 30),
                    Stroke::new(2.0, Color32::from_rgb(255, 120, 0)),
                    egui::StrokeKind::Middle,
                );
                let c = projector.project(center).to_pos2();
                ui.painter()
                    .circle_filled(c, 4.0, Color32::from_rgb(255, 60, 0));
                if response.secondary_clicked()
                    && let Some(pos) = response.interact_pointer_pos()
                {
                    let position = projector.unproject(pos.to_vec2());
                    clicked = Some((position.y(), position.x()));
                }
            },
        );
        if let Some((lat, lon)) = clicked
            && !self.running()
        {
            self.params.area.lat = (lat * 1e6).round() / 1e6;
            self.params.area.lon = (lon * 1e6).round() / 1e6;
        }
        egui::Area::new(egui::Id::new("attribution"))
            .anchor(egui::Align2::RIGHT_BOTTOM, [-8.0, -8.0])
            .show(ui.ctx(), |ui| {
                ui.label(
                    egui::RichText::new("© OpenStreetMap contributors")
                        .small()
                        .background_color(Color32::from_black_alpha(160)),
                );
            });
    }

    fn image_view(&mut self, ui: &mut egui::Ui) {
        let Some((_, texture)) = self.textures.iter().find(|(t, _)| *t == self.tab) else {
            ui.label("Nothing generated yet (or file missing in output folder).");
            return;
        };
        ui.horizontal(|ui| {
            ui.label("Zoom");
            ui.add(egui::Slider::new(&mut self.zoom, 0.05..=4.0).logarithmic(true));
        });
        let size = texture.size_vec2();
        let scale = if self.tab == Tab::Terrain {
            self.zoom * 5.0
        } else {
            self.zoom
        };
        egui::ScrollArea::both().show(ui, |ui| {
            ui.image((texture.id(), Vec2::new(size.x * scale, size.y * scale)));
        });
    }
}

fn slider(ui: &mut egui::Ui, label: &str, value: &mut f32, range: std::ops::RangeInclusive<f32>) {
    ui.add(egui::Slider::new(value, range).text(label));
}

fn directories_cache() -> Option<PathBuf> {
    std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".cache/oc_mapmaker/tiles"))
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = &ui.ctx().clone();
        self.poll_worker(ctx);

        egui::Panel::left("params")
            .resizable(true)
            .default_size(360.0)
            .show(ui, |ui| {
                egui::ScrollArea::vertical().show(ui, |ui| self.side_panel(ui));
            });

        egui::Panel::bottom("progress")
            .resizable(true)
            .default_size(160.0)
            .show(ui, |ui| {
                let state = self.progress.snapshot();
                ui.horizontal(|ui| {
                    if self.running() {
                        ui.spinner();
                    }
                    self.stop_button(ui);
                    ui.add(
                        egui::ProgressBar::new(state.fraction)
                            .text(state.step.clone())
                            .show_percentage(),
                    );
                });
                if let Some(error) = &self.last_error {
                    ui.colored_label(Color32::LIGHT_RED, error);
                }
                egui::ScrollArea::vertical()
                    .stick_to_bottom(true)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        for line in &state.logs {
                            ui.monospace(line);
                        }
                    });
            });

        egui::CentralPanel::default().show(ui, |ui| {
            ui.horizontal(|ui| {
                for (tab, label, _) in Tab::ALL {
                    ui.selectable_value(&mut self.tab, tab, label);
                }
            });
            ui.separator();
            match self.tab {
                Tab::Map => self.map_view(ui),
                _ => self.image_view(ui),
            }
        });
    }

    fn save(&mut self, storage: &mut dyn eframe::Storage) {
        eframe::set_value(storage, STORAGE_KEY, &self.params);
    }

    fn on_exit(&mut self) {
        self.progress.cancel();
    }
}
