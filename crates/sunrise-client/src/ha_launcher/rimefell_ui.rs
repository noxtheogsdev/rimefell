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
    /// Which rail item to draw, an index into [`RAIL`].
    pub active: usize,
    pub account: &'a str,
    /// Who is playing right now, when something has reported it.
    pub online: Option<u32>,
    /// Unread news, when something has counted them.
    pub unread: Option<u32>,
    pub servers: &'a [ServerRow],
}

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

/// The servers the panel and the Servers page list: the design's six, with the counts it was drawn
/// with. Nothing refreshes them yet, so they are last-known values, not live ones.
pub fn servers() -> Vec<ServerRow> {
    d::SERVERS
        .iter()
        .map(|&(name, ip, _logo, online, max, up)| ServerRow {
            name: name.to_owned(),
            ip: ip.to_owned(),
            online,
            max,
            up,
        })
        .collect()
}

/// The design space, converted into the client's dp.
struct Frame {
    sx: f32,
    sy: f32,
    ox: f32,
    oy: f32,
    density: f32,
}

impl Frame {
    fn new(w: f32, h: f32, safe: d::SafeArea, density: f32) -> Self {
        let [cx, cy, cw, ch] = safe.content(w, h);
        // Reflow rather than letterbox: the design fills whatever rectangle the window leaves,
        // stretched along each axis, so a 16:9 phone gets the whole screen instead of dead bars
        // top and bottom. Type and radii follow the vertical scale, so glyphs keep their shape.
        let sx = (cw / d::DESIGN_W).max(0.02);
        let sy = (ch / d::DESIGN_H).max(0.02);
        Self { sx, sy, ox: cx, oy: cy, density: density.max(0.5) }
    }

    /// Snaps a length to a whole device pixel: without this a one-pixel rule rounds to nothing on
    /// some densities and the plates lose their edges.
    fn px(&self, v: f32) -> f32 {
        (v * self.density).round() / self.density
    }

    fn x(&self, v: f32) -> f32 {
        self.px(self.ox + v * self.sx)
    }

    fn y(&self, v: f32) -> f32 {
        self.px(self.oy + v * self.sy)
    }

    /// A length on the vertical scale: type sizes, radii, rule thickness.
    fn len(&self, v: f32) -> f32 {
        let px = self.px(v * self.sy);
        if v > 0.0 && px <= 0.0 { 1.0 / self.density } else { px }
    }

    /// A length on the horizontal scale: widths.
    fn wid(&self, v: f32) -> f32 {
        self.px(v * self.sx)
    }

    fn rect(&self, x: f32, y: f32, w: f32, h: f32) -> [f32; 4] {
        [self.x(x), self.y(y), self.wid(w), self.len(h)]
    }
}

/// A design token as a colour the `Ui` will actually draw: alpha byte on, channels in its order.
fn paint(c: u32) -> u32 {
    color::hex(c, 255)
}

/// The same colour at a fraction of its opacity.
fn paint_a(c: u32, a: f32) -> u32 {
    color::with_alpha(paint(c), a)
}

/// The `Ui` sets a string from the top of a 1.45 em line box; the design's numbers are baselines.
/// Every string is drawn this much higher so the type lands where the render puts it.
const BASELINE: f32 = 1.25;

fn text(ui: &mut Ui, _f: &Frame, face: Face, size: f32, x: f32, baseline: f32, color: u32, s: &str) -> f32 {
    ui.text(face, size, x, baseline - size * BASELINE, color, s)
}

/// What a drawn control does when it is tapped. The launcher maps these to its own actions; the
/// shell does not know about pages, installs or accounts beyond the shapes it draws.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Act {
    /// A rail item, by index in [`RAIL`].
    Rail(usize),
    /// The launch pill in the banner.
    Launch,
    /// The round next button in the banner.
    HeroNext,
    /// "All servers" in the panel's heading.
    ServersAll,
    /// Connect to a listed server, by row.
    Connect(usize),
    /// A news card, by index.
    News(usize),
    /// "Explore the launcher" in the news heading.
    NewsAll,
    /// The action button in the page heading.
    PageAction,
    /// A row of the current page, by index: a mod toggle, an instance's Play.
    Row(usize),
    /// A settings card, by index.
    SettingsCard(usize),
    /// One of the footer buttons, by index.
    Footer(usize),
    /// "Sign out" on the profile.
    SignOut,
}

/// One drawn control: where it is, in the client's dp, and what it does.
#[derive(Clone, Copy, Debug)]
pub struct Hit {
    pub rect: [f32; 4],
    pub act: Act,
}

