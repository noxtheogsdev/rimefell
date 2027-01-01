//! Renders the Rimefell launcher screens to PNG files, headlessly.
//!
//! This is the real thing: the same `Ui`, the same shell code and the same atlas the app draws
//! with. The only difference is the last step, where the GPU would turn the batch into pixels: here
//! the batch is rasterised in software, so a CI job can look at the screens without a device.
//!
//! The launcher module itself is compiled for Android only, so this binary brings the screens'
//! own files in through `rimefell_frames_shim`, which points at them where they live instead of
//! copying them: the frames come from the code that ships, not from a second version of it.
//!
//! Usage: `cargo run -p sunrise-client-lib --example rimefell_frames -- [OUTPUT_DIR]`

#[path = "rimefell_frames_shim.rs"]
mod ha_launcher;

use std::path::PathBuf;
use sunrise_client_lib::{
    android_control_theme::Ui,
    hud::{HudAtlas, HudBatch, HudVertex},
};
use crate::ha_launcher::rimefell_design::SafeArea;
use crate::ha_launcher::rimefell_ui::{self, View};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

fn main() -> Result<()> {
    let out = std::env::args()
        .nth(1)
        .map_or_else(|| PathBuf::from("frames"), PathBuf::from);
    std::fs::create_dir_all(&out)?;

    let atlas = build_atlas()?;

    // The launcher is landscape; the design is 2400x1080. The portrait pass is here so the reflow
    // can be looked at too, not because the app runs that way.
    let screens: [(&str, usize, [u32; 2]); 13] = [
        ("home", 0, [2400, 1080]),
        ("news", 1, [2400, 1080]),
        ("instances", 2, [2400, 1080]),
        ("mods", 3, [2400, 1080]),
        ("cosmetics", 4, [2400, 1080]),
        ("themes", 5, [2400, 1080]),
        ("screenshots", 6, [2400, 1080]),
        ("servers", 7, [2400, 1080]),
        ("profile", 8, [2400, 1080]),
        ("store", 9, [2400, 1080]),
        ("settings", 10, [2400, 1080]),
        ("help", 11, [2400, 1080]),
        ("home-portrait", 0, [1080, 2400]),
    ];

    for (name, page, [w, h]) in screens {
        let mut batch = HudBatch::scratch([w, h]);
        let (density, dp_w, dp_h) = {
            let mut ui = Ui::mobile(&atlas, &mut batch, (0.0, 0.0));
            let (dp_w, dp_h, density) = (ui.w, ui.h, ui.density);
            let servers = rimefell_ui::servers();
            let view = View {
                active: page,
                account: "NoxTheOg",
                online: None,
                unread: None,
                launching: false,
                servers: &servers,
            };
            rimefell_ui::set_active(page);
            rimefell_ui::draw(&mut ui, dp_w, dp_h, SafeArea::ZERO, &view);
            ui.finish();
            (density, dp_w, dp_h)
        };
        let pixels = rasterise(&batch, &atlas, w, h);
        let path = out.join(format!("{name}.png"));
        write_png(&path, w, h, &pixels)?;
        println!(
            "{name}: {w}x{h} px, density {density:.2}, {dp_w:.0}x{dp_h:.0} dp, {} quads",
            batch.vertices.len() / 6
        );
    }
    Ok(())
}

