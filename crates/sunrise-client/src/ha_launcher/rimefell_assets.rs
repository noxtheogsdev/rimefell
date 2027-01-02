//! The pictures the shell draws: the approved background, its blurred copy, and the six server
//! icons.
//!
//! They are compiled into the binary rather than read through the APK's asset manager: the
//! launcher already ships its atlas and fonts that way, and it keeps the JNI surface unchanged. A
//! picture is decoded once, on its first use, and kept for the life of the process.

use std::cell::RefCell;
use std::io::Cursor;

/// A decoded picture, in the RGBA order the `Ui` uploads.
pub struct Picture {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// The bytes for a key. Keys are the ones the shell asks for, not file names.
fn bytes(key: &str) -> Option<&'static [u8]> {
    Some(match key {
        "bg" => include_bytes!("../../assets/rimefell/rimefell-bg.png"),
        "bg-blur" => include_bytes!("../../assets/rimefell/rimefell-bg-blur.png"),
        "card" => include_bytes!("../../assets/rimefell/rimefell-card.png"),
        "firemc" => include_bytes!("../../assets/rimefell/logo-firemc.png"),
        "minewind" => include_bytes!("../../assets/rimefell/logo-minewind.png"),
        "applemc" => include_bytes!("../../assets/rimefell/logo-applemc.png"),
        "battlepie" => include_bytes!("../../assets/rimefell/logo-battlepie.png"),
        "goldenelytra" => include_bytes!("../../assets/rimefell/logo-goldenelytra.png"),
        "nexcoremc" => include_bytes!("../../assets/rimefell/logo-nexcoremc.png"),
        _ => return None,
    })
}

/// Decodes a PNG into RGBA. Palette and greyscale files are expanded first, so every picture comes
/// out in one layout whatever the artist shipped.
fn decode(bytes: &[u8]) -> Option<Picture> {
    let mut decoder = png::Decoder::new(Cursor::new(bytes));
    decoder.set_transformations(png::Transformations::EXPAND);
    let mut reader = decoder.read_info().ok()?;
    // `png` hands the buffer size back as an `Option` in this tree: too large is `None`, not a
    // panic, so a bad file is simply a picture that is not there.
    let mut buffer = vec![0; reader.output_buffer_size()?];
    let info = reader.next_frame(&mut buffer).ok()?;
    let stride = match info.color_type {
        png::ColorType::Rgba => 4,
        png::ColorType::Rgb => 3,
        png::ColorType::Grayscale => 1,
        png::ColorType::GrayscaleAlpha => 2,
        png::ColorType::Indexed => return None,
    };
    buffer.truncate(info.width as usize * info.height as usize * stride);
    let rgba = match info.color_type {
        png::ColorType::Rgba => buffer,
        png::ColorType::Rgb => buffer
            .chunks_exact(3)
            .flat_map(|p| [p[0], p[1], p[2], 255])
            .collect(),
        png::ColorType::Grayscale => buffer
            .iter()
            .flat_map(|g| [*g, *g, *g, 255])
            .collect(),
        png::ColorType::GrayscaleAlpha => buffer
            .chunks_exact(2)
            .flat_map(|p| [p[0], p[0], p[0], p[1]])
            .collect(),
        png::ColorType::Indexed => return None,
    };
    Some(Picture {
        width: info.width,
        height: info.height,
        rgba,
    })
}

/// The largest each picture may be. The atlas region pictures share with the interface's text is
/// 2048x1024 (`sunrise/ui-text`, crates/sunrise-client-render/src/hud/atlas.rs), and
/// `ui_theme::place` refuses anything bigger than that without forgetting it. A picture that is too
/// big is not an error here: it is halved until it fits, so a full-screen photograph arrives as a
/// smaller one instead of as no background at all.
fn cap(key: &str) -> (u32, u32) {
    match key {
        // The launcher's background and its blurred copy are standalone textures, not atlas entries
        // (see `HudAtlas::put_picture`), so the cap only guards against a texture larger than any
        // device will take. The background keeps its own size; the blurred copy is a soft wash, so
        // it is halved to a quarter of the memory for no visible difference.
        "bg" => (2048, 2048),
        "bg-blur" => (512, 512),
        // The instance card's picture is a standalone texture too, and the card is a few hundred dp
        // across at most, so 1280 wide is more than any phone can show.
        "card" => (1280, 1280),
        // The server logos are small to begin with.
        _ => (256, 256),
    }
}

/// Halves a picture: each new pixel is the average of the 2x2 block it replaces. Halving rather than
/// resizing to an arbitrary size keeps the arithmetic exact and adds no resampling artefacts.
fn halve(p: &Picture) -> Picture {
    let (w, h) = ((p.width / 2).max(1), (p.height / 2).max(1));
    let mut rgba = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        for x in 0..w {
            let (x0, y0) = (x * 2, y * 2);
            let mut sum = [0u32; 4];
            let mut count = 0u32;
            for dy in 0..2 {
                for dx in 0..2 {
                    let (sx, sy) = (x0 + dx, y0 + dy);
                    if sx >= p.width || sy >= p.height {
                        continue;
                    }
                    let i = ((sy * p.width + sx) * 4) as usize;
                    for c in 0..4 {
                        sum[c] += u32::from(p.rgba[i + c]);
                    }
                    count += 1;
                }
            }
            let n = count.max(1);
            for c in 0..4 {
                rgba.push((sum[c] / n) as u8);
            }
        }
    }
    Picture {
        width: w,
        height: h,
        rgba,
    }
}

/// Halves a picture until it fits its cap.
fn fit_to(mut p: Picture, cap: (u32, u32)) -> Picture {
    while p.width > cap.0 || p.height > cap.1 {
        if p.width < 2 || p.height < 2 {
            break;
        }
        p = halve(&p);
    }
    p
}

thread_local! {
    /// Decoded pictures, keyed by the same name the shell asks for. `None` records a key that has
    /// no bytes or would not decode, so a missing picture is not retried every frame.
    static CACHE: RefCell<Vec<(&'static str, Option<Box<Picture>>)>> = const { RefCell::new(Vec::new()) };
}

/// Runs `f` with the picture for `key`, or does nothing when there is none. The closure runs while
/// the picture is borrowed, which is what lets the `Ui` take the pixels by reference.
pub fn with<T>(key: &'static str, f: impl FnOnce(&Picture) -> T) -> Option<T> {
    CACHE.with(|cache| {
        let mut cache = cache.borrow_mut();
        if !cache.iter().any(|(name, _)| *name == key) {
            cache.push((
                key,
                bytes(key)
                    .and_then(decode)
                    .map(|p| Box::new(fit_to(p, cap(key)))),
            ));
        }
        cache
            .iter()
            .find(|(name, _)| *name == key)
            .and_then(|(_, picture)| picture.as_deref())
            .map(f)
    })
}

/// Whether a picture is available, without running a draw.
pub fn has(key: &'static str) -> bool {
    with(key, |_| ()).is_some()
}

/// A picture at its own size, pixels copied out of the cache: for the atlas's standalone-texture
/// path, which takes ownership of them. Decoding happens once; registering costs a copy.
pub fn full(key: &'static str) -> Option<Picture> {
    with(key, |p| Picture {
        width: p.width,
        height: p.height,
        rgba: p.rgba.clone(),
    })
}

/// A picture's size, without copying its pixels.
pub fn size(key: &'static str) -> Option<(u32, u32)> {
    with(key, |p| (p.width, p.height))
}