fn hit(hits: &mut Vec<Hit>, rect: [f32; 4], act: Act) {
    hits.push(Hit { rect, act });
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

/// Draws the whole launcher: the rail, the top bar, and `active`'s page. Returns every control it
/// drew, in the client's dp, for the caller to wire to its own actions.
pub fn draw(ui: &mut Ui, w: f32, h: f32, safe: d::SafeArea, view: &View<'_>) -> Vec<Hit> {
    let f = Frame::new(w, h, safe, ui.density);

    // The design's near-black field. The player's chosen background image goes over this once the
    // asset is wired; the plates below already sit on it either way.
    ui.fill(0.0, 0.0, w, h, paint(0x02040A));
    glow(ui, &f);

    let mut hits = Vec::new();
    draw_rail(ui, &f, view.active, &mut hits);
    draw_top_bar(ui, &f, view);
    match view.active {
        0 => draw_home(ui, &f, view, &mut hits),
        2 => draw_instances(ui, &f, &mut hits),
        3 => draw_mods(ui, &f, &mut hits),
        7 => draw_servers_page(ui, &f, view, &mut hits),
        8 => draw_profile(ui, &f, view, &mut hits),
        9 => draw_store(ui, &f, &mut hits),
        10 => draw_settings(ui, &f, &mut hits),
        11 => draw_help(ui, &f, &mut hits),
        i => draw_list_page(ui, &f, i, &mut hits),
    }
    hits
}

/// The violet the chosen background puts behind the banner: three soft plates, widest and faintest
/// first, standing in for the glow the render has there.
fn glow(ui: &mut Ui, f: &Frame) {
    for (i, alpha) in [0.05_f32, 0.07, 0.09].into_iter().enumerate() {
        let spread = f.len(d::HERO_GLOW_R) * (0.55 + 0.15 * i as f32);
        let cx = f.x(d::DESIGN_W * d::HERO_GLOW_X);
        let cy = f.y(d::DESIGN_H * d::HERO_GLOW_Y);
        ui.rounded(
            cx - spread,
            cy - spread * 0.62,
            spread * 2.0,
            spread * 1.24,
            spread * 0.5,
            paint_a(d::HERO_GLOW, alpha),
        );
    }
}

// ---------------------------------------------------------------------------------------------
// Chrome

fn draw_rail(ui: &mut Ui, f: &Frame, active: usize, hits: &mut Vec<Hit>) {
    let rail = f.rect(0.0, 0.0, d::RAIL_W, d::DESIGN_H);
    ui.fill(rail[0], rail[1], rail[2], rail[3], paint(d::RAIL));

    for (i, item) in RAIL.iter().enumerate() {
        let top = if i < 10 { 21.0 + i as f32 * 60.0 } else { 886.0 + (i - 10) as f32 * 65.0 };
        let rect = f.rect(20.0, top, 46.0, 48.0);
        if i == active {
            ui.rounded(rect[0], rect[1], rect[2], rect[3], f.len(14.0), paint_a(d::ACCENT, d::ACCENT_WASH));
            ui.border(rect[0], rect[1], rect[2], rect[3], f.len(14.0), paint(d::ACCENT));
        }
        let ink = if i == active { paint(d::ACCENT) } else { paint_a(d::TEXT, d::ICON) };
        glyph(ui, f, item.glyph, f.x(d::RAIL_W / 2.0), f.y(top + 24.0), f.len(11.0), ink);
        hit(hits, rect, Act::Rail(i));
    }
}

fn draw_top_bar(ui: &mut Ui, f: &Frame, view: &View<'_>) {
    let base = f.y(52.0);
    let size = f.len(d::T_NAV);
    let lead = "All Systems Go, ";
    let w0 = text(ui, f, Face::Regular, size, f.x(110.0), base, paint_a(d::TEXT, d::TEXT_DIM), lead);
    let w1 = text(ui, f, Face::Medium, size, f.x(110.0) + w0, base, paint(d::TEXT), view.account);
    // The owner's crown, then the account chevron.
    let cx = f.x(110.0) + w0 + w1 + f.len(8.0);
    crown(ui, f, cx, base - f.len(7.0), paint(d::CROWN));
    chevron_down(ui, f, cx + f.len(20.0), base - f.len(8.0), paint_a(d::TEXT, d::TEXT_DIM));

    // The population the server list last reported. Nothing has reported yet, so the readout and
    // its live dot stay off rather than claiming a live zero.
    if let Some(online) = view.online {
        let label = format!("{} Online", thousands(online));
        let ow = ui.measure(Face::Regular, size, &label);
        text(ui, f, Face::Regular, size, f.x(d::RIGHT) - ow, base, paint(d::TEXT), &label);
        let dot = f.len(5.5);
        let dx = f.x(d::RIGHT) - ow - f.len(18.0);
        ui.rounded(dx - dot, base - f.len(13.0), dot * 2.0, dot * 2.0, dot, paint(d::LIVE));
    }
}

// ---------------------------------------------------------------------------------------------
// Home

fn draw_home(ui: &mut Ui, f: &Frame, view: &View<'_>, hits: &mut Vec<Hit>) {
    hero(ui, f, hits);
    servers_panel(ui, f, view, hits);
    news(ui, f, view, hits);
}

fn hero(ui: &mut Ui, f: &Frame, hits: &mut Vec<Hit>) {
    let r = f.rect(d::HERO_X, d::HERO_Y, d::HERO_W, d::HERO_H);
    glass(ui, r, f.len(d::HERO_R), d::PANEL_TINT);
    ui.border(r[0], r[1], r[2], r[3], f.len(d::HERO_R), paint_a(d::TEXT, d::HAIRLINE));

    // RIMEFELL <hexagon> CLIENT, fitted to the design's 613-px title box.
    let title_size = f.len(d::T_TITLE);
    let a = "RIMEFELL";
    let b = "CLIENT";
    let wa = ui.measure(Face::SemiBold, title_size, a);
    let wb = ui.measure(Face::SemiBold, title_size, b);
    let hex = f.len(36.0);
    let box_w = f.wid(613.0);
    let gap = ((box_w - wa - wb - hex) / 2.0).max(f.len(10.0));
    let base = f.y(200.0);
    let tx = f.x(228.0);
    text(ui, f, Face::SemiBold, title_size, tx, base, paint(d::TEXT), a);
    hexagon(ui, f, tx + wa + gap, base - f.len(38.0), hex, paint(d::ACCENT));
    text(ui, f, Face::SemiBold, title_size, tx + wa + gap + hex + gap, base, paint(d::TEXT), b);

    // The launch pill.
    let pill = f.rect(224.0, 321.0, 273.0, 63.0);
    ui.rounded(pill[0], pill[1], pill[2], pill[3], pill[3] / 2.0, paint_a(d::ACCENT, d::ACCENT_WASH));
    ui.border(pill[0], pill[1], pill[2], pill[3], pill[3] / 2.0, paint(d::ACCENT));
    let tri = f.len(11.0);
    let tx0 = pill[0] + f.len(28.0);
    let ty0 = pill[1] + pill[3] / 2.0;
    ui.fill(tx0, ty0 - tri, tri, tri * 2.0, paint(d::ACCENT));
    text(ui, f, Face::Medium, f.len(d::T_PILL), tx0 + f.len(26.0), ty0 + f.len(9.0), paint(d::ACCENT), "LAUNCH GAME");
    hit(hits, pill, Act::Launch);

    text(ui, f, Face::Regular, f.len(d::T_BODY), f.x(224.0), f.y(425.0),
        paint_a(d::TEXT, d::TEXT_DIM), "1.21.9  ·  Fabric 0.17.2  ·  4 GB allocated");

    // The round next button, bottom right of the banner.
    let cx = r[0] + r[2] - f.len(49.0);
    let cy = r[1] + r[3] - f.len(47.0);
    let rad = f.len(27.0);
    ui.rounded(cx - rad, cy - rad, rad * 2.0, rad * 2.0, rad, paint(0xF7F9FC));
    chevron_right(ui, f, cx - f.len(4.0), cy - f.len(8.0), paint(0x0B0F16));
    hit(hits, [cx - rad, cy - rad, rad * 2.0, rad * 2.0], Act::HeroNext);
}

fn servers_panel(ui: &mut Ui, f: &Frame, view: &View<'_>, hits: &mut Vec<Hit>) {
    let r = f.rect(d::PANEL_X, d::PANEL_Y, d::PANEL_W, d::PANEL_H);
    glass(ui, r, f.len(d::PANEL_R), d::PANEL_TINT);
    ui.border(r[0], r[1], r[2], r[3], f.len(d::PANEL_R), paint_a(d::TEXT, d::HAIRLINE));

    // Quick access strip.
    let tile_w = f.wid(72.0);
    let tile_h = f.len(54.0);
    for i in 0..6 {
        let x = f.x(d::PANEL_X + 30.0) + i as f32 * (tile_w + f.wid(12.0));
        let y = f.y(d::PANEL_Y + 14.0);
        ui.rounded(x, y, tile_w, tile_h, f.len(14.0), paint_a(d::TEXT, d::TILE_FILL));
        ui.border(x, y, tile_w, tile_h, f.len(14.0), paint_a(d::TEXT, d::TILE_LINE));
        quick_glyph(ui, f, i, x + tile_w / 2.0, y + tile_h / 2.0, f.len(9.0));
    }

    let head = f.y(d::PANEL_Y + 118.0);
    let size = f.len(d::T_HEAD);
    let w0 = text(ui, f, Face::Medium, size, f.x(d::PANEL_X + 30.0), head, paint(d::TEXT), "Servers");
    text(ui, f, Face::Regular, f.len(d::T_SMALL), f.x(d::PANEL_X + 30.0) + w0 + f.len(8.0), head,
        paint(d::CONNECT), &format!("(India · {})", d::INDIA_TOTAL));
    let link = "All servers";
    let lw = ui.measure(Face::Regular, f.len(d::T_SMALL), link);
    let lx = f.x(d::RIGHT) - f.len(30.0) - lw;
    text(ui, f, Face::Regular, f.len(d::T_SMALL), lx, head, paint_a(d::TEXT, d::TEXT_DIM), link);
    hit(hits, [lx, head - f.len(d::T_SMALL), lw, f.len(d::T_SMALL) * 1.6], Act::ServersAll);

    // Rows, clipped to the panel: the list can be longer than the plate.
    let clip = f.rect(d::PANEL_X + 1.0, d::PANEL_Y + 136.0, d::PANEL_W - 2.0, d::PANEL_H - 146.0);
    ui.set_clip(Some(clip));
    for (i, row) in view.servers.iter().take(6).enumerate() {
        let cy = f.y(d::PANEL_Y + 136.0 + 27.0) + i as f32 * f.len(54.0);
        let ink = if row.up { paint(d::TEXT) } else { paint_a(d::TEXT, d::TEXT_DIM) };
        text(ui, f, Face::Medium, f.len(d::T_SMALL), f.x(d::PANEL_X + 78.0), cy - f.len(1.0), ink, &row.name);
        text(ui, f, Face::Regular, f.len(d::T_TINY), f.x(d::PANEL_X + 78.0), cy + f.len(18.0),
            paint_a(d::TEXT, d::TEXT_FAINT), &row.ip);
        let count = row.count();
        let cw = ui.measure(Face::Regular, f.len(d::T_TINY), &count);
        text(ui, f, Face::Regular, f.len(d::T_TINY), f.x(d::PANEL_X + 404.0) - cw, cy + f.len(6.0),
            paint_a(d::TEXT, d::TEXT_DIM), &count);

        let pw = f.wid(100.0);
        let ph = f.len(36.0);
        let px = f.x(d::RIGHT) - f.len(30.0) - pw;
        let py = cy - ph / 2.0;
        ui.border(px, py, pw, ph, f.len(9.0), paint(d::CONNECT));
        let label = "Connect";
        let lw2 = ui.measure(Face::Medium, f.len(d::T_TINY), label);
        text(ui, f, Face::Medium, f.len(d::T_TINY), px + (pw - lw2) / 2.0, py + ph / 2.0 + f.len(5.0),
            paint(d::CONNECT), label);
        hit(hits, [px, py, pw, ph], Act::Connect(i));
    }
    ui.set_clip(None);
}

fn news(ui: &mut Ui, f: &Frame, view: &View<'_>, hits: &mut Vec<Hit>) {
    let base = f.y(d::NEWS_BASELINE);
    let size = f.len(d::T_HEAD);
    let w0 = text(ui, f, Face::Medium, size, f.x(d::LEFT), base, paint(d::TEXT), "Latest News");
    if let Some(unread) = view.unread {
        text(ui, f, Face::Regular, f.len(d::T_SMALL), f.x(d::LEFT) + w0 + f.len(10.0), base,
            paint_a(d::TEXT, d::TEXT_FAINT), &format!("({unread} unread)"));
    }

    let link = "Explore the launcher";
    let lw = ui.measure(Face::Regular, f.len(d::T_SMALL), link);
    let lx = f.x(d::RIGHT) - f.len(18.0) - lw;
    text(ui, f, Face::Regular, f.len(d::T_SMALL), lx, base, paint_a(d::TEXT, d::TEXT_DIM), link);
    chevron_right(ui, f, f.x(d::RIGHT) - f.len(12.0), base - f.len(8.0), paint_a(d::TEXT, d::TEXT_DIM));
    hit(hits, [lx, base - f.len(d::T_SMALL), lw + f.len(20.0), f.len(d::T_SMALL) * 1.6], Act::NewsAll);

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
        ui.rounded(r[0], r[1], r[2], r[3], f.len(d::CARD_R), paint(d::CARD_TOP));
        let lower = f.rect(x, y + d::CARD_H * 0.55, d::CARD_W, d::CARD_H * 0.45);
        ui.rounded(lower[0], lower[1], lower[2], lower[3], f.len(d::CARD_R), paint(d::CARD_BOTTOM));

        let dot = f.len(6.5);
        ui.rounded(r[0] + f.len(17.0) - dot, r[1] + f.len(17.0) - dot, dot * 2.0, dot * 2.0, dot, paint(d::LIVE));
        text(ui, f, Face::Medium, f.len(18.0), r[0] + f.len(22.0), r[1] + f.len(107.0), paint(d::TEXT), title);
        text(ui, f, Face::Regular, f.len(15.0), r[0] + f.len(22.0), r[1] + f.len(131.0),
            paint_a(d::TEXT, d::TEXT_DIM), sub);

        let cx = r[0] + r[2] - f.len(28.0);
        let cy = r[1] + f.len(119.0);
        let rad = f.len(17.0);
        ui.rounded(cx - rad, cy - rad, rad * 2.0, rad * 2.0, rad, paint_a(d::TEXT, 0.12));
        chevron_right(ui, f, cx - f.len(3.0), cy - f.len(6.0), paint(d::TEXT));
        hit(hits, r, Act::News(i));
    }
}

