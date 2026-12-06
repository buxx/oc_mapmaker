//! Minimal GIMP XCF writer (RGBA 8 bits layers, RLE compressed).
//!
//! Format reference: GIMP `devel-docs/XCF.md`. We write XCF version 11 (64 bits offsets,
//! readable by GIMP >= 2.10) with "8 bits perceptual" precision.

use std::{
    fs::File,
    io::{BufWriter, Seek, SeekFrom, Write},
    path::Path,
};

use anyhow::{Context, Result};
use image::RgbaImage;

const TILE_SIZE: u32 = 64;

const PROP_END: u32 = 0;
const PROP_ACTIVE_LAYER: u32 = 2;
const PROP_OPACITY: u32 = 6;
const PROP_MODE: u32 = 7;
const PROP_VISIBLE: u32 = 8;
const PROP_OFFSETS: u32 = 15;
const PROP_COMPRESSION: u32 = 17;
const PROP_RESOLUTION: u32 = 19;
const PROP_FLOAT_OPACITY: u32 = 33;

const COMPRESSION_RLE: u8 = 1;
/// "Normal" layer mode (non legacy).
const MODE_NORMAL: u32 = 28;
const BASE_TYPE_RGB: u32 = 0;
const LAYER_TYPE_RGBA: u32 = 1;
/// 8 bits perceptual (gamma) integer.
const PRECISION_U8_PERCEPTUAL: u32 = 150;

/// A layer to write. Layers are given from top to bottom (GIMP order).
pub struct XcfLayer<'a> {
    pub name: String,
    pub image: &'a RgbaImage,
    pub visible: bool,
    /// 0.0 ..= 1.0
    pub opacity: f32,
}

struct Writer<W: Write + Seek> {
    out: W,
}

impl<W: Write + Seek> Writer<W> {
    fn u8(&mut self, v: u8) -> Result<()> {
        Ok(self.out.write_all(&[v])?)
    }
    fn u32(&mut self, v: u32) -> Result<()> {
        Ok(self.out.write_all(&v.to_be_bytes())?)
    }
    fn ptr(&mut self, v: u64) -> Result<()> {
        Ok(self.out.write_all(&v.to_be_bytes())?)
    }
    fn bytes(&mut self, v: &[u8]) -> Result<()> {
        Ok(self.out.write_all(v)?)
    }
    fn string(&mut self, v: &str) -> Result<()> {
        let bytes = v.as_bytes();
        self.u32(bytes.len() as u32 + 1)?;
        self.bytes(bytes)?;
        self.u8(0)
    }
    fn pos(&mut self) -> Result<u64> {
        Ok(self.out.stream_position()?)
    }
    /// Write a placeholder pointer and return its position, to be patched later.
    fn placeholder(&mut self) -> Result<u64> {
        let pos = self.pos()?;
        self.ptr(0)?;
        Ok(pos)
    }
    fn patch(&mut self, at: u64, value: u64) -> Result<()> {
        let back = self.pos()?;
        self.out.seek(SeekFrom::Start(at))?;
        self.ptr(value)?;
        self.out.seek(SeekFrom::Start(back))?;
        Ok(())
    }
    fn prop(&mut self, type_: u32, payload: &[u8]) -> Result<()> {
        self.u32(type_)?;
        self.u32(payload.len() as u32)?;
        self.bytes(payload)
    }
}

