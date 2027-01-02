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
use crate::ha_launcher::client::ui_theme::color;
use crate::ha_launcher::rimefell_design::{self as d, SafeArea};
use sunrise_client_lib::font::Patch;
use crate::ha_launcher::rimefell_ui::{self, Act, View};

// Re-rendered for the Rimefell shell, which the launcher draws again (RIMEFELL_SHELL = true).
// A commit here is what fires frames-render, now that manual dispatch is unavailable on this branch.
// Rendered on the head the morning build comes from, with the shim answering the version.
// A commit here is also what fires frames-render, now that the workflow watches app source.
type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

fn main() -> Result<()> {
    let out = std::env::args()
        .nth(1)
        .map_or_else(|| PathBuf::from("frames"), PathBuf::from);
    std::fs::create_dir_all(&out)?;

    let atlas = build_atlas()?;
    self_check(&atlas)?;
    // The design's own near-black, in the RGBA order the canvas holds: what a frame shows where
    // nothing is drawn. The Ui leaves those pixels untouched, so without this they stayed
    // transparent and read as white.
    let clear = rgba_of(d::RAIL);
    let mut summary = String::new();
    // The Ui caches a glyph's place in the atlas and only hands its pixels over the first time it
    // draws it, so the patches of page one never come back on page two. Keeping every patch we
    // have been given is what makes the later pages' text as complete as the home screen's.
    let mut uploaded: Vec<Patch> = Vec::new();

    // The launcher is landscape; the design is 2400x1080. The portrait pass is here so the reflow
    // can be looked at too, not because the app runs that way.
    let screens: [(&str, usize, [u32; 2], Option<Act>); 18] = [
        ("home", 0, [2400, 1080], None),
        ("news", 1, [2400, 1080], None),
        ("instances", 2, [2400, 1080], None),
        ("mods", 3, [2400, 1080], None),
        ("cosmetics", 4, [2400, 1080], None),
        ("themes", 5, [2400, 1080], None),
        ("screenshots", 6, [2400, 1080], None),
        ("servers", 7, [2400, 1080], None),
        ("profile", 8, [2400, 1080], None),
        ("store", 9, [2400, 1080], None),
        ("settings", 10, [2400, 1080], None),
        ("help", 11, [2400, 1080], None),
        ("home-portrait", 0, [1080, 2400], None),
        // The same pages with one control held down, driven through the shell's own press state:
        // this is what a finger sees on the frame it lands, and the only way to see whether the
        // pressed outline is actually there.
        ("home-pressed", 0, [2400, 1080], Some(Act::Launch)),
        ("servers-pressed", 7, [2400, 1080], Some(Act::Connect(0))),
        ("settings-pressed", 10, [2400, 1080], Some(Act::SettingsCard(0))),
        ("help-pressed", 11, [2400, 1080], Some(Act::HelpTopic(0))),
        ("mods-pressed", 3, [2400, 1080], Some(Act::PageAction)),
    ];

    for (name, page, [w, h], pressed) in screens {
        let mut batch = HudBatch::scratch([w, h]);
        let (density, dp_w, dp_h) = {
            let mut ui = Ui::mobile(&atlas, &mut batch, (0.0, 0.0));
            let (dp_w, dp_h, density) = (ui.w, ui.h, ui.density);
            let servers = rimefell_ui::servers();
            let view = View {
                active: page,
                account: "NoxTheOg",
                // The design's own figures, so the frames show the bar as it is meant to look.
                online: Some(39_400),
                unread: Some(12),
                launching: false,
                servers: &servers,
                status: None,
                // The home screen's search field and profile chip: empty and unselected, which is
                // the state a player opens the launcher in.
                query: "",
                searching: false,
                profile: "Profile 1",
                profile_index: 0,
            };
            rimefell_ui::set_active(page);
            rimefell_ui::set_pressed(pressed);
            rimefell_ui::draw(&mut ui, dp_w, dp_h, SafeArea::ZERO, &view);
            rimefell_ui::set_pressed(None);
            ui.finish();
            (density, dp_w, dp_h)
        };
        uploaded.append(&mut batch.patches);
        let pixels = rasterise(&batch, &uploaded, &atlas, w, h, density, clear);
        let path = out.join(format!("{name}.png"));
        write_png(&path, w, h, &pixels)?;
        let line = format!(
            "{name}: {w}x{h} px, density {density:.2}, {dp_w:.0}x{dp_h:.0} dp, {} quads",
            batch.vertices.len() / 6
        );
        println!("{line}");
        summary.push_str(&line);
        summary.push('\n');
    }
    // The Servers page scrolled, beside the same page at the top. The demo data holds six servers
    // and the list shows nine rows, so on its own that page cannot travel at all: the six are
    // repeated here to give the scroll somewhere to go, and the summary line says so.
    {
        let mut batch = HudBatch::scratch([2400, 1080]);
        let (density, dp_w, dp_h) = {
            let mut ui = Ui::mobile(&atlas, &mut batch, (0.0, 0.0));
            let (dp_w, dp_h, density) = (ui.w, ui.h, ui.density);
            let mut many = rimefell_ui::servers();
            let again = many.clone();
            many.extend(again);
            let view = View {
                active: 7,
                account: "NoxTheOg",
                online: Some(39_400),
                unread: Some(12),
                launching: false,
                servers: &many,
                status: None,
                query: "",
                searching: false,
                profile: "Profile 1",
                profile_index: 0,
            };
            rimefell_ui::set_active(7);
            // Two rows down, in dp: the page clamps this to what the list can actually travel.
            rimefell_ui::set_scroll(7, 156.0);
            rimefell_ui::draw(&mut ui, dp_w, dp_h, SafeArea::ZERO, &view);
            ui.finish();
            (density, dp_w, dp_h)
        };
        uploaded.append(&mut batch.patches);
        let pixels = rasterise(&batch, &uploaded, &atlas, 2400, 1080, density, clear);
        write_png(&out.join("servers-scrolled.png"), 2400, 1080, &pixels)?;
        let line = format!(
            "servers-scrolled: 2400x1080 px, density {density:.2}, {dp_w:.0}x{dp_h:.0} dp, {} quads, \
             Servers scrolled by 156 dp over a doubled list (six servers, list shows nine rows)",
            batch.vertices.len() / 6
        );
        println!("{line}");
        summary.push_str(&line);
        summary.push('\n');
        rimefell_ui::set_scroll(7, 0.0);
    }

    std::fs::write(out.join("summary.txt"), summary)?;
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
fn rasterise(
    batch: &HudBatch,
    patches: &[Patch],
    atlas: &HudAtlas,
    w: u32,
    h: u32,
    _density: f32,
    clear: [u8; 4],
) -> Vec<u8> {
    // A batch vertex is in GUI pixels: the Ui takes dp, multiplies by the density and divides by
    // the batch's scale before it writes the vertex. The GPU multiplies by that same scale, which
    // is what turns GUI pixels into the surface's pixels. Using the density here instead put the
    // whole screen into 61% of the frame.
    let scale = batch.scale;
    // The atlas is the size the resource pack gave it; a patch the Ui uploads can sit past that
    // edge. The canvas grows to hold them, while uv keeps measuring against the atlas itself.
    let aw = atlas.width as usize;
    let ah = atlas.height as usize;
    let mut tw = aw;
    let mut th = ah;
    let mut outside = 0usize;
    for patch in patches {
        if patch.x as usize + patch.width as usize > aw || patch.y as usize + patch.height as usize > ah {
            outside += 1;
        }
        tw = tw.max(patch.x as usize + patch.width as usize);
        th = th.max(patch.y as usize + patch.height as usize);
    }
    let mut texture = vec![0u8; tw * th * 4];
    for row in 0..ah.min(atlas.pixels.len() / (aw * 4).max(1)) {
        let source = row * aw * 4;
        let target = row * tw * 4;
        let end = (source + aw * 4).min(atlas.pixels.len());
        texture[target..target + (end - source)].copy_from_slice(&atlas.pixels[source..end]);
    }
    if outside > 0 {
        println!("note: {outside} patch(es) land outside the {aw}x{ah} atlas; canvas grown to {tw}x{th}");
    }
    for patch in patches {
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

    // The batch holds dp; the canvas holds pixels. Every position and every scissor below is
    // multiplied by the density once, here, which leaves the uv maths untouched.
    let mut out = clear.repeat((w as usize) * (h as usize));
    let quads: Vec<Option<[f32; 4]>> = batch.quad_scissors().map(|(_, clip)| clip).collect();
    for (index, quad) in batch.vertices.as_chunks::<6>().0.iter().enumerate() {
        let clip = quads
            .get(index)
            .copied()
            .flatten()
            .map(|c| [c[0] * scale, c[1] * scale, c[2] * scale, c[3] * scale]);
        // The batch stores a quad as a plain triangle list: the first three vertices are one
        // triangle and the last three the other. Taking (0, 1, 2) and (0, 2, 3) instead joins
        // vertices that are not neighbours, which draws long wedges across the frame.
        for corners in [[0usize, 1, 2], [3, 4, 5]] {
            triangle(
                &mut out,
                w,
                h,
                &texture,
                tw,
                aw,
                ah,
                [&quad[corners[0]], &quad[corners[1]], &quad[corners[2]]],
                scale,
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
    aw: usize,
    ah: usize,
    v: [&HudVertex; 3],
    scale: f32,
    clip: Option<[f32; 4]>,
) {
    let (p0, p1, p2) = (
        [v[0].pos[0] * scale, v[0].pos[1] * scale],
        [v[1].pos[0] * scale, v[1].pos[1] * scale],
        [v[2].pos[0] * scale, v[2].pos[1] * scale],
    );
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
    // Colours arrive in the design's own order, 0xAABBGGRR: that is exactly what
    // `color::hex(c, a)` builds, with the low byte of `c` in the red place.
    let channels = |c: u32| {
        [
            ((c >> 24) & 0xff) as u32,
            (c & 0xff) as u32,
            ((c >> 8) & 0xff) as u32,
            ((c >> 16) & 0xff) as u32,
        ]
    };
    let (c0, c1, c2) = (channels(v[0].color), channels(v[1].color), channels(v[2].color));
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
            let (tx, ty) = ((u * aw as f32) as isize, (t * ah as f32) as isize);
            if tx < 0 || ty < 0 || tx >= aw as isize || ty >= ah as isize {
                continue;
            }
            let source = (ty as usize * tw + tx as usize) * 4;
            // Per-vertex colour, interpolated: the Ui draws a gradient as one quad with two
            // different vertex colours, so taking the first vertex's colour would flatten it.
            let mut colour = [0u32; 4];
            for k in 0..4 {
                colour[k] = (b0 * c0[k] as f32 + b1 * c1[k] as f32 + b2 * c2[k] as f32) as u32;
            }
            let (ca, cr, cg, cb) = (colour[0], colour[1], colour[2], colour[3]);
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

/// A colour in the batch's `0xAABBGGRR` order, from the RGBA a person reads.
const fn rgba(r: u8, g: u8, b: u8, a: u8) -> u32 {
    ((a as u32) << 24) | ((b as u32) << 16) | ((g as u32) << 8) | (r as u32)
}

/// A design colour (`color::hex`, `0xAABBGGRR`) as the canvas's RGBA.
const fn rgba_of(c: u32) -> [u8; 4] {
    [(c & 0xff) as u8, ((c >> 8) & 0xff) as u8, ((c >> 16) & 0xff) as u8, (c >> 24) as u8]
}

const UNIT: [[f32; 2]; 4] = [[0., 0.], [1., 0.], [1., 1.], [0., 1.]];

fn vertex(x: f32, y: f32, u: f32, v: f32, color: u32) -> HudVertex {
    HudVertex {
        pos: [x, y],
        uv: [u, v],
        color,
        depth: 0.0,
        glint_uv: [0.0, 0.0],
        light: 0,
        text: 0,
    }
}

/// One quad as the batch stores it: two triangles, the first three vertices then the last three.
fn push_quad(batch: &mut HudBatch, corners: [[f32; 2]; 4], uv: [[f32; 2]; 4], color: u32) {
    for i in [0usize, 1, 2, 3, 0, 2] {
        batch
            .vertices
            .push(vertex(corners[i][0], corners[i][1], uv[i][0], uv[i][1], color));
    }
}

fn pixel(out: &[u8], w: u32, x: u32, y: u32) -> [u8; 4] {
    let i = ((y as usize * w as usize) + x as usize) * 4;
    [out[i], out[i + 1], out[i + 2], out[i + 3]]
}

fn expect(failures: &mut u32, name: &str, got: [u8; 4], want: [u8; 4]) {
    if got == want {
        println!("self-check ok   {name}");
    } else {
        *failures += 1;
        println!("self-check FAIL {name}: got {got:?}, want {want:?}");
    }
}

/// Four cases whose answer is known before the code runs, so a broken rasteriser fails the job
/// loudly instead of quietly producing a frame that looks plausible.
fn self_check(atlas: &HudAtlas) -> Result<()> {
    let clear = rgba_of(d::RAIL);
    let (w, h) = (200u32, 120u32);
    let (tw, th) = (atlas.width, atlas.height);
    let white = || Patch {
        x: 0,
        y: 0,
        width: tw,
        height: th,
        rgba: vec![255u8; (tw as usize) * (th as usize) * 4],
    };
    let mut failures = 0;

    // 1. A solid rectangle paints its own region and nothing outside it.
    let mut batch = HudBatch::scratch([w, h]);
    batch.patches.push(white());
    // These cases feed the rasteriser directly, so they fix the batch scale they are written for.
    batch.scale = 1.0;
    push_quad(
        &mut batch,
        [[10., 20.], [110., 20.], [110., 70.], [10., 70.]],
        UNIT,
        rgba(255, 0, 0, 255),
    );
    let out = rasterise(&batch, &batch.patches, atlas, w, h, 1.0, clear);
    expect(&mut failures, "rect inside", pixel(&out, w, 60, 45), [255, 0, 0, 255]);
    expect(&mut failures, "rect outside", pixel(&out, w, 5, 5), clear);
    expect(&mut failures, "rect past its right edge", pixel(&out, w, 111, 45), clear);

    // 2. Two rectangles that share an edge leave a clean seam and no gap.
    let mut batch = HudBatch::scratch([w, h]);
    batch.patches.push(white());
    // These cases feed the rasteriser directly, so they fix the batch scale they are written for.
    batch.scale = 1.0;
    push_quad(
        &mut batch,
        [[10., 20.], [50., 20.], [50., 70.], [10., 70.]],
        UNIT,
        rgba(255, 0, 0, 255),
    );
    push_quad(
        &mut batch,
        [[50., 20.], [90., 20.], [90., 70.], [50., 70.]],
        UNIT,
        rgba(0, 255, 0, 255),
    );
    let out = rasterise(&batch, &batch.patches, atlas, w, h, 1.0, clear);
    expect(&mut failures, "seam left", pixel(&out, w, 49, 45), [255, 0, 0, 255]);
    expect(&mut failures, "seam right", pixel(&out, w, 50, 45), [0, 255, 0, 255]);

    // 3. A textured quad samples the picture it names, corner to corner.
    let mut batch = HudBatch::scratch([w, h]);
    batch.patches.push(white());
    // These cases feed the rasteriser directly, so they fix the batch scale they are written for.
    batch.scale = 1.0;
    batch.patches.push(Patch {
        x: 0,
        y: 0,
        width: 8,
        height: 8,
        rgba: [0u8, 255, 0, 255].repeat(64),
    });
    let (u1, v1) = (8.0 / tw as f32, 8.0 / th as f32);
    push_quad(
        &mut batch,
        [[100., 10.], [160., 10.], [160., 70.], [100., 70.]],
        [[0., 0.], [u1, 0.], [u1, v1], [0., v1]],
        rgba(255, 255, 255, 255),
    );
    let out = rasterise(&batch, &batch.patches, atlas, w, h, 1.0, clear);
    expect(&mut failures, "textured centre", pixel(&out, w, 130, 40), [0, 255, 0, 255]);
    expect(&mut failures, "textured outside", pixel(&out, w, 99, 40), clear);

    // 4. A skewed quad covers its shape and leaves the corners it does not reach empty.
    let mut batch = HudBatch::scratch([w, h]);
    batch.patches.push(white());
    // These cases feed the rasteriser directly, so they fix the batch scale they are written for.
    batch.scale = 1.0;
    push_quad(
        &mut batch,
        [[10., 10.], [110., 10.], [120., 100.], [0., 100.]],
        UNIT,
        rgba(0, 0, 255, 255),
    );
    let out = rasterise(&batch, &batch.patches, atlas, w, h, 1.0, clear);
    expect(&mut failures, "skew inside", pixel(&out, w, 60, 50), [0, 0, 255, 255]);
    // The left edge runs from (10, 10) to (0, 100): the bottom-left pixel of the box is inside
    // the shape, the one just inside the top-left corner is not.
    expect(&mut failures, "skew top left corner", pixel(&out, w, 2, 12), clear);
    expect(&mut failures, "skew top right corner", pixel(&out, w, 119, 12), clear);

    // The batch's scale is applied once, at the end: the same quad at 2x lands twice as far out.
    let mut batch = HudBatch::scratch([w, h]);
    batch.patches.push(white());
    batch.scale = 2.0;
    push_quad(
        &mut batch,
        [[10., 20.], [110., 20.], [110., 70.], [10., 70.]],
        UNIT,
        rgba(255, 0, 0, 255),
    );
    let out = rasterise(&batch, &batch.patches, atlas, w, h, 1.0, clear);
    expect(&mut failures, "density 2 inside", pixel(&out, w, 120, 90), [255, 0, 0, 255]);
    expect(&mut failures, "density 2 past the old edge", pixel(&out, w, 60, 10), clear);

    // 6. The whole path, through the real Ui, which is what every page actually uses: the Ui lays
    // out in dp and writes GUI pixels into the batch, and the rasteriser has to undo that with the
    // batch's own scale. The synthetic cases above cannot catch a mistake in that conversion.
    let mut batch = HudBatch::scratch([w, h]);
    batch.patches.push(white());
    let density = {
        let mut ui = Ui::mobile(atlas, &mut batch, (0.0, 0.0));
        let density = ui.density;
        let (dw, dh) = (ui.w, ui.h);
        ui.fill(
            dw * 0.25,
            dh * 0.25,
            dw * 0.25,
            dh * 0.25,
            rgba(255, 0, 0, 255),
        );
        ui.finish();
        density
    };
    let out = rasterise(&batch, &batch.patches, atlas, w, h, density, clear);
    expect(
        &mut failures,
        "through the Ui, the middle of the fill",
        pixel(&out, w, (w as f32 * 0.375) as u32, (h as f32 * 0.375) as u32),
        [255, 0, 0, 255],
    );
    expect(
        &mut failures,
        "through the Ui, left of the fill",
        pixel(&out, w, (w as f32 * 0.1) as u32, (h as f32 * 0.375) as u32),
        clear,
    );
    expect(
        &mut failures,
        "through the Ui, below the fill",
        pixel(&out, w, (w as f32 * 0.375) as u32, (h as f32 * 0.85) as u32),
        clear,
    );

    // 7. The app's own design tokens, straight through: not a colour this file made up, but the
    // values the screens actually pass. An earlier frame drew the rail as 17,9,5 against its token
    // 5,9,17 and the accent as 61,255,182 against 182,255,61, and no case above could see it
    // because they all fed in their own colours.
    for (name, token, want) in [
        ("design token RAIL", color::hex(0x050911, 255), [0x05u8, 0x09, 0x11, 255]),
        ("design token ACCENT", color::hex(0xB6FF3D, 255), [0xB6u8, 0xFF, 0x3D, 255]),
    ] {
        let mut batch = HudBatch::scratch([w, h]);
        batch.patches.push(white());
        batch.scale = 1.0;
        push_quad(
            &mut batch,
            [[10., 20.], [110., 20.], [110., 70.], [10., 70.]],
            UNIT,
            token,
        );
        let out = rasterise(&batch, &batch.patches, atlas, w, h, 1.0, clear);
        expect(&mut failures, name, pixel(&out, w, 60, 45), want);
    }

    if failures > 0 {
        return Err(format!("{failures} rasteriser self-check case(s) failed").into());
    }
    println!("self-check: all cases passed");
    Ok(())
}