// ---------------------------------------------------------------------------------------------
// The other pages

/// The page heading: title, subtitle and one action button.
fn page_head(ui: &mut Ui, f: &Frame, title: &str, subtitle: &str, action: &str, hits: &mut Vec<Hit>) {
    text(ui, f, Face::SemiBold, f.len(44.0), f.x(d::LEFT), f.y(123.0), paint(d::TEXT), title);
    if !subtitle.is_empty() {
        text(ui, f, Face::Regular, f.len(d::T_BODY), f.x(d::LEFT), f.y(151.0),
            paint_a(d::TEXT, d::TEXT_DIM), subtitle);
    }
    if !action.is_empty() {
        let bw = f.wid(150.0);
        let bh = f.len(50.0);
        let bx = f.x(d::RIGHT) - bw;
        let by = f.y(79.0);
        ui.rounded(bx, by, bw, bh, f.len(12.0), paint_a(d::ACCENT, d::ACCENT_WASH));
        ui.border(bx, by, bw, bh, f.len(12.0), paint(d::ACCENT));
        let lw = ui.measure(Face::Medium, f.len(18.0), action);
        text(ui, f, Face::Medium, f.len(18.0), bx + (bw - lw) / 2.0, by + bh / 2.0 + f.len(6.0), paint(d::ACCENT), action);
        hit(hits, [bx, by, bw, bh], Act::PageAction);
    }
}