/// Write an XCF file of `width` x `height` with given layers (top to bottom).
pub fn write(path: &Path, width: u32, height: u32, layers: &[XcfLayer]) -> Result<()> {
    let file = File::create(path).with_context(|| format!("create {}", path.display()))?;
    let mut w = Writer {
        out: BufWriter::new(file),
    };

    w.bytes(b"gimp xcf v011\0")?;
    w.u32(width)?;
    w.u32(height)?;
    w.u32(BASE_TYPE_RGB)?;
    w.u32(PRECISION_U8_PERCEPTUAL)?;

    // Image properties
    w.prop(PROP_COMPRESSION, &[COMPRESSION_RLE])?;
    let mut resolution = vec![];
    resolution.extend_from_slice(&72f32.to_be_bytes());
    resolution.extend_from_slice(&72f32.to_be_bytes());
    w.prop(PROP_RESOLUTION, &resolution)?;
    w.prop(PROP_END, &[])?;

    let layer_pointers: Vec<u64> = layers
        .iter()
        .map(|_| w.placeholder())
        .collect::<Result<_>>()?;
    w.ptr(0)?;
    // No channels
    w.ptr(0)?;

    for (index, (layer, pointer)) in layers.iter().zip(layer_pointers).enumerate() {
        let start = w.pos()?;
        w.patch(pointer, start)?;
        write_layer(&mut w, layer, index == 0)?;
    }

    w.out.flush()?;
    Ok(())
}

fn write_layer<W: Write + Seek>(w: &mut Writer<W>, layer: &XcfLayer, active: bool) -> Result<()> {
    let (width, height) = layer.image.dimensions();
    w.u32(width)?;
    w.u32(height)?;
    w.u32(LAYER_TYPE_RGBA)?;
    w.string(&layer.name)?;

    if active {
        w.prop(PROP_ACTIVE_LAYER, &[])?;
    }
    let opacity = layer.opacity.clamp(0.0, 1.0);
    w.prop(PROP_OPACITY, &((opacity * 255.0).round() as u32).to_be_bytes())?;
    w.prop(PROP_FLOAT_OPACITY, &opacity.to_be_bytes())?;
    w.prop(PROP_VISIBLE, &u32::from(layer.visible).to_be_bytes())?;
    w.prop(PROP_MODE, &MODE_NORMAL.to_be_bytes())?;
    let mut offsets = vec![];
    offsets.extend_from_slice(&0i32.to_be_bytes());
    offsets.extend_from_slice(&0i32.to_be_bytes());
    w.prop(PROP_OFFSETS, &offsets)?;
    w.prop(PROP_END, &[])?;

    let hierarchy = w.placeholder()?;
    // No mask
    w.ptr(0)?;

    // Hierarchy
    let start = w.pos()?;
    w.patch(hierarchy, start)?;
    w.u32(width)?;
    w.u32(height)?;
    w.u32(4)?;
    let level = w.placeholder()?;
    w.ptr(0)?;

    // Level
    let start = w.pos()?;
    w.patch(level, start)?;
    w.u32(width)?;
    w.u32(height)?;
    let tiles_x = width.div_ceil(TILE_SIZE);
    let tiles_y = height.div_ceil(TILE_SIZE);
    let tile_pointers: Vec<u64> = (0..tiles_x * tiles_y)
        .map(|_| w.placeholder())
        .collect::<Result<_>>()?;
    w.ptr(0)?;

    let mut plane = Vec::with_capacity((TILE_SIZE * TILE_SIZE) as usize);
    let mut encoded = Vec::with_capacity((TILE_SIZE * TILE_SIZE * 4) as usize);
    for ty in 0..tiles_y {
        for tx in 0..tiles_x {
            let x0 = tx * TILE_SIZE;
            let y0 = ty * TILE_SIZE;
            let tw = TILE_SIZE.min(width - x0);
            let th = TILE_SIZE.min(height - y0);
            encoded.clear();
            for channel in 0..4 {
                plane.clear();
                for y in y0..y0 + th {
                    for x in x0..x0 + tw {
                        plane.push(layer.image.get_pixel(x, y).0[channel]);
                    }
                }
                rle(&plane, &mut encoded);
            }
            let start = w.pos()?;
            w.patch(tile_pointers[(ty * tiles_x + tx) as usize], start)?;
            w.bytes(&encoded)?;
        }
    }

    Ok(())
}