/// The atlas the shell draws through. It carries the bundled fonts and takes the shell's own
/// pictures as they are asked for, so its resource root stays empty: no game files are read.
fn build_atlas() -> Result<HudAtlas> {
    let root = std::env::temp_dir().join("rimefell-frames-root");
    let atlases = root.join("assets/minecraft/atlases");
    std::fs::create_dir_all(&atlases)?;
    std::fs::write(atlases.join("gui.json"), r#"{"sources":[]}"#)?;
    Ok(HudAtlas::build(
        &sunrise_assets::resource_source::ResourceSource::directory(root),
    )?)
}

/// The batch as pixels: the atlas, with this frame's patches written into it, sampled by each
/// triangle exactly as the shader would sample it, blended source-over, gated by its scissor.
fn rasterise(batch: &HudBatch, atlas: &HudAtlas, w: u32, h: u32) -> Vec<u8> {
    let tw = atlas.width as usize;
    let th = atlas.height as usize;
    let mut texture = vec![0u8; tw * th * 4];
    let known = atlas.pixels.len().min(texture.len());
    texture[..known].copy_from_slice(&atlas.pixels[..known]);
    for patch in &batch.patches {
        for row in 0..patch.height {
            for column in 0..patch.width {
                let (sx, sy) = (patch.x + column, patch.y + row);
                if sx as usize >= tw || sy as usize >= th {
                    continue;
                }
                let source = ((row * patch.width + column) * 4) as usize;
                if source + 4 > patch.rgba.len() {
                    continue;
                }
                let target = (sy as usize * tw + sx as usize) * 4;
                texture[target..target + 4].copy_from_slice(&patch.rgba[source..source + 4]);
            }
        }
    }

    let mut out = vec![0u8; (w as usize) * (h as usize) * 4];
    let quads: Vec<Option<[f32; 4]>> = batch.quad_scissors().map(|(_, clip)| clip).collect();
    for (index, quad) in batch.vertices.as_chunks::<6>().0.iter().enumerate() {
        let clip = quads.get(index).copied().flatten();
        for corners in [[0usize, 1, 2], [0, 2, 3]] {
            triangle(
                &mut out,
                w,
                h,
                &texture,
                tw,
                th,
                [&quad[corners[0]], &quad[corners[1]], &quad[corners[2]]],
                clip,
            );
        }
    }
    out
}

fn triangle(
    out: &mut [u8],
    w: u32,
    h: u32,
    texture: &[u8],
    tw: usize,
    th: usize,
    v: [&HudVertex; 3],
    clip: Option<[f32; 4]>,
) {
    let (p0, p1, p2) = (v[0].pos, v[1].pos, v[2].pos);
    let area = (p1[0] - p0[0]) * (p2[1] - p0[1]) - (p2[0] - p0[0]) * (p1[1] - p0[1]);
    if area.abs() < 1e-6 {
        return;
    }
    let mut min_x = p0[0].min(p1[0]).min(p2[0]).floor().max(0.0);
    let mut min_y = p0[1].min(p1[1]).min(p2[1]).floor().max(0.0);
    let mut max_x = p0[0].max(p1[0]).max(p2[0]).ceil().min(w as f32);
    let mut max_y = p0[1].max(p1[1]).max(p2[1]).ceil().min(h as f32);
    if let Some([cx0, cy0, cx1, cy1]) = clip {
        min_x = min_x.max(cx0.floor());
        min_y = min_y.max(cy0.floor());
        max_x = max_x.min(cx1.ceil());
        max_y = max_y.min(cy1.ceil());
    }
    if max_x <= min_x || max_y <= min_y {
        return;
    }
    let color = v[0].color;
    let (ca, cr, cg, cb) = (
        ((color >> 24) & 0xff) as u32,
        (color & 0xff) as u32,
        ((color >> 8) & 0xff) as u32,
        ((color >> 16) & 0xff) as u32,
    );
    for y in min_y as u32..max_y as u32 {
        for x in min_x as u32..max_x as u32 {
            let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
            let b0 = ((p1[0] - px) * (p2[1] - py) - (p2[0] - px) * (p1[1] - py)) / area;
            let b1 = ((p2[0] - px) * (p0[1] - py) - (p0[0] - px) * (p2[1] - py)) / area;
            let b2 = 1.0 - b0 - b1;
            if b0 < 0.0 || b1 < 0.0 || b2 < 0.0 {
                continue;
            }
            let u = b0 * v[0].uv[0] + b1 * v[1].uv[0] + b2 * v[2].uv[0];
            let t = b0 * v[0].uv[1] + b1 * v[1].uv[1] + b2 * v[2].uv[1];
            let (tx, ty) = ((u * tw as f32) as isize, (t * th as f32) as isize);
            if tx < 0 || ty < 0 || tx >= tw as isize || ty >= th as isize {
                continue;
            }
            let source = (ty as usize * tw + tx as usize) * 4;
            let alpha = ca * texture[source + 3] as u32 / 255;
            if alpha == 0 {
                continue;
            }
            let sr = cr * texture[source] as u32 / 255;
            let sg = cg * texture[source + 1] as u32 / 255;
            let sb = cb * texture[source + 2] as u32 / 255;
            let target = ((y as usize * w as usize) + x as usize) * 4;
            let inv = 255 - alpha;
            for (channel, value) in [(0usize, sr), (1, sg), (2, sb)] {
                out[target + channel] =
                    ((value * alpha + out[target + channel] as u32 * inv) / 255) as u8;
            }
            out[target + 3] = (alpha + out[target + 3] as u32 * inv / 255).min(255) as u8;
        }
    }
}

fn write_png(path: &std::path::Path, w: u32, h: u32, rgba: &[u8]) -> Result<()> {
    let file = std::fs::File::create(path)?;
    let mut encoder = png::Encoder::new(std::io::BufWriter::new(file), w, h);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.write_header()?.write_image_data(rgba)?;
    Ok(())
}