/// One plate holding `count` rows with hairlines between them, as the renders draw a list.
fn rows_plate(ui: &mut Ui, f: &Frame, count: usize) -> [f32; 4] {
    let h = ROW_H * count as f32;
    let r = f.rect(d::LEFT, ROW_TOP, d::RIGHT - d::LEFT, h);
    ui.rounded(r[0], r[1], r[2], r[3], f.len(18.0), paint(d::CARD_TOP));
    ui.border(r[0], r[1], r[2], r[3], f.len(18.0), paint_a(d::TEXT, d::HAIRLINE));
    for i in 1..count {
        let y = f.y(ROW_TOP + ROW_H * i as f32);
        ui.fill(r[0] + f.len(24.0), y, r[2] - f.len(48.0), f.len(1.0), paint_a(d::TEXT, 0.07));
    }
    r
}

fn row_rect(f: &Frame, index: usize) -> [f32; 4] {
    f.rect(d::LEFT, ROW_TOP + ROW_H * index as f32, d::RIGHT - d::LEFT, ROW_H)
}

/// A switch, as the renders draw it: a green pill with the knob at the right end when it is on.
fn toggle(ui: &mut Ui, f: &Frame, right: f32, cy: f32, on: bool) {
    let w = f.wid(84.0);
    let h = f.len(40.0);
    let x = right - w;
    let y = cy - h / 2.0;
    let fill = if on { paint(d::CONNECT) } else { paint_a(d::TEXT, 0.22) };
    ui.rounded(x, y, w, h, h / 2.0, fill);
    let knob = h - f.len(8.0);
    let kx = if on { x + w - knob - f.len(4.0) } else { x + f.len(4.0) };
    ui.rounded(kx, y + f.len(4.0), knob, knob, knob / 2.0, paint(0xF7F9FC));
}