/// XCF RLE encoding of one channel plane.
fn rle(data: &[u8], out: &mut Vec<u8>) {
    let mut i = 0;
    while i < data.len() {
        // Length of identical run starting at i
        let mut run = 1;
        while i + run < data.len() && data[i + run] == data[i] && run < 0xffff {
            run += 1;
        }
        if run >= 3 {
            // Short runs encode 1..=127 repeats (opcode 0..=126), opcode 127 is a long run
            if run <= 127 {
                out.push((run - 1) as u8);
            } else {
                out.push(127);
                out.extend_from_slice(&(run as u16).to_be_bytes());
            }
            out.push(data[i]);
            i += run;
            continue;
        }
        // Literal run: until next run of >= 3 identical bytes
        let start = i;
        while i < data.len() && i - start < 0xffff {
            if i + 2 < data.len() && data[i] == data[i + 1] && data[i] == data[i + 2] {
                break;
            }
            i += 1;
        }
        let count = i - start;
        if count <= 127 {
            out.push((256 - count) as u8);
        } else {
            out.push(128);
            out.extend_from_slice(&(count as u16).to_be_bytes());
        }
        out.extend_from_slice(&data[start..i]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Reference decoder (from XCF spec) to check our encoder.
    fn unrle(mut data: &[u8], expected_len: usize) -> Vec<u8> {
        let mut out = vec![];
        while out.len() < expected_len {
            let op = data[0];
            data = &data[1..];
            match op {
                127 => {
                    let n = u16::from_be_bytes([data[0], data[1]]) as usize;
                    out.extend(std::iter::repeat_n(data[2], n));
                    data = &data[3..];
                }
                0..=126 => {
                    out.extend(std::iter::repeat_n(data[0], op as usize + 1));
                    data = &data[1..];
                }
                128 => {
                    let n = u16::from_be_bytes([data[0], data[1]]) as usize;
                    out.extend_from_slice(&data[2..2 + n]);
                    data = &data[2 + n..];
                }
                _ => {
                    let n = 256 - op as usize;
                    out.extend_from_slice(&data[..n]);
                    data = &data[n..];
                }
            }
        }
        out
    }

    #[test]
    fn rle_roundtrip() {
        let mut cases: Vec<Vec<u8>> = vec![
            vec![0; 4096],
            (0..4096).map(|i| (i % 251) as u8).collect(),
            vec![1, 2, 2, 3, 3, 3, 4, 4, 4, 4, 5],
            vec![7],
            vec![7, 7],
            vec![9; 128],
            vec![9; 127],
            vec![9; 129],
        ];
        let mut mixed = vec![];
        for i in 0..300 {
            mixed.extend(std::iter::repeat_n((i % 5) as u8, i % 7));
            mixed.push((i * 13 % 256) as u8);
        }
        cases.push(mixed);
        for case in cases {
            let mut encoded = vec![];
            rle(&case, &mut encoded);
            assert_eq!(unrle(&encoded, case.len()), case);
        }
    }
}

#[cfg(test)]
mod file_tests {
    use super::*;

    /// Write a small XCF (to `XCF_TEST_OUT` if set) to be checked in GIMP.
    #[test]
    fn write_small() {
        let a = RgbaImage::from_fn(130, 70, |x, y| image::Rgba([x as u8, y as u8, 128, 255]));
        let b = RgbaImage::from_fn(130, 70, |x, _| image::Rgba([255, 0, 0, if x > 60 { 200 } else { 0 }]));
        let path = std::env::var("XCF_TEST_OUT")
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|_| std::env::temp_dir().join("oc_mapmaker_test.xcf"));
        write(
            &path,
            130,
            70,
            &[
                XcfLayer { name: "top".into(), image: &b, visible: true, opacity: 0.8 },
                XcfLayer { name: "bottom".into(), image: &a, visible: true, opacity: 1.0 },
            ],
        )
        .unwrap();
    }
}
