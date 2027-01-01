//! Rimefell's launcher screens, drawn over the client's own [`Ui`].
//!
//! Everything here reads its numbers from [`super::rimefell_design`], so the design lives in one
//! file and this one only lays it out. The screens are drawn in the design's 2400x1080 space and
//! converted once, at the top of [`draw`], into the client's dp: the Ui already applies the device
//! density and the player's font scale, so there is no second scale here.
//!
//! The rail's glyphs are drawn in this module rather than added to the shared [`Icon`] enum: that
//! enum's drawing is shared with the game's HUD, and twelve new arms there would touch a surface
//! this change has no business in. They are the design's own shapes, not substitutes for them.
#![allow(dead_code)]

use super::rimefell_design as d;
use super::*;
// `super::*` is the launcher module, which does not re-export the client's drawing types;
// the screens are drawn with the same `Ui` and faces as the rest of the launcher.
use crate::ha_launcher::client::ui_theme::{Face, Ui, color};

/// One rail destination: its name, its glyph, and what sits behind it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RailItem {
    pub name: &'static str,
    pub glyph: Glyph,
}

/// The design's twelve rail glyphs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Glyph {
    Home,
    News,
    Instances,
    Mods,
    Cosmetics,
    Themes,
    Screenshots,
    Servers,
    Profile,
    Store,
    Settings,
    Help,
}

/// The rail, in the order the design draws it. The mapping from each one to a page of the client
/// is the launcher's business (see `launcher_pages`), so it is not repeated here.
pub const RAIL: [RailItem; 12] = [
    RailItem { name: "Home", glyph: Glyph::Home },
    RailItem { name: "News", glyph: Glyph::News },
    RailItem { name: "Instances", glyph: Glyph::Instances },
    RailItem { name: "Mods", glyph: Glyph::Mods },
    RailItem { name: "Cosmetics", glyph: Glyph::Cosmetics },
    RailItem { name: "Themes", glyph: Glyph::Themes },
    RailItem { name: "Screenshots", glyph: Glyph::Screenshots },
    RailItem { name: "Servers", glyph: Glyph::Servers },
    RailItem { name: "Profile", glyph: Glyph::Profile },
    RailItem { name: "Store", glyph: Glyph::Store },
    RailItem { name: "Settings", glyph: Glyph::Settings },
    RailItem { name: "Help", glyph: Glyph::Help },
];

/// What the screens show beyond their layout.
pub struct View<'a> {
    /// The rail item that is lit.
    pub active: usize,
    /// The launcher's account name, and how many players are online across the launcher.
    pub account: &'a str,
    pub online: u32,
    pub unread: u32,
    pub servers: &'a [ServerRow],
}

/// One row of the servers panel.
#[derive(Clone, Debug)]
pub struct ServerRow {
    pub name: String,
    pub ip: String,
    pub online: u32,
    pub max: u32,
    pub up: bool,
}

impl ServerRow {
    pub fn count(&self) -> String {
        if self.up {
            format!("{}/{}", thousands(self.online), thousands(self.max))
        } else {
            "offline".to_string()
        }
    }
}