fn draw_mods(ui: &mut Ui, f: &Frame, hits: &mut Vec<Hit>) {
    page_head(ui, f, "Mods", "Survival · 259 mods, 41 enabled", "Browse mods", hits);
    let mods: [(&str, &str, bool); 6] = [
        ("Sodium", "0.6.9 · rendering", true),
        ("Iris Shaders", "1.6.1 · rendering", true),
        ("Lithium", "0.14.3 · performance", true),
        ("Xaero's Minimap", "24.2.0 · utility", false),
        ("JEI", "19.4.0 · utility", true),
        ("AppleSkin", "3.0.2 · utility", false),
    ];
    rows_plate(ui, f, mods.len());
    for (i, (name, note, on)) in mods.iter().enumerate() {
        let r = row_rect(f, i);
        text(ui, f, Face::Medium, f.len(20.0), r[0] + f.len(26.0), r[1] + f.len(34.0), paint(d::TEXT), name);
        text(ui, f, Face::Regular, f.len(15.0), r[0] + f.len(26.0), r[1] + f.len(57.0),
            paint_a(d::TEXT, d::TEXT_FAINT), note);
        toggle(ui, f, r[0] + r[2] - f.len(26.0), r[1] + r[3] / 2.0, *on);
        hit(hits, r, Act::Row(i));
    }
}

