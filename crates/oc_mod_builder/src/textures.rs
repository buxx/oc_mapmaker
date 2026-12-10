//! Sprite images cache

use std::{collections::HashMap, path::PathBuf};

use eframe::egui::{self, ColorImage, TextureHandle, TextureOptions};

#[derive(Default)]
pub struct Textures {
    cache: HashMap<PathBuf, Result<TextureHandle, String>>,
}

impl Textures {
    pub fn get(&mut self, ctx: &egui::Context, path: &PathBuf) -> Result<TextureHandle, String> {
        self.cache
            .entry(path.clone())
            .or_insert_with(|| {
                let image = image::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
                let rgba = image.to_rgba8();
                let size = [rgba.width() as usize, rgba.height() as usize];
                let color = ColorImage::from_rgba_unmultiplied(size, rgba.as_raw());
                Ok(ctx.load_texture(path.display().to_string(), color, TextureOptions::NEAREST))
            })
            .clone()
    }

    pub fn clear(&mut self) {
        self.cache.clear();
    }
}