/// `1234` as `1,234`, as the design writes its counts.
pub fn thousands(n: u32) -> String {
    let digits = n.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// The design space, converted into the client's dp.
struct Frame {
    s: f32,
    ox: f32,
    oy: f32,
}

impl Frame {
    fn new(w: f32, h: f32, safe: d::SafeArea) -> Self {
        let [cx, cy, cw, ch] = safe.content(w, h);
        let s = (cw / d::DESIGN_W).min(ch / d::DESIGN_H).max(0.05);
        // Centred in what the safe area leaves, so a cutout shifts the whole design rather than
        // squashing it.
        let ox = cx + (cw - d::DESIGN_W * s) / 2.0;
        let oy = cy + (ch - d::DESIGN_H * s) / 2.0;
        Self { s, ox, oy }
    }

    fn x(&self, v: f32) -> f32 {
        self.ox + v * self.s
    }

    fn y(&self, v: f32) -> f32 {
        self.oy + v * self.s
    }

    fn len(&self, v: f32) -> f32 {
        v * self.s
    }

    fn rect(&self, x: f32, y: f32, w: f32, h: f32) -> [f32; 4] {
        [self.x(x), self.y(y), self.len(w), self.len(h)]
    }
}

thread_local! {
    /// Which rail item the shell is showing. The shell owns its own navigation: its rail is the
    /// only one drawn, so the page it shows cannot come from anywhere else.
    static ACTIVE: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// The rail item the shell is showing.
pub fn active() -> usize {
    ACTIVE.with(std::cell::Cell::get)
}

/// Shows rail item `index`. Out-of-range values are ignored rather than clamped: a tap that does
/// not name a real item must not move the shell somewhere arbitrary.
pub fn set_active(index: usize) {
    if index < RAIL.len() {
        ACTIVE.with(|a| a.set(index));
    }
}

/// Draws the whole launcher: the rail, the top bar, and `active`'s page. Returns the rail's hit
/// rectangles, one per item, in the client's dp, for the caller to wire to its own actions.
pub fn draw(ui: &mut Ui, w: f32, h: f32, safe: d::SafeArea, view: &View<'_>) -> Vec<[f32; 4]> {
    let f = Frame::new(w, h, safe);

    // The design's near-black field. The player's chosen background image goes over this once the
    // asset is wired; the plates below already sit on it either way.
    ui.fill(0.0, 0.0, w, h, 0x02040A);

    let hits = draw_rail(ui, &f, view.active);
    draw_top_bar(ui, &f, view);
    match view.active {
        0 => draw_home(ui, &f, view),
        7 => draw_servers_page(ui, &f, view),
        10 => draw_settings(ui, &f),
        11 => draw_help(ui, &f),
        i => draw_list_page(ui, &f, i),
    }
    hits
}

// ---------------------------------------------------------------------------------------------
// Chrome

fn draw_rail(ui: &mut Ui, f: &Frame, active: usize) -> Vec<[f32; 4]> {
    let rail = f.rect(0.0, 0.0, d::RAIL_W, d::DESIGN_H);
    ui.fill(rail[0], rail[1], rail[2], rail[3], d::RAIL);

    let mut hits = Vec::with_capacity(RAIL.len());
    for (i, item) in RAIL.iter().enumerate() {
        let top = if i < 10 { 21.0 + i as f32 * 60.0 } else { 886.0 + (i - 10) as f32 * 65.0 };
        let rect = f.rect(20.0, top, 46.0, 48.0);
        if i == active {
            ui.rounded(rect[0], rect[1], rect[2], rect[3], f.len(14.0),
                color::with_alpha(d::ACCENT, 0.10));
            ui.border(rect[0], rect[1], rect[2], rect[3], f.len(14.0), d::ACCENT);
        }
        let ink = if i == active { d::ACCENT } else { color::with_alpha(d::TEXT, d::ICON) };
        glyph(ui, f, item.glyph, f.x(d::RAIL_W / 2.0), f.y(top + 24.0), f.len(11.0), ink);
        hits.push(rect);
    }
    hits
}

fn draw_top_bar(ui: &mut Ui, f: &Frame, view: &View<'_>) {
    let base = f.y(52.0);
    let size = f.len(d::T_NAV);
    let lead = "All Systems Go, ";
    let w0 = ui.text(Face::Regular, size, f.x(110.0), base, color::with_alpha(d::TEXT, d::TEXT_DIM), lead);
    let w1 = ui.text(Face::Medium, size, f.x(110.0) + w0, base, d::TEXT, view.account);
    // The owner's crown, then the account chevron.
    let cx = f.x(110.0) + w0 + w1 + f.len(8.0);
    crown(ui, f, cx, base - f.len(7.0), d::CROWN);
    chevron_down(ui, f, cx + f.len(20.0), base - f.len(8.0), color::with_alpha(d::TEXT, d::TEXT_DIM));

    let online = format!("{} Online", thousands(view.online));
    let ow = ui.measure(Face::Regular, size, &online);
    ui.text(Face::Regular, size, f.x(d::RIGHT) - ow, base, d::TEXT, &online);
    let dot = f.len(5.5);
    let dx = f.x(d::RIGHT) - ow - f.len(18.0);
    ui.rounded(dx - dot, base - f.len(13.0), dot * 2.0, dot * 2.0, dot, d::LIVE);
}

// ---------------------------------------------------------------------------------------------
// Home

fn draw_home(ui: &mut Ui, f: &Frame, view: &View<'_>) {
    hero(ui, f);
    servers_panel(ui, f, view);
    news(ui, f, view);
}

fn hero(ui: &mut Ui, f: &Frame) {
    let r = f.rect(d::HERO_X, d::HERO_Y, d::HERO_W, d::HERO_H);
    glass(ui, r, f.len(d::HERO_R), d::PANEL_TINT);
    ui.border(r[0], r[1], r[2], r[3], f.len(d::HERO_R), color::with_alpha(d::TEXT, d::HAIRLINE));

    // RIMEFELL <hexagon> CLIENT, fitted to the design's 613-px title box.
    let title_size = f.len(d::T_TITLE);
    let a = "RIMEFELL";
    let b = "CLIENT";
    let wa = ui.measure(Face::SemiBold, title_size, a);
    let wb = ui.measure(Face::SemiBold, title_size, b);
    let hex = f.len(36.0);
    let box_w = f.len(613.0);
    let gap = ((box_w - wa - wb - hex) / 2.0).max(f.len(10.0));
    let base = f.y(200.0);
    let tx = f.x(228.0);
    ui.text(Face::SemiBold, title_size, tx, base, d::TEXT, a);
    hexagon(ui, f, tx + wa + gap, base - f.len(38.0), hex, d::ACCENT);
    ui.text(Face::SemiBold, title_size, tx + wa + gap + hex + gap, base, d::TEXT, b);

    // The launch pill.
    let pill = f.rect(224.0, 321.0, 273.0, 63.0);
    ui.rounded(pill[0], pill[1], pill[2], pill[3], pill[3] / 2.0,
        color::with_alpha(d::ACCENT, d::ACCENT_WASH));
    ui.border(pill[0], pill[1], pill[2], pill[3], pill[3] / 2.0, d::ACCENT);
    let tri = f.len(11.0);
    let tx0 = pill[0] + f.len(28.0);
    let ty0 = pill[1] + pill[3] / 2.0;
    ui.fill(tx0, ty0 - tri, tri, tri * 2.0, d::ACCENT);
    ui.text(Face::Medium, f.len(d::T_PILL), tx0 + f.len(26.0), ty0 + f.len(9.0), d::ACCENT, "LAUNCH GAME");

    ui.text(Face::Regular, f.len(d::T_BODY), f.x(224.0), f.y(425.0),
        color::with_alpha(d::TEXT, d::TEXT_DIM), "1.21.9  ·  Fabric 0.17.2  ·  4 GB allocated");

    // The round next button, bottom right of the banner.
    let cx = r[0] + r[2] - f.len(49.0);
    let cy = r[1] + r[3] - f.len(47.0);
    let rad = f.len(27.0);
    ui.rounded(cx - rad, cy - rad, rad * 2.0, rad * 2.0, rad, 0xF7F9FC);
    chevron_right(ui, f, cx - f.len(4.0), cy - f.len(8.0), 0x0B0F16);
}

fn servers_panel(ui: &mut Ui, f: &Frame, view: &View<'_>) {
    let r = f.rect(d::PANEL_X, d::PANEL_Y, d::PANEL_W, d::PANEL_H);
    glass(ui, r, f.len(d::PANEL_R), d::PANEL_TINT);
    ui.border(r[0], r[1], r[2], r[3], f.len(d::PANEL_R), color::with_alpha(d::TEXT, d::HAIRLINE));

    // Quick access strip.
    let tile_w = f.len(72.0);
    let tile_h = f.len(54.0);
    for i in 0..6 {
        let x = f.x(d::PANEL_X + 30.0) + i as f32 * (tile_w + f.len(12.0));
        let y = f.y(d::PANEL_Y + 14.0);
        ui.rounded(x, y, tile_w, tile_h, f.len(14.0), color::with_alpha(d::TEXT, d::TILE_FILL));
        ui.border(x, y, tile_w, tile_h, f.len(14.0), color::with_alpha(d::TEXT, d::TILE_LINE));
        quick_glyph(ui, f, i, x + tile_w / 2.0, y + tile_h / 2.0, f.len(9.0));
    }

    let head = f.y(d::PANEL_Y + 118.0);
    let size = f.len(d::T_HEAD);
    let w0 = ui.text(Face::Medium, size, f.x(d::PANEL_X + 30.0), head, d::TEXT, "Servers");
    ui.text(Face::Regular, f.len(d::T_SMALL), f.x(d::PANEL_X + 30.0) + w0 + f.len(8.0), head,
        d::CONNECT, &format!("(India · {})", d::INDIA_TOTAL));
    let link = "All servers";
    let lw = ui.measure(Face::Regular, f.len(d::T_SMALL), link);
    ui.text(Face::Regular, f.len(d::T_SMALL), f.x(d::RIGHT) - lw, head,
        color::with_alpha(d::TEXT, d::TEXT_DIM), link);

    // Rows, clipped to the panel: the list can be longer than the plate.
    let clip = f.rect(d::PANEL_X + 1.0, d::PANEL_Y + 136.0, d::PANEL_W - 2.0, d::PANEL_H - 150.0);
    ui.set_clip(Some(clip));
    for (i, row) in view.servers.iter().take(6).enumerate() {
        let cy = f.y(d::PANEL_Y + 136.0 + 27.0) + i as f32 * f.len(54.0);
        let ink = if row.up { d::TEXT } else { color::with_alpha(d::TEXT, d::TEXT_DIM) };
        ui.text(Face::Medium, f.len(d::T_SMALL), f.x(d::PANEL_X + 78.0), cy - f.len(1.0), ink, &row.name);
        ui.text(Face::Regular, f.len(d::T_TINY), f.x(d::PANEL_X + 78.0), cy + f.len(18.0),
            color::with_alpha(d::TEXT, d::TEXT_FAINT), &row.ip);
        let count = row.count();
        let cw = ui.measure(Face::Regular, f.len(d::T_TINY), &count);
        ui.text(Face::Regular, f.len(d::T_TINY), f.x(d::PANEL_X + 404.0) - cw, cy + f.len(6.0),
            color::with_alpha(d::TEXT, d::TEXT_DIM), &count);

        let pw = f.len(100.0);
        let ph = f.len(36.0);
        let px = f.x(d::RIGHT) - f.len(30.0) - pw;
        let py = cy - ph / 2.0;
        ui.border(px, py, pw, ph, f.len(9.0), d::CONNECT);
        let label = "Connect";
        let lw2 = ui.measure(Face::Medium, f.len(d::T_TINY), label);
        ui.text(Face::Medium, f.len(d::T_TINY), px + (pw - lw2) / 2.0, py + ph / 2.0 + f.len(5.0),
            d::CONNECT, label);
    }
    ui.set_clip(None);
}

fn news(ui: &mut Ui, f: &Frame, view: &View<'_>) {
    let base = f.y(d::NEWS_BASELINE);
    let size = f.len(d::T_HEAD);
    let w0 = ui.text(Face::Medium, size, f.x(d::LEFT), base, d::TEXT, "Latest News");
    ui.text(Face::Regular, f.len(d::T_SMALL), f.x(d::LEFT) + w0 + f.len(10.0), base,
        color::with_alpha(d::TEXT, d::TEXT_FAINT), &format!("({} unread)", view.unread));

    let link = "Explore the launcher";
    let lw = ui.measure(Face::Regular, f.len(d::T_SMALL), link);
    ui.text(Face::Regular, f.len(d::T_SMALL), f.x(d::RIGHT) - f.len(18.0) - lw, base,
        color::with_alpha(d::TEXT, d::TEXT_DIM), link);
    chevron_right(ui, f, f.x(d::RIGHT) - f.len(12.0), base - f.len(8.0),
        color::with_alpha(d::TEXT, d::TEXT_DIM));

    let cards = [
        ("Advent Calendar", "Day 1 is live"),
        ("Version 26.4", "What changed"),
        ("Host your server", "Partner offer"),
        ("Winter cosmetics", "New in store"),
        ("Christmas bundle", "Limited run"),
        ("Rimefell 0.2.0", "Release notes"),
    ];
    for (i, (title, sub)) in cards.iter().enumerate() {
        let x = d::LEFT + (i % 3) as f32 * (d::CARD_W + d::CARD_GAP);
        let y = d::CARD_Y + (i / 3) as f32 * (d::CARD_H + d::CARD_ROW_GAP);
        let r = f.rect(x, y, d::CARD_W, d::CARD_H);
        // The card is a lit plate: the design's top colour, dimming towards the bottom.
        ui.rounded(r[0], r[1], r[2], r[3], f.len(d::CARD_R), d::CARD_TOP);
        let lower = f.rect(x, y + d::CARD_H * 0.55, d::CARD_W, d::CARD_H * 0.45);
        ui.rounded(lower[0], lower[1], lower[2], lower[3], f.len(d::CARD_R), d::CARD_BOTTOM);

        let dot = f.len(6.5);
        ui.rounded(r[0] + f.len(17.0) - dot, r[1] + f.len(17.0) - dot, dot * 2.0, dot * 2.0, dot, d::LIVE);
        ui.text(Face::Medium, f.len(18.0), r[0] + f.len(22.0), r[1] + f.len(107.0), d::TEXT, title);
        ui.text(Face::Regular, f.len(15.0), r[0] + f.len(22.0), r[1] + f.len(131.0),
            color::with_alpha(d::TEXT, d::TEXT_DIM), sub);

        let cx = r[0] + r[2] - f.len(28.0);
        let cy = r[1] + f.len(68.0);
        let rad = f.len(17.0);
        ui.rounded(cx - rad, cy - rad, rad * 2.0, rad * 2.0, rad, color::with_alpha(d::TEXT, 0.12));
        chevron_right(ui, f, cx - f.len(3.0), cy - f.len(6.0), d::TEXT);
    }
}

// ---------------------------------------------------------------------------------------------
// The other pages

/// Title, subtitle, one action, and a list of rows: the shell every content page shares.
fn draw_list_page(ui: &mut Ui, f: &Frame, page: usize) {
    let (title, subtitle, action) = page_copy(page);
    page_head(ui, f, title, subtitle, action);

    let rows = page_rows(page);
    let top = 300.0;
    let row_h = 96.0;
    for (i, (name, note)) in rows.iter().enumerate() {
        let r = f.rect(d::LEFT, top + i as f32 * (row_h + 12.0), d::RIGHT - d::LEFT, row_h);
        ui.rounded(r[0], r[1], r[2], r[3], f.len(16.0), d::CARD_TOP);
        ui.border(r[0], r[1], r[2], r[3], f.len(16.0), color::with_alpha(d::TEXT, d::HAIRLINE));
        ui.text(Face::Medium, f.len(21.0), r[0] + f.len(30.0), r[1] + f.len(42.0), d::TEXT, name);
        ui.text(Face::Regular, f.len(16.0), r[0] + f.len(30.0), r[1] + f.len(68.0),
            color::with_alpha(d::TEXT, d::TEXT_FAINT), note);
        let pw = f.len(120.0);
        let ph = f.len(38.0);
        let px = r[0] + r[2] - f.len(30.0) - pw;
        let py = r[1] + (r[3] - ph) / 2.0;
        ui.border(px, py, pw, ph, f.len(10.0), d::CONNECT);
        let lw = ui.measure(Face::Medium, f.len(16.0), "Open");
        ui.text(Face::Medium, f.len(16.0), px + (pw - lw) / 2.0, py + ph / 2.0 + f.len(6.0), d::CONNECT, "Open");
    }
}

fn page_head(ui: &mut Ui, f: &Frame, title: &str, subtitle: &str, action: &str) {
    ui.text(Face::SemiBold, f.len(44.0), f.x(d::LEFT), f.y(123.0), d::TEXT, title);
    if !subtitle.is_empty() {
        ui.text(Face::Regular, f.len(d::T_BODY), f.x(d::LEFT), f.y(151.0),
            color::with_alpha(d::TEXT, d::TEXT_DIM), subtitle);
    }
    if !action.is_empty() {
        let bw = f.len(150.0);
        let bh = f.len(50.0);
        let bx = f.x(d::RIGHT) - bw;
        let by = f.y(79.0);
        ui.rounded(bx, by, bw, bh, f.len(12.0), color::with_alpha(d::ACCENT, d::ACCENT_WASH));
        ui.border(bx, by, bw, bh, f.len(12.0), d::ACCENT);
        let lw = ui.measure(Face::Medium, f.len(18.0), action);
        ui.text(Face::Medium, f.len(18.0), bx + (bw - lw) / 2.0, by + bh / 2.0 + f.len(6.0), d::ACCENT, action);
    }
}

fn page_copy(page: usize) -> (&'static str, &'static str, &'static str) {
    match page {
        1 => ("News", "What shipped, and what is coming", "Mark read"),
        2 => ("Instances", "Every world and modpack you have installed", "New instance"),
        3 => ("Mods", "What is installed, and what can be added", "Browse"),
        4 => ("Cosmetics", "Capes, wings and hats for your character", "Browse"),
        5 => ("Themes", "Colour and shape for the whole launcher", "Import"),
        6 => ("Screenshots", "What you have captured in game", "Open folder"),
        8 => ("Profile", "Your account, skin and statistics", "Change skin"),
        9 => ("Store", "Cosmetics and supporter packs", "Open store"),
        _ => ("", "", ""),
    }
}

fn page_rows(page: usize) -> Vec<(&'static str, &'static str)> {
    match page {
        1 => vec![
            ("Advent Calendar", "Day 1 is live"),
            ("Version 26.4", "What changed"),
            ("Host your server", "Partner offer"),
            ("Winter cosmetics", "New in store"),
            ("Rimefell 0.2.0", "Release notes"),
        ],
        2 => vec![
            ("Survival", "1.21.9 · Fabric 0.17.2"),
            ("Creative", "1.21.9 · Fabric 0.17.2"),
            ("Snapshot test", "26w03a · Fabric 0.17.2"),
        ],
        3 => vec![
            ("Sodium", "Installed"),
            ("Iris", "Installed"),
            ("Fabric API", "Installed"),
        ],
        4 => vec![
            ("Rimefell cape", "Owned"),
            ("Winter wings", "Owned"),
            ("Founder hat", "Not owned"),
        ],
        5 => vec![
            ("Rimefell Night", "Active"),
            ("Classic", "Installed"),
        ],
        6 => vec![("No screenshots yet", "They appear here after you take one in game")],
        8 => vec![
            ("NoxTheOg", "Signed in"),
            ("Skin", "Default"),
        ],
        9 => vec![
            ("Winter cosmetics", "Limited run"),
            ("Supporter pack", "Includes the founder hat"),
        ],
        _ => vec![("Nothing here yet", "")],
    }
}

fn draw_servers_page(ui: &mut Ui, f: &Frame, view: &View<'_>) {
    page_head(ui, f, "Servers", "Indian servers, sorted by who is on now", "Refresh");
    let top = 300.0;
    let row_h = 96.0;
    for (i, row) in view.servers.iter().enumerate() {
        let r = f.rect(d::LEFT, top + i as f32 * (row_h + 12.0), d::RIGHT - d::LEFT, row_h);
        ui.rounded(r[0], r[1], r[2], r[3], f.len(16.0), d::CARD_TOP);
        ui.border(r[0], r[1], r[2], r[3], f.len(16.0), color::with_alpha(d::TEXT, d::HAIRLINE));
        ui.text(Face::Medium, f.len(21.0), r[0] + f.len(30.0), r[1] + f.len(42.0), d::TEXT, &row.name);
        ui.text(Face::Regular, f.len(16.0), r[0] + f.len(30.0), r[1] + f.len(68.0),
            color::with_alpha(d::TEXT, d::TEXT_FAINT), &row.ip);
        let count = row.count();
        let cw = ui.measure(Face::Regular, f.len(16.0), &count);
        ui.text(Face::Regular, f.len(16.0), r[0] + r[2] - f.len(180.0) - cw, r[1] + f.len(52.0),
            color::with_alpha(d::TEXT, d::TEXT_DIM), &count);
        let pw = f.len(120.0);
        let ph = f.len(38.0);
        let px = r[0] + r[2] - f.len(30.0) - pw;
        let py = r[1] + (r[3] - ph) / 2.0;
        ui.border(px, py, pw, ph, f.len(10.0), d::CONNECT);
        let lw = ui.measure(Face::Medium, f.len(16.0), "Connect");
        ui.text(Face::Medium, f.len(16.0), px + (pw - lw) / 2.0, py + ph / 2.0 + f.len(6.0), d::CONNECT, "Connect");
    }
}

fn draw_settings(ui: &mut Ui, f: &Frame) {
    page_head(ui, f, "Settings", "Everything for the launcher and the game", "Reset");
    let cards = [
        ("Video Settings", "Rendering, resolution and performance", Glyph::Themes),
        ("Launcher Settings", "Theme customization, profiles, DPI scale and preferences", Glyph::Settings),
        ("Controls", "HUD touch layout, buttons, sensitivity and profiles", Glyph::Mods),
        ("Experimental Stuff", "Unstable features. We put the weird stuff here.", Glyph::Cosmetics),
        ("Diagnostics", "Logs, device info and troubleshooting", Glyph::News),
        ("Account", "Microsoft and Xbox sign-in", Glyph::Profile),
    ];
    let gap_x = 23.0;
    let gap_y = 19.0;
    let w = (d::RIGHT - d::LEFT - gap_x) / 2.0;
    let top = 186.0;
    let h = 135.0;
    for (i, (name, note, glyph_kind)) in cards.iter().enumerate() {
        let x = d::LEFT + (i % 2) as f32 * (w + gap_x);
        let y = top + (i / 2) as f32 * (h + gap_y);
        let r = f.rect(x, y, w, h);
        ui.rounded(r[0], r[1], r[2], r[3], f.len(18.0), d::CARD_TOP);
        ui.border(r[0], r[1], r[2], r[3], f.len(18.0), color::with_alpha(d::TEXT, d::HAIRLINE));
        glyph(ui, f, *glyph_kind, r[0] + f.len(92.0), r[1] + r[3] / 2.0, f.len(11.0),
            color::with_alpha(d::TEXT, d::TEXT_DIM));
        ui.fill(r[0] + f.len(170.0), r[1] + f.len(30.0), f.len(1.0), r[3] - f.len(60.0),
            color::with_alpha(d::TEXT, d::HAIRLINE));
        ui.text(Face::Medium, f.len(22.0), r[0] + f.len(201.0), r[1] + f.len(59.0), d::TEXT, name);
        ui.text(Face::Regular, f.len(16.0), r[0] + f.len(201.0), r[1] + f.len(85.0),
            color::with_alpha(d::TEXT, d::TEXT_DIM), note);
    }

    let status = "Searching... You can switch tabs while results load.";
    ui.text(Face::Regular, f.len(16.0), f.x(d::LEFT), f.y(970.0),
        color::with_alpha(d::TEXT, d::TEXT_FAINT), status);
    let buttons = ["News", "Discord", "GitHub"];
    let mut bx = f.x(d::RIGHT);
    for label in buttons.iter().rev() {
        let bw = f.len(96.0);
        let bh = f.len(40.0);
        bx -= bw;
        let by = f.y(944.0);
        ui.rounded(bx, by, bw, bh, f.len(12.0), color::with_alpha(d::TEXT, d::TILE_FILL));
        ui.border(bx, by, bw, bh, f.len(12.0), color::with_alpha(d::TEXT, d::TILE_LINE));
        let lw = ui.measure(Face::Medium, f.len(17.0), label);
        ui.text(Face::Medium, f.len(17.0), bx + (bw - lw) / 2.0, by + bh / 2.0 + f.len(6.0),
            color::with_alpha(d::TEXT, d::TEXT_DIM), label);
        bx -= f.len(10.0);
    }
}

fn draw_help(ui: &mut Ui, f: &Frame) {
    page_head(ui, f, "Help", "Guides and shortcuts", "");
    let rows = [
        ("Getting started", "Prepare the game files and launch for the first time"),
        ("Controls", "Touch layout, controllers and the keyboard"),
        ("Mods and packs", "Installing, updating and removing them"),
        ("Problems", "Diagnostics, logs and what to send us"),
    ];
    for (i, (name, note)) in rows.iter().enumerate() {
        let r = f.rect(d::LEFT, 300.0 + i as f32 * 108.0, d::RIGHT - d::LEFT, 96.0);
        ui.rounded(r[0], r[1], r[2], r[3], f.len(16.0), d::CARD_TOP);
        ui.border(r[0], r[1], r[2], r[3], f.len(16.0), color::with_alpha(d::TEXT, d::HAIRLINE));
        ui.text(Face::Medium, f.len(21.0), r[0] + f.len(30.0), r[1] + f.len(42.0), d::TEXT, name);
        ui.text(Face::Regular, f.len(16.0), r[0] + f.len(30.0), r[1] + f.len(68.0),
            color::with_alpha(d::TEXT, d::TEXT_FAINT), note);
    }
}

// ---------------------------------------------------------------------------------------------
// Pieces

/// A frosted plate: the client's kept blur of what is behind it, then the design's tint over that.
fn glass(ui: &mut Ui, rect: [f32; 4], radius: f32, tint: f32) {
    ui.rounded(rect[0], rect[1], rect[2], rect[3], radius, color::with_alpha(0x0A1018, tint));
}

fn chevron_right(ui: &mut Ui, f: &Frame, x: f32, y: f32, color: u32) {
    let t = f.len(2.4);
    for i in 0..5 {
        let s = i as f32;
        ui.fill(x + s * t * 0.6, y + s * t, t, t, color);
        ui.fill(x + s * t * 0.6, y + f.len(16.0) - s * t, t, t, color);
    }
}

fn chevron_down(ui: &mut Ui, f: &Frame, x: f32, y: f32, color: u32) {
    let t = f.len(2.0);
    for i in 0..5 {
        let s = i as f32;
        ui.fill(x + s * t, y + s * t * 0.7, t, t, color);
        ui.fill(x + f.len(10.0) - s * t, y + s * t * 0.7, t, t, color);
    }
}

fn crown(ui: &mut Ui, f: &Frame, x: f32, y: f32, color: u32) {
    let w = f.len(13.0);
    let h = f.len(8.0);
    // Three points and a base, as the design draws the owner's crown.
    for i in 0..3 {
        let px = x + i as f32 * (w / 2.0);
        ui.fill(px, y - h, f.len(3.0), h * 1.4, color);
    }
    ui.fill(x, y, w, f.len(3.0), color);
}

fn hexagon(ui: &mut Ui, f: &Frame, x: f32, y: f32, size: f32, color: u32) {
    // Outline only: six short edges, the design's cube.
    let t = f.len(3.0);
    let half = size / 2.0;
    let q = size / 4.0;
    ui.fill(x + q, y, half, t, color);
    ui.fill(x + q, y + size - t, half, t, color);
    ui.fill(x, y + q, t, half, color);
    ui.fill(x + size - t, y + q, t, half, color);
    ui.fill(x + q - t, y + q, t * 1.4, half, color);
    ui.fill(x + size - q, y + q, t * 1.4, half, color);
    ui.fill(x + q, y + q, half, t, color);
}

fn quick_glyph(ui: &mut Ui, f: &Frame, i: usize, cx: f32, cy: f32, s: f32) {
    let ink = color::with_alpha(d::TEXT, d::TEXT_DIM);
    match i {
        0 => hexagon(ui, f, cx - s, cy - s, s * 2.0, ink),
        1 => {
            ui.border(cx - s * 1.4, cy - s, s * 2.8, s * 1.8, f.len(3.0), ink);
            ui.fill(cx - s * 0.5, cy + s * 1.2, s, f.len(2.0), ink);
        }
        2 => {
            ui.border(cx - s, cy - s, s * 2.0, s * 2.0, s, ink);
            ui.fill(cx - s * 0.25, cy - s * 0.25, s * 0.5, s * 0.5, ink);
        }
        3 => {
            ui.fill(cx - s * 0.7, cy - s, s * 1.4, s * 2.0, ink);
            ui.fill(cx - s * 0.7, cy + s * 0.4, s * 1.4, s * 0.6, 0x0A1018);
        }
        4 => {
            for i in 0..3 {
                let px = cx - s + i as f32 * s * 0.9;
                ui.fill(px, cy - s * 0.6, s * 0.35, s * 1.2, ink);
            }
        }
        _ => {
            ui.fill(cx - s * 0.3, cy - s, s * 0.6, s * 1.4, ink);
            ui.fill(cx - s, cy + s * 0.4, s * 2.0, s * 0.5, ink);
        }
    }
}

/// The rail's twelve glyphs, drawn from the design's shapes.
fn glyph(ui: &mut Ui, f: &Frame, kind: Glyph, cx: f32, cy: f32, s: f32, color: u32) {
    let t = (s * 0.22).max(1.5);
    match kind {
        Glyph::Home => {
            ui.fill(cx - s, cy - t / 2.0, s * 2.0, t, color);
            ui.fill(cx - s * 0.75, cy, s * 1.5, t, color);
            ui.fill(cx - s * 0.55, cy + t / 2.0, s * 1.1, s * 0.6, color);
        }
        Glyph::News => {
            ui.border(cx - s, cy - s * 0.8, s * 2.0, s * 1.6, f.len(2.0), color);
            for i in 0..3 {
                ui.fill(cx - s * 0.7, cy - s * 0.4 + i as f32 * s * 0.45, s * 1.4, t * 0.7, color);
            }
        }
        Glyph::Instances => {
            for i in 0..3 {
                ui.fill(cx - s + i as f32 * t, cy - s * 0.7 + i as f32 * s * 0.55, s * 1.6, t, color);
            }
        }
        Glyph::Mods => {
            hexagon(ui, f, cx - s * 0.8, cy - s * 0.8, s * 1.6, color);
        }
        Glyph::Cosmetics => {
            ui.fill(cx - s, cy - s * 0.5, s * 2.0, t, color);
            ui.fill(cx - s * 0.6, cy - s * 0.5, t, s * 1.1, color);
            ui.fill(cx + s * 0.4, cy - s * 0.5, t, s * 1.1, color);
        }
        Glyph::Themes => {
            ui.border(cx - s * 0.45, cy - s * 0.45, s * 0.9, s * 0.9, s * 0.45, color);
            for i in 0..4 {
                let a = i as f32 * std::f32::consts::FRAC_PI_2 + std::f32::consts::FRAC_PI_4;
                let px = cx + a.cos() * s * 0.85;
                let py = cy + a.sin() * s * 0.85;
                ui.fill(px - t / 2.0, py - t / 2.0, t, t, color);
            }
        }
        Glyph::Screenshots => {
            ui.border(cx - s, cy - s * 0.7, s * 2.0, s * 1.4, f.len(2.5), color);
            ui.border(cx - s * 0.35, cy - s * 0.35, s * 0.7, s * 0.7, s * 0.35, color);
        }
        Glyph::Servers => {
            for i in 0..2 {
                let y = cy - s * 0.75 + i as f32 * s * 0.85;
                ui.border(cx - s, y, s * 2.0, s * 0.6, f.len(2.0), color);
                ui.fill(cx + s * 0.5, y + s * 0.22, t, t, color);
            }
        }
        Glyph::Profile => {
            ui.border(cx - s * 0.45, cy - s, s * 0.9, s * 0.9, s * 0.45, color);
            ui.fill(cx - s * 0.8, cy + s * 0.35, s * 1.6, s * 0.55, color);
        }
        Glyph::Store => {
            ui.fill(cx - s, cy - s * 0.4, s * 2.0, s * 1.3, color);
            ui.fill(cx - s * 0.45, cy - s, s * 0.9, t, color);
        }
        Glyph::Settings => {
            for i in 0..2 {
                let y = cy - s * 0.45 + i as f32 * s * 0.9;
                ui.fill(cx - s, y, s * 2.0, t, color);
                ui.fill(cx - s * 0.3 + i as f32 * s * 0.6, y - t, t * 1.6, t * 3.0, color);
            }
        }
        Glyph::Help => {
            ui.border(cx - s * 0.8, cy - s * 0.8, s * 1.6, s * 1.6, s * 0.8, color);
            ui.fill(cx - t / 2.0, cy - t / 2.0, t, t, color);
        }
    }
}