fn draw_instances(ui: &mut Ui, f: &Frame, hits: &mut Vec<Hit>) {
    page_head(ui, f, "Instances", "4 installed", "+ New instance", hits);
    // (letter, tint, name, note, badge, default?)
    let rows: [(&str, u32, &str, &str, &str, bool); 4] = [
        ("S", 0x3DDC84, "Survival", "1.21.9 · Fabric 0.17.2 · 4 GB", "", true),
        ("C", 0x3FA9F5, "Create Above", "1.20.1 · Forge 47.2 · 6 GB", "", false),
        ("S", 0xF5A623, "Skyblock", "1.21.4 · Fabric 0.16.9 · 3 GB", "", false),
        ("M", 0xE05B5B, "Modded 1.19", "1.19.2 · Forge 43.3 · 8 GB", "Needs update", false),
    ];
    rows_plate(ui, f, rows.len());
    for (i, (letter, tint, name, note, badge, is_default)) in rows.iter().enumerate() {
        let r = row_rect(f, i);
        let side = f.len(40.0);
        let ax = r[0] + f.len(26.0);
        let ay = r[1] + (r[3] - side) / 2.0;
        ui.rounded(ax, ay, side, side, f.len(11.0), paint(*tint));
        let lw = ui.measure(Face::SemiBold, f.len(20.0), letter);
        text(ui, f, Face::SemiBold, f.len(20.0), ax + (side - lw) / 2.0, ay + side / 2.0 + f.len(7.0),
            paint(0x0B0F16), letter);
        text(ui, f, Face::Medium, f.len(20.0), ax + side + f.len(18.0), r[1] + f.len(34.0), paint(d::TEXT), name);
        text(ui, f, Face::Regular, f.len(15.0), ax + side + f.len(18.0), r[1] + f.len(57.0),
            paint_a(d::TEXT, d::TEXT_FAINT), note);

        let play_w = f.wid(90.0);
        let play_h = f.len(40.0);
        let px = r[0] + r[2] - f.len(26.0) - play_w;
        let py = r[1] + (r[3] - play_h) / 2.0;
        let label = "Play";
        let lw2 = ui.measure(Face::Medium, f.len(17.0), label);
        if *is_default {
            let bw = f.wid(88.0);
            let bx = px - f.len(12.0) - bw;
            ui.rounded(bx, py, bw, play_h, f.len(9.0), paint_a(d::TEXT, 0.10));
            let dl = "Default";
            let dlw = ui.measure(Face::Medium, f.len(14.0), dl);
            text(ui, f, Face::Medium, f.len(14.0), bx + (bw - dlw) / 2.0, py + play_h / 2.0 + f.len(5.0),
                paint_a(d::TEXT, d::TEXT_DIM), dl);
        } else if !badge.is_empty() {
            let bw = f.wid(140.0);
            let bx = px - f.len(12.0) - bw;
            ui.rounded(bx, py, bw, play_h, f.len(9.0), paint_a(d::TEXT, 0.10));
            let blw = ui.measure(Face::Medium, f.len(14.0), badge);
            text(ui, f, Face::Medium, f.len(14.0), bx + (bw - blw) / 2.0, py + play_h / 2.0 + f.len(5.0),
                paint_a(d::TEXT, d::TEXT_DIM), badge);
        }
        let fill = if *is_default { paint(d::CONNECT) } else { paint_a(d::TEXT, 0.14) };
        ui.rounded(px, py, play_w, play_h, f.len(9.0), fill);
        let ink = if *is_default { paint(0x0B0F16) } else { paint(d::TEXT) };
        text(ui, f, Face::Medium, f.len(17.0), px + (play_w - lw2) / 2.0, py + play_h / 2.0 + f.len(6.0), ink, label);
        hit(hits, [px, py, play_w, play_h], Act::Row(i));
    }
}

fn draw_store(ui: &mut Ui, f: &Frame, hits: &mut Vec<Hit>) {
    page_head(ui, f, "Store", "Cosmetics and ranks", "My orders", hits);
    let items = [("Winter Cape", "₹149"), ("Ember Wings", "₹249"), ("Rimefell+", "₹499 / month")];
    let gap = 25.0;
    let w = (d::RIGHT - d::LEFT - gap * 2.0) / 3.0;
    for (i, (name, price)) in items.iter().enumerate() {
        let r = f.rect(d::LEFT + i as f32 * (w + gap), ROW_TOP, w, 162.0);
        ui.rounded(r[0], r[1], r[2], r[3], f.len(18.0), paint(d::CARD_TOP));
        ui.border(r[0], r[1], r[2], r[3], f.len(18.0), paint_a(d::TEXT, d::HAIRLINE));
        text(ui, f, Face::Medium, f.len(21.0), r[0] + f.len(26.0), r[1] + f.len(102.0), paint(d::TEXT), name);
        text(ui, f, Face::Regular, f.len(17.0), r[0] + f.len(26.0), r[1] + f.len(135.0),
            paint_a(d::TEXT, d::TEXT_DIM), price);
        hit(hits, r, Act::Row(i));
    }
}

fn draw_profile(ui: &mut Ui, f: &Frame, view: &View<'_>, hits: &mut Vec<Hit>) {
    page_head(ui, f, "Profile", "Microsoft account", "Sign out", hits);
    hit(hits, [f.x(d::RIGHT) - f.wid(150.0), f.y(79.0), f.wid(150.0), f.len(50.0)], Act::SignOut);

    let r = f.rect(d::LEFT, ROW_TOP, d::RIGHT - d::LEFT, 219.0);
    ui.rounded(r[0], r[1], r[2], r[3], f.len(18.0), paint(d::CARD_TOP));
    ui.border(r[0], r[1], r[2], r[3], f.len(18.0), paint_a(d::TEXT, d::HAIRLINE));

    let side = f.len(68.0);
    let ax = r[0] + f.len(30.0);
    let ay = r[1] + f.len(26.0);
    ui.rounded(ax, ay, side, side, f.len(16.0), paint(0x4A90D9));
    let initial = view.account.chars().next().unwrap_or('R').to_uppercase().to_string();
    let iw = ui.measure(Face::SemiBold, f.len(30.0), &initial);
    text(ui, f, Face::SemiBold, f.len(30.0), ax + (side - iw) / 2.0, ay + side / 2.0 + f.len(10.0),
        paint(0xF7F9FC), &initial);
    text(ui, f, Face::SemiBold, f.len(26.0), ax + side + f.len(22.0), r[1] + f.len(58.0),
        paint(d::TEXT), view.account);
    text(ui, f, Face::Regular, f.len(16.0), ax + side + f.len(22.0), r[1] + f.len(84.0),
        paint_a(d::TEXT, d::TEXT_DIM), "Rimefell Client 0.2.0 · Java 21");

    let stats = [("126h", "PLAY TIME"), ("4", "INSTANCES"), ("41", "MODS ON"), ("2", "FRIENDS")];
    for (i, (value, label)) in stats.iter().enumerate() {
        let sx = r[0] + f.len(30.0) + i as f32 * f.wid(108.0);
        text(ui, f, Face::SemiBold, f.len(22.0), sx, r[1] + f.len(160.0), paint(d::TEXT), value);
        text(ui, f, Face::Medium, f.len(12.0), sx, r[1] + f.len(184.0),
            paint_a(d::TEXT, d::TEXT_FAINT), label);
    }
}

fn draw_servers_page(ui: &mut Ui, f: &Frame, view: &View<'_>, hits: &mut Vec<Hit>) {
    page_head(ui, f, "Servers", "Indian servers, sorted by who is on now", "Refresh", hits);
    rows_plate(ui, f, view.servers.len().max(1));
    for (i, row) in view.servers.iter().enumerate() {
        let r = row_rect(f, i);
        let side = f.len(40.0);
        let ax = r[0] + f.len(26.0);
        let ay = r[1] + (r[3] - side) / 2.0;
        ui.rounded(ax, ay, side, side, f.len(11.0), paint(d::CARD_BOTTOM));
        let initial = row.name.chars().next().unwrap_or('?').to_uppercase().to_string();
        let iw = ui.measure(Face::SemiBold, f.len(19.0), &initial);
        text(ui, f, Face::SemiBold, f.len(19.0), ax + (side - iw) / 2.0, ay + side / 2.0 + f.len(7.0),
            paint(d::CONNECT), &initial);
        text(ui, f, Face::Medium, f.len(20.0), ax + side + f.len(18.0), r[1] + f.len(34.0), paint(d::TEXT), &row.name);
        text(ui, f, Face::Regular, f.len(15.0), ax + side + f.len(18.0), r[1] + f.len(57.0),
            paint_a(d::TEXT, d::TEXT_FAINT), &row.ip);
        let count = row.count();
        let cw = ui.measure(Face::Regular, f.len(16.0), &count);
        text(ui, f, Face::Regular, f.len(16.0), r[0] + r[2] - f.len(180.0) - cw, r[1] + f.len(45.0),
            paint_a(d::TEXT, d::TEXT_DIM), &count);
        let pw = f.wid(120.0);
        let ph = f.len(38.0);
        let px = r[0] + r[2] - f.len(30.0) - pw;
        let py = r[1] + (r[3] - ph) / 2.0;
        ui.border(px, py, pw, ph, f.len(10.0), paint(d::CONNECT));
        let lw = ui.measure(Face::Medium, f.len(16.0), "Connect");
        text(ui, f, Face::Medium, f.len(16.0), px + (pw - lw) / 2.0, py + ph / 2.0 + f.len(6.0), paint(d::CONNECT), "Connect");
        hit(hits, [px, py, pw, ph], Act::Connect(i));
    }
}

fn draw_settings(ui: &mut Ui, f: &Frame, hits: &mut Vec<Hit>) {
    page_head(ui, f, "Settings", "Everything for the launcher and the game", "Reset", hits);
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
        ui.rounded(r[0], r[1], r[2], r[3], f.len(18.0), paint(d::CARD_TOP));
        ui.border(r[0], r[1], r[2], r[3], f.len(18.0), paint_a(d::TEXT, d::HAIRLINE));
        glyph(ui, f, *glyph_kind, r[0] + f.len(92.0), r[1] + r[3] / 2.0, f.len(11.0),
            paint_a(d::TEXT, d::TEXT_DIM));
        ui.fill(r[0] + f.len(170.0), r[1] + f.len(30.0), f.len(1.0), r[3] - f.len(60.0),
            paint_a(d::TEXT, d::HAIRLINE));
        text(ui, f, Face::Medium, f.len(22.0), r[0] + f.len(201.0), r[1] + f.len(59.0), paint(d::TEXT), name);
        text(ui, f, Face::Regular, f.len(16.0), r[0] + f.len(201.0), r[1] + f.len(85.0),
            paint_a(d::TEXT, d::TEXT_DIM), note);
        hit(hits, r, Act::SettingsCard(i));
    }

    let buttons = ["News", "Discord", "GitHub"];
    let mut bx = f.x(d::RIGHT);
    for (i, label) in buttons.iter().enumerate().rev() {
        let bw = f.wid(96.0);
        let bh = f.len(40.0);
        bx -= bw;
        let by = f.y(944.0);
        ui.rounded(bx, by, bw, bh, f.len(12.0), paint_a(d::TEXT, d::TILE_FILL));
        ui.border(bx, by, bw, bh, f.len(12.0), paint_a(d::TEXT, d::TILE_LINE));
        let lw = ui.measure(Face::Medium, f.len(17.0), label);
        text(ui, f, Face::Medium, f.len(17.0), bx + (bw - lw) / 2.0, by + bh / 2.0 + f.len(6.0),
            paint_a(d::TEXT, d::TEXT_DIM), label);
        hit(hits, [bx, by, bw, bh], Act::Footer(i));
        bx -= f.len(10.0);
    }
}

fn draw_help(ui: &mut Ui, f: &Frame, hits: &mut Vec<Hit>) {
    page_head(ui, f, "Help", "Guides and shortcuts", "", hits);
    let rows = [
        ("Getting started", "Prepare the game files and launch for the first time"),
        ("Controls", "Touch layout, controllers and the keyboard"),
        ("Mods and packs", "Installing, updating and removing them"),
        ("Problems", "Diagnostics, logs and what to send us"),
    ];
    rows_plate(ui, f, rows.len());
    for (i, (name, note)) in rows.iter().enumerate() {
        let r = row_rect(f, i);
        text(ui, f, Face::Medium, f.len(20.0), r[0] + f.len(26.0), r[1] + f.len(34.0), paint(d::TEXT), name);
        text(ui, f, Face::Regular, f.len(15.0), r[0] + f.len(26.0), r[1] + f.len(57.0),
            paint_a(d::TEXT, d::TEXT_FAINT), note);
        hit(hits, r, Act::Row(i));
    }
}

/// The pages the shell draws as a list of rows: News, Cosmetics, Themes, Screenshots.
fn draw_list_page(ui: &mut Ui, f: &Frame, page: usize, hits: &mut Vec<Hit>) {
    let (title, subtitle, action) = page_copy(page);
    page_head(ui, f, title, subtitle, action, hits);
    let rows = page_rows(page);
    rows_plate(ui, f, rows.len());
    for (i, (name, note)) in rows.iter().enumerate() {
        let r = row_rect(f, i);
        text(ui, f, Face::Medium, f.len(20.0), r[0] + f.len(26.0), r[1] + f.len(34.0), paint(d::TEXT), name);
        text(ui, f, Face::Regular, f.len(15.0), r[0] + f.len(26.0), r[1] + f.len(57.0),
            paint_a(d::TEXT, d::TEXT_FAINT), note);
        let pw = f.wid(120.0);
        let ph = f.len(38.0);
        let px = r[0] + r[2] - f.len(30.0) - pw;
        let py = r[1] + (r[3] - ph) / 2.0;
        ui.border(px, py, pw, ph, f.len(10.0), paint(d::CONNECT));
        let lw = ui.measure(Face::Medium, f.len(16.0), "Open");
        text(ui, f, Face::Medium, f.len(16.0), px + (pw - lw) / 2.0, py + ph / 2.0 + f.len(6.0), paint(d::CONNECT), "Open");
        hit(hits, r, Act::Row(i));
    }
}

fn page_copy(page: usize) -> (&'static str, &'static str, &'static str) {
    match page {
        1 => ("News", "What shipped, and what is coming", "Mark read"),
        4 => ("Cosmetics", "Capes, wings and hats for your character", "Browse"),
        5 => ("Themes", "Colour and shape for the whole launcher", "Import"),
        6 => ("Screenshots", "What you have captured in game", "Open folder"),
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
        _ => vec![("Nothing here yet", "")],
    }
}

/// The row height and where the first row starts, in design pixels, for every list page.
const ROW_H: f32 = 78.0;
const ROW_TOP: f32 = 186.0;

// ---------------------------------------------------------------------------------------------
// Pieces

/// A plate in the design's tint. The `Ui` has no blur of its own, so this is the tint over the
/// background the caller already drew: the frosted look of the render, without the blur pass.
fn glass(ui: &mut Ui, rect: [f32; 4], radius: f32, tint: f32) {
    ui.rounded(rect[0], rect[1], rect[2], rect[3], radius, paint_a(0x0A1018, tint));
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
    let ink = paint_a(d::TEXT, d::TEXT_DIM);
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
            ui.fill(cx - s * 0.7, cy + s * 0.4, s * 1.4, s * 0.6, paint(0x0A1018));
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
