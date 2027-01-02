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

use super::rimefell_assets as art;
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
    /// The game is starting: the pill says so instead of offering the same tap twice.
    pub launching: bool,
    pub servers: &'a [ServerRow],
    /// The launcher's last message: an honest answer when a control is not wired yet.
    pub status: Option<&'a str>,
    /// What is typed into the home screen's search field, and whether the field has the keyboard.
    /// The field draws its filled state from this rather than from a sample string.
    pub query: &'a str,
    pub searching: bool,
}

#[derive(Clone, Debug)]
pub struct ServerRow {
    pub name: String,
    pub ip: String,
    /// The picture's key: the server's own icon, as its API serves it.
    pub logo: &'static str,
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
        .map(|&(name, ip, logo, online, max, up)| ServerRow {
            name: name.to_owned(),
            ip: ip.to_owned(),
            logo,
            online,
            max,
            up,
        })
        .collect()
}

thread_local! {
    /// Where the background picture was drawn, in dp: the plates crop their blurred copy of it
    /// against the same rectangle, so a plate shows the part of the picture that is behind it.
    static SCREEN: std::cell::Cell<[f32; 4]> = const { std::cell::Cell::new([0.0, 0.0, 0.0, 0.0]) };
}

thread_local! {
    /// How far each page's list is scrolled, in dp, with one slot per rail item so no page's offset
    /// can move another's. The value is clamped where the list is drawn, against that page's own
    /// overflow, so a short list cannot be dragged and a long one stops at its last row.
    static SCROLL: std::cell::RefCell<[f32; RAIL.len()]> =
        const { std::cell::RefCell::new([0.0; RAIL.len()]) };
}

/// One row of a page that lists the client's own things: an instance, a mod. The shell draws what
/// the client has and never invents a row, so an empty list is drawn as an empty state.
#[derive(Clone, Debug)]
pub struct ListRow {
    pub name: String,
    pub note: String,
    /// Something the client wants said about the row, such as "Needs update".
    pub badge: Option<String>,
    /// A switch's state, for a row that can be turned on and off.
    pub on: Option<bool>,
    /// The tile's tint, for the rows the design draws as a lettered tile.
    pub tint: u32,
}

thread_local! {
    /// The client's own rows for the pages that list things: instances first, then the mods of the
    /// instance that is open. The app hands them over each frame; they live here rather than in
    /// [`View`] so the renderer can draw the pages without the app's data model.
    static LISTS: std::cell::RefCell<(Vec<ListRow>, Vec<ListRow>)> =
        const { std::cell::RefCell::new((Vec::new(), Vec::new())) };
}

/// Hands the shell this frame's instances and mods. An empty list draws an honest empty state, not
/// the design's sample rows.
pub fn set_lists(instances: Vec<ListRow>, mods: Vec<ListRow>) {
    LISTS.with(|l| *l.borrow_mut() = (instances, mods));
}

fn lists() -> (Vec<ListRow>, Vec<ListRow>) {
    LISTS.with(|l| l.borrow().clone())
}

/// What the launch pill can honestly say, decided by the app from the client's own state.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum LaunchView {
    /// The game's files are in place: the pill starts the game.
    #[default]
    Ready,
    /// They are not, so the tap opens the client's setup flow instead of starting a game that
    /// cannot start. The pill says so rather than promising a launch it cannot perform.
    SetupRequired,
    /// A launch has been tapped and has not handed over yet. `cancelable` is true only while the
    /// tap can still be taken back.
    Starting { cancelable: bool },
}

thread_local! {
    /// The launch pill's state for this frame, put there by the app.
    static LAUNCH: std::cell::RefCell<LaunchView> = const { std::cell::RefCell::new(LaunchView::Ready) };
}

/// Hands the shell the launch state the client is actually in.
pub fn set_launch(state: LaunchView) {
    LAUNCH.with(|l| *l.borrow_mut() = state);
}

fn launch_view() -> LaunchView {
    LAUNCH.with(|l| l.borrow().clone())
}

thread_local! {
    /// The screenshots the player actually has, newest first, handed over by the app each frame.
    static SHOTS: std::cell::RefCell<Vec<String>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// Hands the shell the player's real screenshots. Empty draws the empty state, never a placeholder.
pub fn set_screenshots(names: Vec<String>) {
    SHOTS.with(|s| *s.borrow_mut() = names);
}

fn screenshots() -> Vec<String> {
    SHOTS.with(|s| s.borrow().clone())
}

thread_local! {
    /// The control the finger is holding down. The app sets it on touch-down and clears it on
    /// release, so a press is drawn on the frame it happens rather than after the tap completes.
    static PRESSED: std::cell::RefCell<Option<Act>> = const { std::cell::RefCell::new(None) };
}

/// Tells the shell which control is held down right now, so it can draw its pressed state.
pub fn set_pressed(control: Option<Act>) {
    PRESSED.with(|p| *p.borrow_mut() = control);
}

fn pressed_control() -> Option<Act> {
    PRESSED.with(|p| *p.borrow())
}

thread_local! {
    /// The launcher's own news, handed over by the app each frame. Empty means there is no news to
    /// show, and the home screen draws no news shelf at all rather than an empty one.
    static NEWS: std::cell::RefCell<Vec<(String, String)>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// Hands the shell this frame's news. An empty list removes the shelf from the home screen.
pub fn set_news(items: Vec<(String, String)>) {
    NEWS.with(|n| *n.borrow_mut() = items);
}

fn news_items() -> Vec<(String, String)> {
    NEWS.with(|n| n.borrow().clone())
}

thread_local! {
    /// Which Help topic is open: 0 is the list, 1..4 are the topics.
    static HELP_TOPIC: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Opens a Help topic; 0 goes back to the list.
pub fn set_help_topic(topic: usize) {
    HELP_TOPIC.with(|t| t.set(topic));
}

/// Move the active page's list by `dy` dp. Dragging up is positive, the same sense the rest of the
/// launcher's lists use.
pub fn scroll_by(page: usize, dy: f32) {
    SCROLL.with(|s| {
        if let Some(slot) = s.borrow_mut().get_mut(page) {
            *slot += dy;
        }
    });
}

/// Put a page's list at a fixed offset from the top, in dp. The renderer uses it to draw a scrolled
/// frame, and it is what a test would set; the app itself only ever nudges with [`scroll_by`].
pub fn set_scroll(page: usize, dp: f32) {
    SCROLL.with(|s| {
        if let Some(slot) = s.borrow_mut().get_mut(page) {
            *slot = dp.max(0.0);
        }
    });
}

/// How far a page's list is scrolled, clamped to what that page has to scroll: a list shorter than
/// its viewport cannot be dragged at all, and the last row is the end of the travel.
fn list_offset(page: usize, rows: usize, f: &Frame) -> f32 {
    let max = f.len(ROW_H * rows.saturating_sub(LIST_ROWS) as f32).max(0.0);
    SCROLL.with(|s| {
        let mut s = s.borrow_mut();
        let clamped = s.get(page).copied().unwrap_or(0.0).clamp(0.0, max);
        if let Some(slot) = s.get_mut(page) {
            *slot = clamped;
        }
        clamped
    })
}

/// The plate a list sits on. The hairlines are not drawn here: they belong to the rows, which move
/// with the scroll.
fn list_plate(ui: &mut Ui, f: &Frame, rows: usize) -> [f32; 4] {
    let h = ROW_H * rows as f32;
    let r = f.rect(d::LEFT, ROW_TOP, d::RIGHT - d::LEFT, h);
    ui.rounded(r[0], r[1], r[2], r[3], f.len(18.0), paint(d::CARD_TOP));
    ui.border(r[0], r[1], r[2], r[3], f.len(18.0), paint_a(d::TEXT, d::HAIRLINE));
    r
}

/// The hairline above a row, at the row's scrolled position.
fn row_rule(ui: &mut Ui, f: &Frame, r: [f32; 4]) {
    ui.fill(r[0] + f.wid(24.0), r[1], r[2] - f.wid(48.0), f.rule(), paint_a(d::TEXT, 0.07));
}

/// Whether a row's rectangle is inside the list's viewport at all: a row scrolled out of sight keeps
/// its place in the content but takes no touch, or a finger would land on something it cannot see.
fn row_visible(r: [f32; 4], clip: [f32; 4]) -> bool {
    r[1] + r[3] > clip[1] && r[1] < clip[1] + clip[3]
}

/// What a page shows when the client has nothing to list: the design's plate with the truth on it,
/// and no invented rows.
fn empty_state(ui: &mut Ui, f: &Frame, title: &str, note: &str) {
    let r = list_plate(ui, f, 2);
    let cx = r[0] + r[2] / 2.0;
    let tw = ui.measure(Face::Medium, f.len(38.0), title);
    text(ui, f, Face::Medium, f.len(38.0), cx - tw / 2.0, r[1] + f.len(52.0), paint(d::TEXT), title);
    let nw = ui.measure(Face::Regular, f.len(28.5), note);
    text(ui, f, Face::Regular, f.len(28.5), cx - nw / 2.0, r[1] + f.len(82.0),
        paint_a(d::TEXT, d::TEXT_FAINT), note);
}

/// Type is drawn 1.9x its layout size: the design's type was drawn for a 2400-wide canvas that
/// shrinks to a 978-dp phone, which put body text at 8 dp. Layout numbers stay as they are; only
/// the type and the boxes that hold it were re-set.
const TYPE_BOOST: f32 = 1.9;

/// The hexagon's size as a fraction of the title's type size: it tracks the type when the wordmark
/// shrinks instead of staying at a fixed length.
const HEX_RATIO: f32 = 0.51;

/// The design space, converted into the client's dp.
struct Frame {
    s: f32,
    ox: f32,
    oy: f32,
    density: f32,
}

impl Frame {
    fn new(w: f32, h: f32, safe: d::SafeArea, density: f32) -> Self {
        let [cx, cy, cw, ch] = safe.content(w, h);
        // One uniform scale, letterboxed and centred in what the safe area leaves. Stretching the
        // two axes independently (sx = cw/2400, sy = ch/1080) kept landscape phones full but
        // squeezed every width while keeping type at full height on anything far from 20:9, and
        // on a portrait surface it made the text enormous and the boxes paper thin.
        let s = (cw / d::DESIGN_W).min(ch / d::DESIGN_H).max(0.02);
        let ox = cx + (cw - d::DESIGN_W * s) * 0.5;
        let oy = cy + (ch - d::DESIGN_H * s) * 0.5;
        Self { s, ox, oy, density: density.max(0.5) }
    }

    /// Snaps a length to a whole device pixel: without this a one-pixel rule rounds to nothing on
    /// some densities and the plates lose their edges.
    fn px(&self, v: f32) -> f32 {
        (v * self.density).round() / self.density
    }

    fn x(&self, v: f32) -> f32 {
        self.px(self.ox + v * self.s)
    }

    fn y(&self, v: f32) -> f32 {
        self.px(self.oy + v * self.s)
    }

    /// A length on the design scale: type sizes, radii, rule thickness, widths.
    fn len(&self, v: f32) -> f32 {
        let px = self.px(v * self.s);
        if v > 0.0 && px <= 0.0 { 1.0 / self.density } else { px }
    }

    /// Exactly one device pixel: a hairline that survives every density and stays a hairline.
    fn rule(&self) -> f32 {
        1.0 / self.density
    }

    /// A length on the design scale: widths.
    fn wid(&self, v: f32) -> f32 {
        self.px(v * self.s)
    }


    fn rect(&self, x: f32, y: f32, w: f32, h: f32) -> [f32; 4] {
        [self.x(x), self.y(y), self.wid(w), self.len(h)]
    }
}

/// A design token as a colour the `Ui` will actually draw: the tokens are already packed by
/// `color::hex`, so this only turns the alpha byte on. Encoding them a second time swapped red and
/// blue on every colour whose channels differ, which is why the cards painted orange-brown and the
/// accent painted mint while every grey looked right.
fn paint(c: u32) -> u32 {
    c | 0xFF00_0000
}

/// The same colour at a fraction of its opacity.
fn paint_a(c: u32, a: f32) -> u32 {
    color::with_alpha(paint(c), a)
}

/// A plain `0xRRGGBB` literal from this module, packed the way the `Ui` wants it.
fn rgb(c: u32) -> u32 {
    color::hex(c, 255)
}

/// The same literal at a fraction of its opacity.
fn rgba(c: u32, a: f32) -> u32 {
    color::with_alpha(rgb(c), a)
}

/// Geist's hhea metrics, which all four faces share: upem 1000, ascender 1005, descender -295.
const UPEM: f32 = 1000.0;
const ASCENT_EM: f32 = 1005.0 / UPEM;
const DESCENT_EM: f32 = 295.0 / UPEM;
/// The line box `Ui::text` builds, in em (`size * 1.45` in `android_control_theme`).
const LINE_EM: f32 = 1.45;
/// Where the baseline sits inside that box, in em: the glyph box is centred in the line box and the
/// baseline is the ascent below its top. The design's numbers are baselines, so every string is
/// drawn this much higher than the `Ui` is told. A face with different metrics makes this wrong, so
/// the derivation is spelled out and asserted rather than written down as a magic number.
const BASELINE: f32 = (LINE_EM - (ASCENT_EM + DESCENT_EM)) / 2.0 + ASCENT_EM;
const _: () = assert!((BASELINE - 1.08).abs() < 0.001, "Geist's metrics changed: recompute BASELINE");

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
    /// Cancel a launch that has been tapped but has not handed over to the game yet.
    CancelLaunch,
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
    /// Open a Help topic by index; 0 returns to the list.
    HelpTopic(usize),
    /// The PROFILE button on the home page's card.
    ProfileOpen,
    /// The card's own Play pill.
    PanelPlay,
    /// The card's banner strip.
    Banner,
    /// One of the card's social tiles, by index.
    Social(usize),
    /// The search field across the top of the home screen.
    SearchField,
    /// One of the home screen's three chips, by index.
    Chip(usize),
    /// A profile row's Play pill in the Popular Profiles panel, by index.
    ProfilePlay(usize),
}

/// One drawn control: where it is, in the client's dp, and what it does.
#[derive(Clone, Copy, Debug)]
pub struct Hit {
    /// The tap target: the drawn rect grown to the tap floor.
    pub rect: [f32; 4],
    /// Where the control is actually drawn, for the pressed plate.
    pub drawn: [f32; 4],
    pub act: Act,
}

/// The smallest target a finger can hit reliably, in dp. Anything drawn smaller still takes a tap
/// over the whole floor, which is what stops a 20-dp rail glyph needing two taps.
const MIN_TAP_DP: f32 = 48.0;

fn hit(hits: &mut Vec<Hit>, rect: [f32; 4], act: Act) {
    push_hit(hits, rect, act, MIN_TAP_DP, MIN_TAP_DP);
}

/// A target whose neighbours sit closer than a full floor: it grows to the largest size that still
/// fits the space it has, so two neighbours can never swallow each other's taps.
fn hit_capped(hits: &mut Vec<Hit>, rect: [f32; 4], act: Act, cap_w: f32, cap_h: f32) {
    push_hit(hits, rect, act, cap_w.min(MIN_TAP_DP), cap_h.min(MIN_TAP_DP));
}

/// Grows a drawn rectangle to the given floor around its own centre, so the target stays where the
/// control looks like it is.
fn push_hit(hits: &mut Vec<Hit>, rect: [f32; 4], act: Act, floor_w: f32, floor_h: f32) {
    let (w, h) = (rect[2].max(floor_w), rect[3].max(floor_h));
    hits.push(Hit {
        rect: [rect[0] - (w - rect[2]) * 0.5, rect[1] - (h - rect[3]) * 0.5, w, h],
        drawn: rect,
        act,
    });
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

    background(ui, w, h);

    let mut hits = Vec::new();
    draw_rail(ui, &f, view, &mut hits);
    draw_top_bar(ui, &f, view);
    match view.active {
        0 => draw_home(ui, &f, view, &mut hits),
        1 => draw_news_page(ui, &f, &mut hits),
        2 => draw_instances(ui, &f, &mut hits),
        4 => draw_cosmetics(ui, &f, &mut hits),
        5 => draw_themes(ui, &f, &mut hits),
        6 => draw_screenshots(ui, &f, &mut hits),
        3 => draw_mods(ui, &f, &mut hits),
        7 => draw_servers_page(ui, &f, view, &mut hits),
        8 => draw_profile(ui, &f, view, &mut hits),
        9 => draw_store(ui, &f, &mut hits),
        10 => draw_settings(ui, &f, &mut hits),
        11 => draw_help(ui, &f, &mut hits),
        // Every rail index is handled above. A thirteenth item cannot draw a blank page: it draws
        // Home, and the assert catches the mistake in debug builds.
        other => {
            debug_assert!(other < RAIL.len(), "rail item {other} has no page");
            draw_home(ui, &f, view, &mut hits)
        }
    }
    // The held control's pressed state, drawn last so nothing covers it: a wash and an outline on
    // the control's own rectangle, so the press is visible on the frame the finger lands.
    if let Some(act) = pressed_control()
        && let Some(h) = hits.iter().find(|h| h.act == act)
    {
        let r = h.drawn;
        let radius = (r[3] * 0.5).min(f.len(22.0));
        ui.rounded(r[0], r[1], r[2], r[3], radius, paint_a(d::ACCENT, 0.22));
        ui.border(r[0], r[1], r[2], r[3], radius, paint(d::ACCENT));
    }
    if let Some(status) = view.status {
        toast(ui, &f, status);
    }
    hits
}

/// The launcher's last message, as a pill at the foot of the screen.
fn toast(ui: &mut Ui, f: &Frame, message: &str) {
    let size = f.len(d::T_SMALL * TYPE_BOOST);
    let max_w = f.wid(d::RIGHT - d::LEFT - 40.0);
    let shown = ui.fit_text(Face::Regular, size, message, max_w);
    let tw = ui.measure(Face::Regular, size, &shown);
    let th = f.len(46.0);
    let pad = f.wid(22.0);
    let left = f.x(d::LEFT) + (f.wid(d::RIGHT - d::LEFT) - tw) / 2.0 - pad;
    let top = f.y(d::DESIGN_H) - th - f.len(16.0);
    ui.rounded(left, top, tw + pad * 2.0, th, th / 2.0, rgba(0x0A1018, 0.94));
    ui.border(left, top, tw + pad * 2.0, th, th / 2.0, paint_a(d::TEXT, d::HAIRLINE));
    text(ui, f, Face::Regular, size, left + pad, top + th / 2.0 + f.len(6.0), paint(d::TEXT), &shown);
}

/// The approved background, scaled to cover the window so nothing letterboxes, over the design's
/// near-black field in case the picture ever fails to decode.
fn background(ui: &mut Ui, w: f32, h: f32) {
    ui.fill(0.0, 0.0, w, h, rgb(0x02040A));
    let drawn = art::with("bg", |p| {
        let s = (w / p.width as f32).max(h / p.height as f32);
        let (dw, dh) = (p.width as f32 * s, p.height as f32 * s);
        let (dx, dy) = ((w - dw) * 0.5, (h - dh) * 0.5);
        ui.image("rimefell-bg", p.width, p.height, &p.rgba, dx, dy, dw, dh);
        [dx, dy, dw, dh]
    });
    SCREEN.with(|screen| screen.set(drawn.unwrap_or([0.0, 0.0, w, h])));
}

/// A server's icon, drawn square and centred. False when the picture is missing, so the caller can
/// fall back to its lettered tile.
fn server_icon(ui: &mut Ui, key: &'static str, cx: f32, cy: f32, size: f32) -> bool {
    art::with(key, |p| {
        ui.image(key, p.width, p.height, &p.rgba, cx - size * 0.5, cy - size * 0.5, size, size);
    })
    .is_some()
}

/// The violet the chosen background puts behind the banner. Centred on the glow point inside the
/// banner and built from many faint concentric plates, so it falls off instead of showing edges.
/// The plates are rounded like the banner and inset from its corners, because the scissor is a
/// rectangle and a clipped plate would paint the notch outside the arc.
fn glow(ui: &mut Ui, f: &Frame) {
    let cx = f.x(d::HERO_X + d::HERO_W * d::HERO_GLOW_X);
    let cy = f.y(d::HERO_Y + d::HERO_H * d::HERO_GLOW_Y);
    // The mock's wash is wide, reaching from behind the wordmark across most of the banner, so the
    // plates are the design's own radius and the scissor is what keeps them off the panel, the
    // section header and the cards. Inset by the corner radius so the scissor's square corners
    // never square off the banner's arcs.
    let inset = f.len(d::HERO_R);
    let r0 = f.rect(d::HERO_X, d::HERO_Y, d::HERO_W, d::HERO_H);
    ui.set_clip(Some([r0[0] + inset, r0[1] + inset, r0[2] - inset * 2.0, r0[3] - inset * 2.0]));
    let max_r = f.len(d::HERO_GLOW_R);
    let steps = 22;
    for i in 0..steps {
        let k = i as f32 / (steps - 1) as f32;
        let r = max_r * (1.0 - k) + f.len(6.0);
        ui.rounded(cx - r, cy - r, r * 2.0, r * 2.0, r, paint_a(d::HERO_GLOW, 0.05));
    }
    ui.set_clip(None);
}

// ---------------------------------------------------------------------------------------------
// Chrome

/// The six rail items the approved screen draws, as indices into [`RAIL`]. The app's rail has more
/// destinations than the board shows; these six are the ones on it, in its order.
const HOME_RAIL: [usize; 6] = [0, 2, 8, 3, 10, 1];

fn draw_rail(ui: &mut Ui, f: &Frame, view: &View<'_>, hits: &mut Vec<Hit>) {
    let rail = f.rect(0.0, 0.0, d::RAIL_W, d::DESIGN_H);
    ui.fill(rail[0], rail[1], rail[2], rail[3], paint(d::RAIL));

    // The mark at the head of the rail.
    let mw = f.wid(34.0);
    let mx = f.x(d::H2_RAIL_X) + (f.wid(d::H2_RAIL_ICON) - mw) * 0.5;
    let my = f.y(46.0);
    let ink = paint(d::H2_VIOLET);
    segment(ui, mx + mw * 0.5, my + f.len(4.0), mx + mw * 0.5, my + f.len(38.0), f.len(3.0), ink);
    for i in 0..4 {
        let y = my + f.len(6.0) + i as f32 * f.len(7.0);
        let half = mw * (0.5 - i as f32 * 0.1);
        segment(ui, mx + mw * 0.5 - half, y, mx + mw * 0.5 + half, y + f.len(4.0), f.len(2.4), ink);
    }

    for (slot, index) in HOME_RAIL.iter().enumerate() {
        let item = &RAIL[*index];
        let top = d::H2_RAIL_FIRST + slot as f32 * d::H2_RAIL_STEP;
        let rect = f.rect(d::H2_RAIL_X, top, d::H2_RAIL_ICON, d::H2_RAIL_ICON + 7.0);
        let on = *index == view.active;
        if on {
            ui.rounded(rect[0], rect[1], rect[2], rect[3], f.len(14.0), paint(d::H2_VIOLET_DIM));
            ui.border(rect[0], rect[1], rect[2], rect[3], f.len(14.0), paint_a(d::H2_VIOLET, 0.9));
        }
        let ink = if on { paint(d::TEXT) } else { paint_a(d::TEXT, 0.55) };
        glyph(ui, f, item.glyph, rect[0] + rect[2] * 0.5, rect[1] + rect[3] * 0.5, f.len(26.0), ink);
        hit_capped(hits, rect, Act::Rail(*index), f.wid(d::RAIL_W), f.len(d::H2_RAIL_STEP));
    }

    // The account tile at the foot of the rail, with the player's own head.
    {
        use crate::ha_launcher::skin_head::AvatarHead as _;
        let rect = f.rect(d::H2_RAIL_X, d::H2_AVATAR_Y, d::H2_RAIL_ICON, d::H2_RAIL_ICON);
        ui.rounded(rect[0], rect[1], rect[2], rect[3], f.len(14.0), paint_a(d::TEXT, 0.06));
        ui.border(rect[0], rect[1], rect[2], rect[3], f.len(14.0), paint_a(d::TEXT, 0.08));
        let name = view.account.trim();
        let inner = f.len(6.0);
        if !name.is_empty() {
            ui.avatar_head_2d(rect[0] + inner, rect[1] + inner, rect[2] - inner * 2.0, name);
        }
        let dot = f.len(4.5);
        ui.rounded(rect[0] + rect[2] - dot * 2.4, rect[1] + rect[3] - dot * 2.4, dot * 2.0, dot * 2.0,
            dot, paint(d::H2_GREEN));
        hit(hits, rect, Act::Rail(8));
    }
}

fn draw_top_bar(ui: &mut Ui, f: &Frame, view: &View<'_>) {
    let base = f.y(52.0);
    let size = f.len(d::T_NAV * TYPE_BOOST);
    let lead = "All Systems Go, ";
    let w0 = text(ui, f, Face::Regular, size, f.x(d::LEFT), base, paint_a(d::TEXT, d::TEXT_DIM), lead);
    let w1 = text(ui, f, Face::Medium, size, f.x(d::LEFT) + w0, base, paint(d::TEXT), view.account);
    // The owner's crown, then the account chevron.
    let cx = f.x(d::LEFT) + w0 + w1 + f.wid(14.0);
    crown(ui, f, cx, base - f.len(7.0), paint(d::CROWN));
    chevron_down(ui, f, cx + f.wid(20.0), base - f.len(8.0), paint_a(d::TEXT, d::TEXT_DIM));

    // The population the server list last reported. Nothing has reported yet, so the readout and
    // its live dot stay off rather than claiming a live zero.
    if let Some(online) = view.online {
        let label = format!("{} Online", thousands(online));
        let ow = ui.measure(Face::Regular, size, &label);
        text(ui, f, Face::Regular, size, f.x(d::RIGHT) - ow, base, paint(d::TEXT), &label);
        let dot = f.len(5.5);
        let dx = f.x(d::RIGHT) - ow - f.wid(18.0);
        ui.rounded(dx - dot, base - f.len(13.0), dot * 2.0, dot * 2.0, dot, paint(d::LIVE));
    }
}

// ---------------------------------------------------------------------------------------------
// Home

fn draw_home(ui: &mut Ui, f: &Frame, view: &View<'_>, hits: &mut Vec<Hit>) {
    // The approved home screen: search, hero, three chips and Play, then the news and profiles
    // panels. Every block is placed from the frozen board's own coordinates.
    home_search(ui, f, view, hits);
    home_hero(ui, f, view, hits);
    home_chips(ui, f, hits);
    home_news(ui, f, hits);
    home_profiles(ui, f, hits);
}

/// The one line of promo copy on the hero. It is the board's own line, kept in one place so it is
/// not scattered through the drawing code.
/// Where the hero's crop sits down the source frame, and how dark its left edge goes. Both are
/// design values from the approved render and are fixed here so they cannot drift.
const HERO_BAND_ANCHOR: f32 = 0.70;
const HERO_SCRIM_LEFT: f32 = 0.82;

const HERO_SUB: [&str; 2] = [
    "The ultimate Minecraft launcher",
    "for a better gaming experience.",
];

/// The newest news item's version, when the feed names one. The launcher has no version of its own
/// to report, so this reads the version out of the real headline rather than inventing a number.
fn latest_version() -> Option<String> {
    let items = news_items();
    let title = items.first()?.0.clone();
    let token = title
        .split(|c: char| c.is_whitespace() || c == ':' || c == ',')
        .find(|t| {
            let mut parts = t.split('.');
            let first = parts.next().unwrap_or("");
            first.len() <= 2 && first.chars().all(|c| c.is_ascii_digit())
                && parts.clone().count() >= 1
                && parts.all(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_digit()))
        })?;
    Some(token.trim_matches(|c: char| !c.is_ascii_digit() && c != '.').to_string())
}

fn home_search(ui: &mut Ui, f: &Frame, view: &View<'_>, hits: &mut Vec<Hit>) {
    let r = f.rect(d::H2_SEARCH[0], d::H2_SEARCH[1], d::H2_SEARCH[2], d::H2_SEARCH[3]);
    let rad = f.len(d::H2_SEARCH[3] * 0.5);
    ui.rounded(r[0], r[1], r[2], r[3], rad, paint(d::H2_PANEL));
    // The focused state is the accent ring, and it is drawn only when the field really has the
    // keyboard: the launcher reports that, so the ring is never a decoration.
    if view.searching {
        ui.border(r[0], r[1], r[2], r[3], rad, paint(d::H2_VIOLET));
    } else {
        ui.border(r[0], r[1], r[2], r[3], rad, paint_a(d::TEXT, 0.05));
    }
    magnifier(ui, f, r[0] + f.wid(36.0), r[1] + r[3] * 0.5, f.len(13.0), paint_a(d::TEXT, 0.5));
    let typed = view.query.trim();
    let base = r[1] + r[3] * 0.5 + f.len(7.0);
    if typed.is_empty() {
        text(ui, f, Face::Regular, f.len(19.0), r[0] + f.wid(66.0), base,
            paint_a(d::TEXT, 0.45), "Search for profiles, mods, or servers...");
    } else {
        let fitted = ui.fit_text(Face::Regular, f.len(19.0), typed, r[2] - f.wid(130.0));
        text(ui, f, Face::Regular, f.len(19.0), r[0] + f.wid(66.0), base, paint(d::TEXT), &fitted);
        // The clear button, only while there is something to clear.
        let cx = r[0] + r[2] - f.wid(40.0);
        let cy = r[1] + r[3] * 0.5;
        let cr = f.len(11.0);
        ui.rounded(cx - cr, cy - cr, cr * 2.0, cr * 2.0, cr, paint_a(d::TEXT, 0.10));
        segment(ui, cx - cr * 0.4, cy - cr * 0.4, cx + cr * 0.4, cy + cr * 0.4, f.len(1.8), paint_a(d::TEXT, 0.75));
        segment(ui, cx - cr * 0.4, cy + cr * 0.4, cx + cr * 0.4, cy - cr * 0.4, f.len(1.8), paint_a(d::TEXT, 0.75));
    }
    hit(hits, r, Act::SearchField);
}

fn home_hero(ui: &mut Ui, f: &Frame, view: &View<'_>, hits: &mut Vec<Hit>) {
    let r = f.rect(d::H2_HERO[0], d::H2_HERO[1], d::H2_HERO[2], d::H2_HERO[3]);
    let rad = f.len(d::H2_R);
    ui.rounded(r[0], r[1], r[2], r[3], rad, paint(d::H2_PANEL));

    // The art: the player's own hero picture, covering the whole block. The crop is anchored 70% down
    // the frame, which is the band the design fixed: at this block's shape the cover scale shows a
    // 1280x247 band of the 1280x720 source, and 0.70 puts the fire inside it and the fox on its
    // bottom edge. The anchor is a constant, so it cannot drift. The scrim runs from 0.82 at the left
    // edge, where the words sit, to nothing on the right.
    let _ = crate::ha_launcher::launcher::pages::paint_card(
        ui, "hero", r[0], r[1], r[2], r[3], 0.5, HERO_BAND_ANCHOR, rad, HERO_SCRIM_LEFT, 0.0,
    );

    // Welcome to / RimeFell, on the plate.
    let tx = r[0] + f.wid(58.0);
    text(ui, f, Face::Regular, f.len(26.0), tx, r[1] + f.len(96.0), paint_a(d::TEXT, 0.85), "Welcome to");
    text(ui, f, Face::SemiBold, f.len(84.0), tx, r[1] + f.len(196.0), paint(d::TEXT), "RimeFell");
    for (i, line) in HERO_SUB.iter().enumerate() {
        text(ui, f, Face::Regular, f.len(22.0), tx, r[1] + f.len(240.0) + i as f32 * f.len(32.0),
            paint_a(d::TEXT, 0.62), line);
    }

    // The hero's own Play button.
    let bw = f.wid(278.0);
    let bh = f.len(75.0);
    // The board puts the button 17 px above the block's floor.
    let by = r[1] + r[3] - f.len(17.0) - bh;
    ui.rounded(tx, by, bw, bh, f.len(14.0), paint(d::H2_VIOLET));
    play_glyph(ui, tx + f.wid(30.0), by + bh * 0.5, f.len(11.0), paint(d::TEXT));
    text(ui, f, Face::Medium, f.len(24.0), tx + f.wid(54.0), by + bh * 0.5 + f.len(8.0),
        paint(d::TEXT), "Play Minecraft");
    hit(hits, [tx, by, bw, bh], Act::Launch);

    // The Online pill and the version chip, inside the hero's top-right corner.
    let pill_w = f.wid(120.0);
    let pill_h = f.len(38.0);
    let pill_x = r[0] + r[2] - f.wid(58.0) - pill_w;
    let pill_y = r[1] + f.len(24.0);
    ui.rounded(pill_x, pill_y, pill_w, pill_h, pill_h * 0.5, paint_a(d::TEXT, 0.06));
    let dot = f.len(5.0);
    ui.rounded(pill_x + f.wid(18.0), pill_y + pill_h * 0.5 - dot, dot * 2.0, dot * 2.0, dot, paint(d::H2_GREEN));
    text(ui, f, Face::Regular, f.len(16.0), pill_x + f.wid(34.0), pill_y + pill_h * 0.5 + f.len(6.0),
        paint_a(d::TEXT, 0.8), "Online");

    let chip_w = f.wid(140.0);
    let chip_x = pill_x - f.wid(14.0) - chip_w;
    ui.rounded(chip_x, pill_y, chip_w, pill_h, pill_h * 0.5, paint_a(d::TEXT, 0.06));
    let version = latest_version().unwrap_or_else(|| "—".to_string());
    text(ui, f, Face::Medium, f.len(16.0), chip_x + f.wid(20.0), pill_y + pill_h * 0.5 + f.len(6.0),
        paint_a(d::TEXT, 0.85), &version);
    chevron_down(ui, f, chip_x + chip_w - f.wid(30.0), pill_y + pill_h * 0.5 - f.len(7.0), paint_a(d::TEXT, 0.6));
    let _ = view;
}

thread_local! {
    /// Which chip on the home screen has its list open, if any.
    static OPEN_CHIP: std::cell::Cell<Option<usize>> = const { std::cell::Cell::new(None) };
}

/// Opens a chip's list, or closes it when it is already the open one.
pub fn toggle_chip(index: usize) {
    OPEN_CHIP.with(|c| c.set(if c.get() == Some(index) { None } else { Some(index) }));
}

/// Closes whatever list is open.
pub fn close_chip() {
    OPEN_CHIP.with(|c| c.set(None));
}

fn open_chip() -> Option<usize> {
    OPEN_CHIP.with(|c| c.get())
}

fn home_chips(ui: &mut Ui, f: &Frame, hits: &mut Vec<Hit>) {
    let (inst_name, _note, _mods) = {
        let (instances, mods) = lists();
        match instances.first() {
            Some(row) => (row.name.clone(), row.note.clone(), mods.len()),
            None => (String::new(), String::new(), mods.len()),
        }
    };
    let profile = if inst_name.is_empty() {
        "No profile".to_string()
    } else {
        inst_name.clone()
    };
    let version = latest_version().unwrap_or_else(|| "—".to_string());
    // The RAM figure the board shows has no source in the launcher: nothing here allocates memory, so
    // the chip says so instead of printing a number that is not true.
    let has_profile = !inst_name.is_empty();
    let profiles: Vec<String> = {
        let (instances, _) = lists();
        instances.iter().map(|r| r.name.clone()).collect()
    };
    let chips: [(&str, String); 3] = [
        ("Latest Version", version.clone()),
        ("Current Profile", profile),
        ("Allocated RAM", "Not set".to_string()),
    ];
    for (i, (label, value)) in chips.iter().enumerate() {
        let x = d::H2_CHIP_W.mul_add(i as f32, d::H2_CHIP_GAP.mul_add(i as f32, 174.0));
        let r = f.rect(x, d::H2_CHIP_Y, d::H2_CHIP_W, d::H2_CHIP_H);
        let rad = f.len(18.0);
        ui.rounded(r[0], r[1], r[2], r[3], rad, paint(d::H2_PANEL));
        ui.border(r[0], r[1], r[2], r[3], rad, paint_a(d::TEXT, 0.05));
        // The chip's mark.
        let mark = f.len(46.0);
        let mx = r[0] + f.wid(30.0);
        let my = r[1] + (r[3] - mark) * 0.5;
        ui.rounded(mx, my, mark, mark, f.len(12.0), paint_a(d::H2_VIOLET, 0.22));
        chip_mark(ui, f, i, mx + mark * 0.5, my + mark * 0.5, f.len(11.0), paint(d::TEXT));
        let lx = mx + mark + f.wid(18.0);
        text(ui, f, Face::Regular, f.len(15.0), lx, r[1] + f.len(40.0), paint_a(d::TEXT, 0.5), label);
        let value_fit = ui.fit_text(Face::SemiBold, f.len(24.0), value, r[2] - (lx - r[0]) - f.wid(70.0));
        text(ui, f, Face::SemiBold, f.len(24.0), lx, r[1] + f.len(78.0), paint(d::TEXT), &value_fit);
        chevron_down(ui, f, r[0] + r[2] - f.wid(46.0), r[1] + r[3] * 0.5 - f.len(7.0), paint_a(d::TEXT, 0.55));
        hit(hits, r, Act::Chip(i));
    }
    // The wide Play button that closes the row. With no profile there is nothing to start, so it
    // draws its disabled face and takes no tap: a button that cannot act does not invite one.
    let px = 174.0 + 3.0 * (d::H2_CHIP_W + d::H2_CHIP_GAP);
    let r = f.rect(px, d::H2_CHIP_Y, d::H2_PLAY_W, d::H2_CHIP_H);
    let label = "Play";
    let lw = ui.measure(Face::SemiBold, f.len(26.0), label);
    let group = lw + f.wid(26.0);
    let (face, ink) = if has_profile {
        (paint(d::H2_VIOLET), paint(d::TEXT))
    } else {
        (paint_a(d::TEXT, 0.06), paint_a(d::TEXT, 0.35))
    };
    ui.rounded(r[0], r[1], r[2], r[3], f.len(18.0), face);
    if !has_profile {
        ui.border(r[0], r[1], r[2], r[3], f.len(18.0), paint_a(d::TEXT, 0.08));
    }
    play_glyph(ui, r[0] + (r[2] - group) * 0.5 + f.wid(4.0), r[1] + r[3] * 0.5, f.len(11.0), ink);
    text(ui, f, Face::SemiBold, f.len(26.0), r[0] + (r[2] - group) * 0.5 + f.wid(26.0),
        r[1] + r[3] * 0.5 + f.len(9.0), ink, label);
    if has_profile {
        hit(hits, r, Act::Launch);
    }

    // The open chip's list, under its own chip, carrying only what the launcher really has.
    if let Some(open) = open_chip() {
        let x = d::H2_CHIP_W.mul_add(open as f32, d::H2_CHIP_GAP.mul_add(open as f32, 174.0));
        let items: Vec<String> = match open {
            0 => vec![version.clone()],
            1 => profiles.clone(),
            _ => vec!["Not set".to_string()],
        };
        let row_h = f.len(46.0);
        let pad = f.len(12.0);
        let list_h = row_h * items.len() as f32 + pad * 2.0;
        let lr = f.rect(x, d::H2_CHIP_Y + d::H2_CHIP_H + 10.0, d::H2_CHIP_W, 0.0);
        let top = lr[1];
        ui.rounded(lr[0], top, lr[2], list_h, f.len(14.0), paint(d::H2_PANEL));
        ui.border(lr[0], top, lr[2], list_h, f.len(14.0), paint_a(d::TEXT, 0.10));
        for (i, item) in items.iter().enumerate() {
            let y = top + pad + i as f32 * row_h;
            if i == 0 {
                ui.rounded(lr[0] + f.wid(8.0), y, lr[2] - f.wid(16.0), row_h - f.len(4.0), f.len(10.0),
                    paint(d::H2_VIOLET_DIM));
            }
            let fitted = ui.fit_text(Face::Regular, f.len(17.0), item, lr[2] - f.wid(40.0));
            text(ui, f, Face::Regular, f.len(17.0), lr[0] + f.wid(22.0), y + f.len(29.0),
                if i == 0 { paint(d::TEXT) } else { paint_a(d::TEXT, 0.7) }, &fitted);
            hit(hits, [lr[0] + f.wid(8.0), y, lr[2] - f.wid(16.0), row_h - f.len(4.0)], Act::Chip(open));
        }
    }
}

fn home_news(ui: &mut Ui, f: &Frame, hits: &mut Vec<Hit>) {
    let r = f.rect(174.0, d::H2_PANEL_Y, d::H2_NEWS_W, d::H2_PANEL_H);
    let rad = f.len(d::H2_R);
    ui.rounded(r[0], r[1], r[2], r[3], rad, paint(d::H2_PANEL));
    ui.border(r[0], r[1], r[2], r[3], rad, paint_a(d::TEXT, 0.05));

    let head_base = r[1] + f.len(42.0);
    text(ui, f, Face::SemiBold, f.len(19.0), r[0] + f.wid(30.0), head_base, paint(d::TEXT), "Latest News");
    let all = "View All";
    let aw = ui.measure(Face::Regular, f.len(16.0), all);
    let ax = r[0] + r[2] - f.wid(30.0) - aw;
    text(ui, f, Face::Regular, f.len(16.0), ax, head_base, paint_a(d::H2_VIOLET, 1.0), all);
    chevron_right(ui, f, ax + aw + f.wid(8.0), head_base - f.len(9.0), paint(d::H2_VIOLET));
    hit(hits, [ax - f.wid(10.0), head_base - f.len(22.0), aw + f.wid(34.0), f.len(34.0)], Act::NewsAll);

    // The newest real item: its picture if the feed has one, its headline, its summary and its date.
    let items = news_items();
    let body_top = r[1] + f.len(66.0);
    let thumb_w = f.wid(452.0);
    let thumb_h = r[3] - f.len(66.0) - f.len(24.0);
    let _ = crate::ha_launcher::launcher::pages::paint_card(
        ui, "bg-blur", r[0] + f.wid(30.0), body_top, thumb_w, thumb_h, 0.5, 0.5, f.len(14.0), 0.35, 0.35,
    );
    let tx = r[0] + f.wid(30.0) + thumb_w + f.wid(30.0);
    let tw = (r[0] + r[2] - f.wid(30.0) - tx).max(f.wid(120.0));
    match items.first() {
        Some((title, summary)) => {
            let fitted = ui.fit_text(Face::SemiBold, f.len(26.0), title, tw);
            text(ui, f, Face::SemiBold, f.len(26.0), tx, body_top + f.len(36.0), paint(d::TEXT), &fitted);
            let mut y = body_top + f.len(76.0);
            for line in wrap_lines(ui, Face::Regular, f.len(17.0), summary, tw).iter().take(4) {
                text(ui, f, Face::Regular, f.len(17.0), tx, y, paint_a(d::TEXT, 0.6), line);
                y += f.len(26.0);
            }
            hit(hits, r, Act::News(0));
        }
        None => {
            text(ui, f, Face::Regular, f.len(19.0), tx, body_top + f.len(36.0),
                paint_a(d::TEXT, 0.5), "No news yet.");
        }
    }
}

fn home_profiles(ui: &mut Ui, f: &Frame, hits: &mut Vec<Hit>) {
    let x = 174.0 + d::H2_NEWS_W + d::H2_CHIP_GAP;
    let r = f.rect(x, d::H2_PANEL_Y, d::H2_PROFILES_W, d::H2_PANEL_H);
    let rad = f.len(d::H2_R);
    ui.rounded(r[0], r[1], r[2], r[3], rad, paint(d::H2_PANEL));
    ui.border(r[0], r[1], r[2], r[3], rad, paint_a(d::TEXT, 0.05));
    text(ui, f, Face::SemiBold, f.len(19.0), r[0] + f.wid(30.0), r[1] + f.len(42.0),
        paint(d::TEXT), "Popular Profiles");

    // The profiles the launcher really has, in the order it lists them. Nothing is invented: with no
    // profiles the panel says so.
    let (instances, _mods) = lists();
    if instances.is_empty() {
        text(ui, f, Face::Regular, f.len(18.0), r[0] + f.wid(30.0), r[1] + f.len(96.0),
            paint_a(d::TEXT, 0.5), "No profiles yet.");
        return;
    }
    let row_h = f.len(74.0);
    for (i, row) in instances.iter().take(3).enumerate() {
        let cy = r[1] + f.len(84.0) + i as f32 * row_h;
        let mark = f.len(38.0);
        ui.rounded(r[0] + f.wid(30.0), cy, mark, mark, f.len(10.0), paint_a(d::TEXT, 0.07));
        chip_mark(ui, f, 3, r[0] + f.wid(30.0) + mark * 0.5, cy + mark * 0.5, f.len(9.0), paint_a(d::TEXT, 0.8));
        let nx = r[0] + f.wid(30.0) + mark + f.wid(16.0);
        let pill_w = f.wid(86.0);
        let avail = (r[0] + r[2] - f.wid(30.0) - pill_w - f.wid(16.0) - nx).max(f.wid(60.0));
        let name = ui.fit_text(Face::Medium, f.len(19.0), &row.name, avail);
        text(ui, f, Face::Medium, f.len(19.0), nx, cy + f.len(20.0), paint(d::TEXT), &name);
        let note = ui.fit_text(Face::Regular, f.len(14.0), &row.note, avail);
        text(ui, f, Face::Regular, f.len(14.0), nx, cy + f.len(42.0), paint_a(d::TEXT, 0.5), &note);

        let ph = f.len(34.0);
        let px = r[0] + r[2] - f.wid(30.0) - pill_w;
        let py = cy + (mark - ph) * 0.5;
        ui.rounded(px, py, pill_w, ph, f.len(10.0), paint(d::H2_VIOLET));
        play_glyph(ui, px + f.wid(16.0), py + ph * 0.5, f.len(7.0), paint(d::TEXT));
        text(ui, f, Face::Medium, f.len(14.0), px + f.wid(30.0), py + ph * 0.5 + f.len(5.0),
            paint(d::TEXT), "Play");
        hit(hits, [px, py, pill_w, ph], Act::ProfilePlay(i));
    }
}

/// The small mark inside a chip or a profile row, drawn as shapes rather than borrowed from the
/// game's icon set: a version cube, a profile, a memory chip and a stack, one per index.
fn chip_mark(ui: &mut Ui, f: &Frame, kind: usize, cx: f32, cy: f32, s: f32, color: u32) {
    match kind {
        0 => {
            // A cube: two chevrons and a diamond waist.
            segment(ui, cx - s, cy - s * 0.35, cx, cy - s, f.len(1.8), color);
            segment(ui, cx, cy - s, cx + s, cy - s * 0.35, f.len(1.8), color);
            segment(ui, cx - s, cy + s * 0.35, cx, cy + s, f.len(1.8), color);
            segment(ui, cx, cy + s, cx + s, cy + s * 0.35, f.len(1.8), color);
            segment(ui, cx - s, cy - s * 0.35, cx - s, cy + s * 0.35, f.len(1.8), color);
            segment(ui, cx + s, cy - s * 0.35, cx + s, cy + s * 0.35, f.len(1.8), color);
        }
        1 => {
            let r = s * 0.45;
            ui.border(cx - r, cy - r, r * 2.0, r * 2.0, r, color);
            ui.fill(cx - s, cy + s * 0.55, s * 2.0, f.len(2.0), color);
        }
        2 => {
            ui.border(cx - s, cy - s * 0.7, s * 2.0, s * 1.4, f.len(2.0), color);
            for i in 0..3 {
                let px = cx - s * 0.5 + i as f32 * s * 0.5;
                ui.fill(px, cy - s * 1.0, f.len(2.0), s * 0.3, color);
                ui.fill(px, cy + s * 0.7, f.len(2.0), s * 0.3, color);
            }
        }
        _ => {
            for i in 0..3 {
                let y = cy - s * 0.6 + i as f32 * s * 0.6;
                ui.rounded(cx - s, y, s * 2.0, s * 0.34, s * 0.17, color);
            }
        }
    }
    let _ = f;
}

/// The search field's magnifier.
fn magnifier(ui: &mut Ui, f: &Frame, cx: f32, cy: f32, s: f32, color: u32) {
    let r = s * 0.62;
    let steps = 14;
    let mut prev = (cx + r, cy - r * 0.2);
    for i in 1..=steps {
        let a = (i as f32 / steps as f32) * std::f32::consts::TAU;
        let next = (cx + r * a.cos(), cy - r * 0.2 + r * a.sin());
        segment(ui, prev.0, prev.1, next.0, next.1, f.len(1.8), color);
        prev = next;
    }
    segment(ui, cx + r * 0.72, cy + r * 0.52, cx + s, cy + s, f.len(1.8), color);
}

fn hero(ui: &mut Ui, f: &Frame, view: &View<'_>, hits: &mut Vec<Hit>) {
    hero_sized(ui, f, view, hits, d::HERO_H);
}

/// The hero with the news shelf's height added, for the page with no news to show.
fn hero_tall(ui: &mut Ui, f: &Frame, view: &View<'_>, hits: &mut Vec<Hit>) {
    hero_sized(ui, f, view, hits, d::DESIGN_H - d::HERO_Y - 40.0);
}

fn hero_sized(ui: &mut Ui, f: &Frame, view: &View<'_>, hits: &mut Vec<Hit>, hero_h: f32) {
    let r = f.rect(d::HERO_X, d::HERO_Y, d::HERO_W, hero_h);
    glass(ui, r, f.len(d::HERO_R), d::PANEL_TINT);
    // The glow sits on the plate, not under it: drawn before the glass it was covered by the
    // tint and the banner read near-black.
    glow(ui, f);
    ui.border(r[0], r[1], r[2], r[3], f.len(d::HERO_R), paint_a(d::TEXT, d::HAIRLINE));

    // RIMEFELL <hexagon> CLIENT, fitted to the design's 613-px title box.
    let a = "RIMEFELL";
    let b = "CLIENT";
    // Type is on the vertical scale and the box on the horizontal one, so at an aspect ratio away
    // from 20:9 the wordmark would overflow: shrink the type until the group fits the box with its
    // minimum gaps, rather than letting the gaps clamp and push CLIENT out past the hexagon.
    let box_w = f.wid(1000.0);
    let min_gap = f.wid(10.0);
    let mut title_size = f.len(d::T_TITLE * TYPE_BOOST);
    let mut hex = title_size * HEX_RATIO;
    let mut wa = ui.measure(Face::SemiBold, title_size, a);
    let mut wb = ui.measure(Face::SemiBold, title_size, b);
    while wa + wb + hex + min_gap * 2.0 > box_w && title_size > f.len(24.0) {
        title_size -= f.len(1.0).max(0.5);
        hex = title_size * HEX_RATIO;
        wa = ui.measure(Face::SemiBold, title_size, a);
        wb = ui.measure(Face::SemiBold, title_size, b);
    }
    let gap = ((box_w - wa - wb - hex) / 2.0).max(min_gap);
    let base = f.y(360.0);
    let tx = f.x(240.0);
    text(ui, f, Face::SemiBold, title_size, tx, base, paint(d::TEXT), a);
    // `hexagon` is centre-anchored, so hand it the middle of the slot the gap maths reserved, and
    // sit it on the cap's midline rather than a fixed offset.
    hexagon(ui, f, tx + wa + gap + hex * 0.5, base - title_size * 0.36, hex, paint(d::ACCENT));
    text(ui, f, Face::SemiBold, title_size, tx + wa + gap + hex + gap, base, paint(d::TEXT), b);

    // The launch pill.
    let pill = f.rect(240.0, 400.0, 340.0, 86.0);
    ui.rounded(pill[0], pill[1], pill[2], pill[3], pill[3] / 2.0, paint_a(d::ACCENT, d::ACCENT_WASH));
    ui.border(pill[0], pill[1], pill[2], pill[3], pill[3] / 2.0, paint(d::ACCENT));
    let tri = f.len(11.0);
    let tx0 = pill[0] + f.wid(28.0);
    let ty0 = pill[1] + pill[3] / 2.0;
    play_glyph(ui, tx0, ty0, tri, paint(d::ACCENT));
    // What the pill can honestly promise. The client prepares the game on its own setup screen, not
    // here, so there is no percentage to show: a number would be invented. STARTING covers the
    // moment between the tap and the handover to the game, and while that can still be taken back
    // the pill offers a Cancel that really cancels.
    let launch = launch_view();
    let (label, cancelable) = match launch {
        LaunchView::Ready => ("LAUNCH GAME", false),
        LaunchView::SetupRequired => ("SET UP REQUIRED", false),
        LaunchView::Starting { cancelable } => ("STARTING…", cancelable),
    };
    text(ui, f, Face::Medium, f.len(d::T_PILL * TYPE_BOOST), tx0 + f.wid(26.0), ty0 + f.len(9.0), paint(d::ACCENT), label);
    hit(hits, pill, Act::Launch);
    if cancelable {
        let cw = f.wid(120.0);
        let ch = f.len(46.0);
        let cx0 = pill[0] + pill[2] + f.wid(12.0);
        let cy0 = pill[1] + (pill[3] - ch) / 2.0;
        ui.border(cx0, cy0, cw, ch, ch / 2.0, paint_a(d::TEXT, d::TEXT_DIM));
        let lw = ui.measure(Face::Medium, f.len(d::T_SMALL * TYPE_BOOST), "CANCEL");
        text(ui, f, Face::Medium, f.len(d::T_SMALL * TYPE_BOOST), cx0 + (cw - lw) / 2.0, cy0 + ch / 2.0 + f.len(6.0),
            paint_a(d::TEXT, d::TEXT_DIM), "CANCEL");
        hit(hits, [cx0, cy0, cw, ch], Act::CancelLaunch);
    }

    text(ui, f, Face::Regular, f.len(d::T_BODY * TYPE_BOOST), f.x(240.0), f.y(540.0),
        paint_a(d::TEXT, d::TEXT_DIM), "1.21.9  ·  Fabric 0.17.2  ·  4 GB allocated");

    // The round next button, bottom right of the banner.
    let cx = r[0] + r[2] - f.wid(49.0);
    let cy = r[1] + r[3] - f.len(47.0);
    let rad = f.len(27.0);
    ui.rounded(cx - rad, cy - rad, rad * 2.0, rad * 2.0, rad, rgb(0xF7F9FC));
    chevron_right(ui, f, cx - f.len(4.0), cy - f.len(8.0), rgb(0x0B0F16));
    hit(hits, [cx - rad, cy - rad, rad * 2.0, rad * 2.0], Act::HeroNext);
}

// ---- The home page's profile card -------------------------------------------
//
// The right-hand panel on home is the player: their own head, their name, the instance that is
// loaded, the banner, and the way into the profile. The servers the panel used to list live on the
// Servers page, which the rail still opens.

/// The banner's art and its one line of text. They are kept apart from the layout on purpose: the
/// art is still being reworked, and swapping either one is an edit here and nothing else.
const BANNER_PICTURE: &'static str = "card";
const BANNER_LINE: &str = "Where you left off";

fn profile_card(ui: &mut Ui, f: &Frame, view: &View<'_>, hits: &mut Vec<Hit>) {
    use crate::ha_launcher::client::ui_theme::{active_theme, color};
    use crate::ha_launcher::skin_head::AvatarHead as _;
    let theme = active_theme();

    let r = f.rect(d::PANEL_X, d::PANEL_Y, d::PANEL_W, d::PANEL_H);
    glass(ui, r, f.len(d::PANEL_R), d::PANEL_TINT);
    ui.border(r[0], r[1], r[2], r[3], f.len(d::PANEL_R), paint_a(d::TEXT, d::HAIRLINE));

    let pad = 26.0;
    let x0 = f.x(d::PANEL_X + pad);
    let w = f.wid(d::PANEL_W - pad * 2.0);
    let top = f.y(d::PANEL_Y + pad);
    let bottom = f.y(d::PANEL_Y + d::PANEL_H - pad);

    // Who is playing. With no name there is no skin lookup and the drawn Steve head is what shows,
    // which is the head the game itself gives them: never a placeholder tile.
    let player = view.account.trim();
    let player = if player.is_empty() { "Player" } else { player };

    // The head, in a double inset frame: the plate, a hairline of the theme's accent, then the skin.
    let head = f.wid(126.0);
    let plate = color::with_alpha(theme.surface_bright, 0.85);
    ui.rounded(x0, top, head, head, f.len(30.0), plate);
    ui.border(x0, top, head, head, f.len(30.0), color::with_alpha(theme.border, 0.9));
    let in1 = f.len(5.0);
    ui.rounded(x0 + in1, top + in1, head - in1 * 2.0, head - in1 * 2.0, f.len(25.0),
        color::with_alpha(theme.accent, 0.16));
    ui.border(x0 + in1, top + in1, head - in1 * 2.0, head - in1 * 2.0, f.len(25.0),
        color::with_alpha(theme.accent, 0.55));
    let in2 = f.len(9.0);
    ui.avatar_head_2d(x0 + in2, top + in2, head - in2 * 2.0, player);

    // The name, with the accent badge beside it.
    let name_size = f.len(30.0);
    let name_base = top + head + f.len(40.0);
    let nw = text(ui, f, Face::SemiBold, name_size, x0, name_base, theme.text_primary, player);
    let br = f.len(8.5);
    let bx = x0 + nw + f.wid(10.0) + br;
    let by = name_base - name_size * 0.34;
    ui.rounded(bx - br, by - br, br * 2.0, br * 2.0, br, color::with_alpha(theme.accent, 0.22));
    let tick = theme.accent;
    segment(ui, bx - br * 0.45, by, bx - br * 0.1, by + br * 0.38, f.len(1.6), tick);
    segment(ui, bx - br * 0.1, by + br * 0.38, bx + br * 0.5, by - br * 0.42, f.len(1.6), tick);

    // What the loaded instance is, and what the launcher really has for it. The loader and version
    // line the design asks for has no source in the launcher yet, so the instance's own note takes
    // its place rather than a made-up version.
    let (inst_name, inst_note, mod_count) = {
        let (instances, mods) = lists();
        match instances.first() {
            Some(row) => (row.name.clone(), row.note.clone(), mods.len()),
            None => ("No instance".to_string(), "Nothing installed yet".to_string(), mods.len()),
        }
    };
    let meta_base = name_base + f.len(26.0);
    text(ui, f, Face::Regular, f.len(16.0), x0, meta_base, paint_a(d::TEXT, d::TEXT_DIM), &inst_note);

    // The two social tiles, glyph only.
    let tile = f.wid(38.0);
    let ty = meta_base + f.len(14.0);
    for i in 0..2 {
        let tx = x0 + i as f32 * (tile + f.wid(10.0));
        ui.rounded(tx, ty, tile, tile, f.len(12.0), paint_a(d::TEXT, d::TILE_FILL));
        ui.border(tx, ty, tile, tile, f.len(12.0), paint_a(d::TEXT, d::TILE_LINE));
        let cx = tx + tile * 0.5;
        let cy = ty + tile * 0.5;
        if i == 0 {
            youtube_glyph(ui, f, cx, cy, f.len(9.0), paint(d::TEXT));
        } else {
            instagram_glyph(ui, f, cx, cy, f.len(9.0), paint(d::TEXT));
        }
        hit(hits, [tx, ty, tile, tile], Act::Social(i));
    }

    // The bottom block is anchored to the panel's floor and the banner takes the height that is
    // left between it and the tiles, so a shorter panel draws a shorter banner instead of letting
    // the PROFILE row fall off the plate.
    let btn_h = f.len(44.0);
    let btn_y = bottom - btn_h;
    let status_base = btn_y - f.len(14.0);
    let play_h = f.len(58.0);
    let play_y = status_base - f.len(24.0) - play_h;
    let rule_y = play_y - f.len(16.0);
    let banner_top = ty + tile + f.len(16.0);
    let banner_h = (rule_y - f.len(14.0) - banner_top).max(f.len(40.0));

    // The banner: the shipped card picture cropped to the strip, with a scrim baked from its left
    // edge so the line of type reads, and the theme's accent down its left edge.
    let banner = [x0, banner_top, w, banner_h];
    let _ = crate::ha_launcher::launcher::pages::paint_card(
        ui, BANNER_PICTURE, banner[0], banner[1], banner[2], banner[3],
        0.5, 0.42, f.len(10.0), 0.88, 0.06,
    );
    ui.fill(banner[0], banner[1] + f.len(6.0), f.len(3.0), (banner[3] - f.len(12.0)).max(1.0), theme.accent);
    let line_size = f.len(19.0);
    let line = ui.fit_text(Face::SemiBold, line_size, BANNER_LINE, w - f.wid(30.0));
    text(ui, f, Face::SemiBold, line_size, banner[0] + f.wid(16.0),
        banner[1] + banner[3] - f.len(16.0), paint(d::TEXT), &line);
    hit(hits, banner, Act::Banner);

    // The hairline between the banner and the loaded instance.
    ui.fill(x0, rule_y, w, f.rule(), paint_a(d::TEXT, 0.10));

    // The loaded instance: its own picture as the thumbnail, its name, what state it is in, and the
    // Play pill.
    let thumb = play_h;
    let _ = crate::ha_launcher::launcher::pages::paint_card(
        ui, BANNER_PICTURE, x0, play_y, thumb, thumb, 0.32, 0.32, f.len(10.0), 0.35, 0.35,
    );
    let pill_w = f.wid(92.0);
    let pill_h = f.len(34.0);
    let pill_x = x0 + w - pill_w;
    let pill_y = play_y + (play_h - pill_h) * 0.5;
    let name_x = x0 + thumb + f.wid(12.0);
    let name_avail = (pill_x - name_x - f.wid(10.0)).max(f.wid(40.0));
    let inst_fit = ui.fit_text(Face::Medium, f.len(18.0), &inst_name, name_avail);
    text(ui, f, Face::Medium, f.len(18.0), name_x, play_y + f.len(24.0), theme.text_primary, &inst_fit);
    let (tag, tag_ink) = match launch_view() {
        LaunchView::Ready => ("LOADED", theme.accent),
        LaunchView::SetupRequired => ("SETUP", paint_a(d::TEXT, d::TEXT_FAINT)),
        LaunchView::Starting { .. } => ("STARTING", theme.accent),
    };
    text(ui, f, Face::Medium, f.len(11.0), name_x, play_y + f.len(42.0), tag_ink, tag);

    ui.rounded(pill_x, pill_y, pill_w, pill_h, pill_h * 0.5, color::with_alpha(theme.accent, 0.16));
    ui.border(pill_x, pill_y, pill_w, pill_h, pill_h * 0.5, theme.accent);
    play_glyph(ui, pill_x + f.wid(14.0), pill_y + pill_h * 0.5, f.len(7.0), theme.accent);
    text(ui, f, Face::Medium, f.len(13.0), pill_x + f.wid(26.0), pill_y + pill_h * 0.5 + f.len(5.0),
        theme.accent, "PLAY");
    hit(hits, [pill_x, pill_y, pill_w, pill_h], Act::PanelPlay);

    // The state row: what the launcher knows, and the count it really has.
    let status = match launch_view() {
        LaunchView::Ready => "Ready to launch",
        LaunchView::SetupRequired => "Setup needed",
        LaunchView::Starting { .. } => "Starting…",
    };
    let dot = f.len(3.5);
    ui.rounded(x0, status_base - dot * 1.6, dot * 2.0, dot * 2.0, dot, theme.accent);
    text(ui, f, Face::Regular, f.len(14.0), x0 + dot * 2.0 + f.wid(8.0), status_base,
        paint_a(d::TEXT, d::TEXT_DIM), status);
    let count = format!("{} MODS", mod_count);
    let cw = ui.measure(Face::Medium, f.len(11.0), &count);
    text(ui, f, Face::Medium, f.len(11.0), x0 + w - cw, status_base,
        paint_a(d::TEXT, d::TEXT_FAINT), &count);

    // The way into the profile.
    ui.rounded(x0, btn_y, w, btn_h, f.len(12.0), color::with_alpha(theme.accent, 0.22));
    ui.border(x0, btn_y, w, btn_h, f.len(12.0), theme.accent);
    let label = "PROFILE";
    let lw = ui.measure(Face::SemiBold, f.len(14.0), label);
    text(ui, f, Face::SemiBold, f.len(14.0), x0 + (w - lw) * 0.5, btn_y + btn_h * 0.5 + f.len(5.0),
        theme.accent, label);
    chevron_right(ui, f, x0 + w - f.wid(20.0), btn_y + btn_h * 0.5 - f.len(8.0), theme.accent);
    hit(hits, [x0, btn_y, w, btn_h], Act::ProfileOpen);
}

/// The YouTube mark: a rounded plate with a play triangle in it, glyph only, no lettering.
fn youtube_glyph(ui: &mut Ui, f: &Frame, cx: f32, cy: f32, s: f32, color: u32) {
    let w = s * 1.5;
    let h = s;
    ui.border(cx - w * 0.5, cy - h * 0.5, w, h, h * 0.34, color);
    play_glyph(ui, cx - s * 0.26, cy, s * 0.34, color);
    let _ = f;
}

/// The Instagram mark: the rounded square, the lens and the flash, glyph only.
fn instagram_glyph(ui: &mut Ui, f: &Frame, cx: f32, cy: f32, s: f32, color: u32) {
    let side = s * 1.6;
    let x = cx - side * 0.5;
    let y = cy - side * 0.5;
    ui.border(x, y, side, side, s * 0.44, color);
    // The lens is a ring: a plate of the tile's own colour would need the tile under it, so the
    // lens is drawn as four short segments of a circle instead.
    let lens = s * 0.42;
    let steps = 12;
    let mut prev = (cx + lens, cy);
    for i in 1..=steps {
        let a = (i as f32 / steps as f32) * std::f32::consts::TAU;
        let next = (cx + lens * a.cos(), cy + lens * a.sin());
        segment(ui, prev.0, prev.1, next.0, next.1, f.len(1.4), color);
        prev = next;
    }
    let dot = s * 0.09;
    ui.rounded(x + side - s * 0.42, y + s * 0.24, dot * 2.0, dot * 2.0, dot, color);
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

    let head = f.y(d::PANEL_Y + 78.0);
    let size = f.len(d::T_HEAD * TYPE_BOOST);
    let w0 = text(ui, f, Face::Medium, size, f.x(d::PANEL_X + 30.0), head, paint(d::TEXT), "Servers");
    text(ui, f, Face::Regular, f.len(d::T_SMALL * TYPE_BOOST), f.x(d::PANEL_X + 30.0) + w0 + f.wid(8.0), head,
        paint(d::CONNECT), &format!("(India · {})", view.servers.len()));
    let link = "All servers";
    let lw = ui.measure(Face::Regular, f.len(d::T_SMALL * TYPE_BOOST), link);
    let lx = f.x(d::RIGHT) - f.wid(30.0) - lw;
    text(ui, f, Face::Regular, f.len(d::T_SMALL * TYPE_BOOST), lx, head, paint_a(d::TEXT, d::TEXT_DIM), link);
    let link_h = f.len(d::T_SMALL * TYPE_BOOST);
    hit(hits, [lx, head - link_h, lw, link_h * 1.35], Act::ServersAll);

    // Rows, clipped to the panel: the list can be longer than the plate.
    let clip = f.rect(d::PANEL_X + 1.0, d::PANEL_Y + 120.0, d::PANEL_W - 2.0, d::PANEL_H - 130.0);
    ui.set_clip(Some(clip));
    for (i, row) in view.servers.iter().take(6).enumerate() {
        let cy = f.y(d::PANEL_Y + 120.0 + 40.0) + i as f32 * f.len(76.0);
        let icon = f.len(26.0);
        server_icon(ui, row.logo, f.x(d::PANEL_X + 44.0), cy - f.len(2.0), icon);
        let ink = if row.up { paint(d::TEXT) } else { paint_a(d::TEXT, d::TEXT_DIM) };
        text(ui, f, Face::Medium, f.len(d::T_SMALL * TYPE_BOOST), f.x(d::PANEL_X + 96.0), cy + f.len(2.0), ink, &row.name);
        text(ui, f, Face::Regular, f.len(d::T_TINY * TYPE_BOOST), f.x(d::PANEL_X + 96.0), cy + f.len(28.0),
            paint_a(d::TEXT, d::TEXT_FAINT), &row.ip);
        let count = row.count();
        let cw = ui.measure(Face::Regular, f.len(d::T_TINY * TYPE_BOOST), &count);
        text(ui, f, Face::Regular, f.len(d::T_TINY * TYPE_BOOST), f.x(d::PANEL_X + 470.0) - cw, cy + f.len(10.0),
            paint_a(d::TEXT, d::TEXT_DIM), &count);

        // Connect copies the server's address to the clipboard, so he can paste it into Minecraft.
        // The launcher cannot join a server itself; copying the address is what the button can
        // honestly do, and it is useful.
        let pw = f.wid(150.0);
        let ph = f.len(60.0);
        let px = f.x(d::RIGHT) - f.wid(30.0) - pw;
        let py = cy - ph / 2.0;
        ui.border(px, py, pw, ph, f.len(9.0), paint(d::CONNECT));
        let label = "Connect";
        let lw2 = ui.measure(Face::Medium, f.len(d::T_TINY * TYPE_BOOST), label);
        text(ui, f, Face::Medium, f.len(d::T_TINY * TYPE_BOOST), px + (pw - lw2) / 2.0, py + ph / 2.0 + f.len(5.0),
            paint(d::CONNECT), label);
        // The panel's rows are 54 design px apart, so the tap floor is the pitch: any taller and
        // the row below would take the tap.
        hit_capped(hits, [px, py, pw, ph], Act::Connect(i), MIN_TAP_DP, f.len(76.0));
    }
    ui.set_clip(None);
}

fn news(ui: &mut Ui, f: &Frame, view: &View<'_>, hits: &mut Vec<Hit>) {
    let base = f.y(d::NEWS_BASELINE);
    let size = f.len(d::T_HEAD * TYPE_BOOST);
    let w0 = text(ui, f, Face::Medium, size, f.x(d::LEFT), base, paint(d::TEXT), "Latest News");
    if let Some(unread) = view.unread {
        text(ui, f, Face::Regular, f.len(d::T_SMALL * TYPE_BOOST), f.x(d::LEFT) + w0 + f.len(10.0), base,
            paint_a(d::TEXT, d::TEXT_FAINT), &format!("({unread} unread)"));
    }

    let link = "Explore the launcher";
    let lw = ui.measure(Face::Regular, f.len(d::T_SMALL * TYPE_BOOST), link);
    let lx = f.x(d::RIGHT) - f.wid(18.0) - lw;
    text(ui, f, Face::Regular, f.len(d::T_SMALL * TYPE_BOOST), lx, base, paint_a(d::TEXT, d::TEXT_DIM), link);
    chevron_right(ui, f, f.x(d::RIGHT) - f.wid(12.0), base - f.len(8.0), paint_a(d::TEXT, d::TEXT_DIM));
    let link_h = f.len(d::T_SMALL * TYPE_BOOST);
    hit(hits, [lx, base - link_h, lw + f.wid(20.0), link_h * 1.35], Act::NewsAll);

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
        // One vertical gradient, inset by the radius at top and bottom so it cannot paint over the
        // plate's rounded corners: stacked bands left three seams and a corner bite on each side.
        let inner = f.rect(x, y + d::CARD_R, d::CARD_W, d::CARD_H - d::CARD_R * 2.0);
        ui.fill_gradient(
            inner[0],
            inner[1],
            inner[2],
            inner[3],
            crate::ha_launcher::client::ui_theme::GradientDirection::Vertical,
            paint(d::CARD_TOP),
            paint(d::CARD_BOTTOM),
            None,
            24,
        );

        let dot = f.len(6.5);
        ui.rounded(r[0] + f.wid(17.0) - dot, r[1] + f.len(17.0) - dot, dot * 2.0, dot * 2.0, dot, paint(d::LIVE));
        text(ui, f, Face::Medium, f.len(34.2), r[0] + f.wid(22.0), r[1] + f.len(107.0), paint(d::TEXT), title);
        text(ui, f, Face::Regular, f.len(28.5), r[0] + f.wid(22.0), r[1] + f.len(131.0),
            paint_a(d::TEXT, d::TEXT_DIM), sub);

        let cx = r[0] + r[2] - f.wid(28.0);
        let cy = r[1] + f.len(119.0);
        let rad = f.len(17.0);
        ui.rounded(cx - rad, cy - rad, rad * 2.0, rad * 2.0, rad, paint_a(d::TEXT, 0.12));
        chevron_right(ui, f, cx - f.len(3.0), cy - f.len(6.0), paint(d::TEXT));
        hit(hits, r, Act::News(i));
    }
}

// ---------------------------------------------------------------------------------------------
// The other pages

/// The page heading: title, subtitle and one action button. Returns the button's rectangle so the
/// page can give it its own action instead of the generic one.
fn page_head(ui: &mut Ui, f: &Frame, title: &str, subtitle: &str, action: &str) -> Option<[f32; 4]> {
    text(ui, f, Face::SemiBold, f.len(83.6), f.x(d::LEFT), f.y(206.0), paint(d::TEXT), title);
    if !subtitle.is_empty() {
        text(ui, f, Face::Regular, f.len(d::T_BODY * TYPE_BOOST), f.x(d::LEFT), f.y(258.0),
            paint_a(d::TEXT, d::TEXT_DIM), subtitle);
    }
    if !action.is_empty() {
        let bw = f.wid(260.0);
        let bh = f.len(80.0);
        let bx = f.x(d::RIGHT) - bw;
        let by = f.y(140.0);
        ui.rounded(bx, by, bw, bh, f.len(12.0), paint_a(d::ACCENT, d::ACCENT_WASH));
        ui.border(bx, by, bw, bh, f.len(12.0), paint(d::ACCENT));
        let lw = ui.measure(Face::Medium, f.len(34.2), action);
        text(ui, f, Face::Medium, f.len(34.2), bx + (bw - lw) / 2.0, by + bh / 2.0 + f.len(6.0), paint(d::ACCENT), action);
        return Some([bx, by, bw, bh]);
    }
    None
}

/// One plate holding `count` rows with hairlines between them, as the renders draw a list.
fn rows_plate(ui: &mut Ui, f: &Frame, count: usize) -> [f32; 4] {
    let h = ROW_H * count as f32;
    let r = f.rect(d::LEFT, ROW_TOP, d::RIGHT - d::LEFT, h);
    ui.rounded(r[0], r[1], r[2], r[3], f.len(18.0), paint(d::CARD_TOP));
    ui.border(r[0], r[1], r[2], r[3], f.len(18.0), paint_a(d::TEXT, d::HAIRLINE));
    for i in 1..count {
        let y = f.y(ROW_TOP + ROW_H * i as f32);
        ui.fill(r[0] + f.wid(24.0), y, r[2] - f.wid(48.0), f.rule(), paint_a(d::TEXT, 0.07));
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
    ui.rounded(kx, y + f.len(4.0), knob, knob, knob / 2.0, rgb(0xF7F9FC));
}

fn draw_mods(ui: &mut Ui, f: &Frame, hits: &mut Vec<Hit>) {
    let (_, mods) = lists();
    // No "enabled" count: the client's manifest records what it installed, not an on/off flag, so
    // a count of enabled mods would be a number nothing measured.
    let subtitle = if mods.is_empty() {
        "Nothing installed yet".to_owned()
    } else {
        format!("{} installed", mods.len())
    };
    if let Some(rect) = page_head(ui, f, "Mods", &subtitle, "Browse mods") {
        hit(hits, rect, Act::PageAction);
    }
    if mods.is_empty() {
        empty_state(ui, f, "No mods installed", "Anything you install from Browse mods lands here.");
        return;
    }
    let off = list_offset(3, mods.len(), f);
    let shown = mods.len().clamp(1, LIST_ROWS);
    list_plate(ui, f, shown);
    let clip = f.rect(d::LEFT, ROW_TOP, d::RIGHT - d::LEFT, ROW_H * shown as f32);
    ui.set_clip(Some(clip));
    for (i, row) in mods.iter().enumerate() {
        let r0 = row_rect(f, i);
        let r = [r0[0], r0[1] - off, r0[2], r0[3]];
        if !row_visible(r, clip) {
            continue;
        }
        if i > 0 {
            row_rule(ui, f, r);
        }
        text(ui, f, Face::Medium, f.len(38.0), r[0] + f.wid(26.0), r[1] + f.len(34.0),
            paint(d::TEXT), &row.name);
        text(ui, f, Face::Regular, f.len(28.5), r[0] + f.wid(26.0), r[1] + f.len(57.0),
            paint_a(d::TEXT, d::TEXT_FAINT), &row.note);
        // No switch: per-mod enable/disable needs the client to record the flag first, and a switch
        // that cannot be turned off would be a control that lies. The row says what is installed.
        if let Some(badge) = &row.badge {
            let bw = f.wid(140.0);
            let bx = r[0] + r[2] - f.wid(26.0) - bw;
            let by = r[1] + (r[3] - f.len(34.0)) / 2.0;
            ui.rounded(bx, by, bw, f.len(34.0), f.len(9.0), paint_a(d::TEXT, 0.10));
            let blw = ui.measure(Face::Medium, f.len(26.6), badge);
            text(ui, f, Face::Medium, f.len(26.6), bx + (bw - blw) / 2.0, by + f.len(22.0),
                paint_a(d::TEXT, d::TEXT_DIM), badge);
        }
        hit_capped(hits, r, Act::Row(i), MIN_TAP_DP, f.len(ROW_H));
    }
    ui.set_clip(None);
}

fn draw_instances(ui: &mut Ui, f: &Frame, hits: &mut Vec<Hit>) {
    let (instances, _) = lists();
    let subtitle = if instances.is_empty() {
        "Nothing set up yet".to_owned()
    } else {
        format!("{} installed", instances.len())
    };
    if let Some(rect) = page_head(ui, f, "Instances", &subtitle, "+ New instance") {
        hit(hits, rect, Act::PageAction);
    }
    if instances.is_empty() {
        empty_state(ui, f, "No instances yet",
            "Create one from + New instance; each keeps its own saves and mods.");
        return;
    }
    let off = list_offset(2, instances.len(), f);
    let shown = instances.len().clamp(1, LIST_ROWS);
    list_plate(ui, f, shown);
    let clip = f.rect(d::LEFT, ROW_TOP, d::RIGHT - d::LEFT, ROW_H * shown as f32);
    ui.set_clip(Some(clip));
    for (i, row) in instances.iter().enumerate() {
        let r0 = row_rect(f, i);
        let r = [r0[0], r0[1] - off, r0[2], r0[3]];
        if !row_visible(r, clip) {
            continue;
        }
        if i > 0 {
            row_rule(ui, f, r);
        }
        let side = f.len(40.0);
        let ax = r[0] + f.wid(26.0);
        let ay = r[1] + (r[3] - side) / 2.0;
        ui.rounded(ax, ay, side, side, f.len(11.0), paint(row.tint));
        let letter = row.name.chars().next().unwrap_or('?').to_uppercase().to_string();
        let lw = ui.measure(Face::SemiBold, f.len(38.0), &letter);
        text(ui, f, Face::SemiBold, f.len(38.0), ax + (side - lw) / 2.0, ay + side / 2.0 + f.len(7.0),
            rgb(0x0B0F16), &letter);
        text(ui, f, Face::Medium, f.len(38.0), ax + side + f.wid(18.0), r[1] + f.len(34.0),
            paint(d::TEXT), &row.name);
        text(ui, f, Face::Regular, f.len(28.5), ax + side + f.wid(18.0), r[1] + f.len(57.0),
            paint_a(d::TEXT, d::TEXT_FAINT), &row.note);

        // The first instance is the one the Play pill starts, so its Play reads as the live one.
        let is_default = i == 0;
        let play_w = f.wid(90.0);
        let play_h = f.len(40.0);
        let px = r[0] + r[2] - f.wid(26.0) - play_w;
        let py = r[1] + (r[3] - play_h) / 2.0;
        if let Some(badge) = &row.badge {
            let bw = f.wid(140.0);
            let bx = px - f.wid(12.0) - bw;
            ui.rounded(bx, py, bw, play_h, f.len(9.0), paint_a(d::TEXT, 0.10));
            let blw = ui.measure(Face::Medium, f.len(26.6), badge);
            text(ui, f, Face::Medium, f.len(26.6), bx + (bw - blw) / 2.0, py + play_h / 2.0 + f.len(5.0),
                paint_a(d::TEXT, d::TEXT_DIM), badge);
        }
        let fill = if is_default { paint(d::CONNECT) } else { paint_a(d::TEXT, 0.14) };
        ui.rounded(px, py, play_w, play_h, f.len(9.0), fill);
        let ink = if is_default { rgb(0x0B0F16) } else { paint(d::TEXT) };
        let label = "Play";
        let lw2 = ui.measure(Face::Medium, f.len(32.3), label);
        text(ui, f, Face::Medium, f.len(32.3), px + (play_w - lw2) / 2.0, py + play_h / 2.0 + f.len(6.0), ink, label);
        hit_capped(hits, [px, py, play_w, play_h], Act::Row(i), MIN_TAP_DP, f.len(ROW_H));
    }
    ui.set_clip(None);
}

fn draw_store(ui: &mut Ui, f: &Frame, hits: &mut Vec<Hit>) {
    let _ = page_head(ui, f, "Store", "Nothing is sold in this build", "");
    // There is no store in this client: no catalogue, no prices, no orders. An invented product with
    // an invented price would be the worst thing this page could draw.
    empty_state(ui, f, "The store is not open",
        "This build has no catalogue, no prices and no orders.");
}

fn draw_profile(ui: &mut Ui, f: &Frame, view: &View<'_>, hits: &mut Vec<Hit>) {
    if let Some(rect) = page_head(ui, f, "Profile", "Microsoft account", "Sign out") {
        hit(hits, rect, Act::SignOut);
    }

    let r = f.rect(d::LEFT, ROW_TOP, d::RIGHT - d::LEFT, 320.0);
    ui.rounded(r[0], r[1], r[2], r[3], f.len(18.0), paint(d::CARD_TOP));
    ui.border(r[0], r[1], r[2], r[3], f.len(18.0), paint_a(d::TEXT, d::HAIRLINE));

    let side = f.len(120.0);
    let ax = r[0] + f.wid(30.0);
    let ay = r[1] + f.len(30.0);
    ui.rounded(ax, ay, side, side, f.len(16.0), rgb(0x4A90D9));
    let initial = view.account.chars().next().unwrap_or('R').to_uppercase().to_string();
    let iw = ui.measure(Face::SemiBold, f.len(57.0), &initial);
    text(ui, f, Face::SemiBold, f.len(57.0), ax + (side - iw) / 2.0, ay + side / 2.0 + f.len(10.0),
        rgb(0xF7F9FC), &initial);
    text(ui, f, Face::SemiBold, f.len(49.4), ax + side + f.wid(22.0), r[1] + f.len(90.0),
        paint(d::TEXT), view.account);
    text(ui, f, Face::Regular, f.len(30.4), ax + side + f.wid(22.0), r[1] + f.len(146.0),
        paint_a(d::TEXT, d::TEXT_DIM),
        &format!("Rimefell Client {}", crate::ha_launcher::backend::VERSION));

    // Only what the launcher can actually count: its profiles, and the mods installed in the one
    // that is open. Play time and friends are not recorded anywhere in this client, so they are not
    // shown: a made-up "126h" is exactly the invented content the brief forbids.
    let (instances, mods) = lists();
    let profiles = instances.len().to_string();
    let mods_installed = mods.len().to_string();
    let stats: [(&str, &str); 3] = [
        (profiles.as_str(), "PROFILES"),
        (mods_installed.as_str(), "MODS"),
        (view.account, "ACCOUNT"),
    ];
    for (i, (value, label)) in stats.iter().enumerate() {
        let sx = r[0] + f.wid(30.0) + i as f32 * f.wid(330.0);
        text(ui, f, Face::SemiBold, f.len(41.8), sx, r[1] + f.len(232.0), paint(d::TEXT), value);
        text(ui, f, Face::Medium, f.len(22.8), sx, r[1] + f.len(282.0),
            paint_a(d::TEXT, d::TEXT_FAINT), label);
    }
}

fn draw_servers_page(ui: &mut Ui, f: &Frame, view: &View<'_>, hits: &mut Vec<Hit>) {
    if let Some(rect) = page_head(ui, f, "Servers", "Indian servers, sorted by who is on now", "Refresh") {
        hit(hits, rect, Act::PageAction);
    }
    let rows = view.servers.len();
    let shown = rows.clamp(1, LIST_ROWS);
    let off = list_offset(7, rows, f);
    list_plate(ui, f, shown);
    let clip = f.rect(d::LEFT, ROW_TOP, d::RIGHT - d::LEFT, ROW_H * shown as f32);
    ui.set_clip(Some(clip));
    for (i, row) in view.servers.iter().enumerate() {
        let r0 = row_rect(f, i);
        let r = [r0[0], r0[1] - off, r0[2], r0[3]];
        if !row_visible(r, clip) {
            continue;
        }
        if i > 0 {
            row_rule(ui, f, r);
        }
        let side = f.len(40.0);
        let ax = r[0] + f.wid(26.0);
        let ay = r[1] + (r[3] - side) / 2.0;
        if !server_icon(ui, row.logo, ax + side * 0.5, ay + side * 0.5, side) {
            // No picture for this server: a lettered tile rather than an empty square.
            ui.rounded(ax, ay, side, side, f.len(11.0), paint(d::CARD_BOTTOM));
            let initial = row.name.chars().next().unwrap_or('?').to_uppercase().to_string();
            let iw = ui.measure(Face::SemiBold, f.len(36.1), &initial);
            text(ui, f, Face::SemiBold, f.len(36.1), ax + (side - iw) / 2.0, ay + side / 2.0 + f.len(7.0),
                paint(d::CONNECT), &initial);
        }
        text(ui, f, Face::Medium, f.len(38.0), ax + side + f.wid(18.0), r[1] + f.len(34.0), paint(d::TEXT), &row.name);
        text(ui, f, Face::Regular, f.len(28.5), ax + side + f.wid(18.0), r[1] + f.len(57.0),
            paint_a(d::TEXT, d::TEXT_FAINT), &row.ip);
        let count = row.count();
        let cw = ui.measure(Face::Regular, f.len(30.4), &count);
        text(ui, f, Face::Regular, f.len(30.4), r[0] + r[2] - f.len(320.0) - cw, r[1] + f.len(58.0),
            paint_a(d::TEXT, d::TEXT_DIM), &count);
        // Connect copies the address: see the panel above.
        let pw = f.wid(190.0);
        let ph = f.len(72.0);
        let px = r[0] + r[2] - f.wid(30.0) - pw;
        let py = r[1] + (r[3] - ph) / 2.0;
        ui.border(px, py, pw, ph, f.len(10.0), paint(d::CONNECT));
        let lw = ui.measure(Face::Medium, f.len(30.4), "Connect");
        text(ui, f, Face::Medium, f.len(30.4), px + (pw - lw) / 2.0, py + ph / 2.0 + f.len(6.0), paint(d::CONNECT), "Connect");
        // Rows sit ROW_H apart, so that is the most the tap floor can grow to.
        hit_capped(hits, [px, py, pw, ph], Act::Connect(i), MIN_TAP_DP, f.len(ROW_H));
    }
    ui.set_clip(None);
}

fn draw_settings(ui: &mut Ui, f: &Frame, hits: &mut Vec<Hit>) {
    if let Some(rect) = page_head(ui, f, "Settings", "Everything for the launcher and the game", "Reset") {
        hit(hits, rect, Act::PageAction);
    }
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
        settings_glyph(ui, f, i, r[0] + f.wid(92.0), r[1] + r[3] / 2.0, f.len(11.0),
            paint_a(d::TEXT, d::TEXT_DIM));
        let _ = glyph_kind;
        ui.fill(r[0] + f.wid(170.0), r[1] + f.len(30.0), f.rule(), r[3] - f.len(60.0),
            paint_a(d::TEXT, d::HAIRLINE));
        text(ui, f, Face::Medium, f.len(41.8), r[0] + f.wid(201.0), r[1] + f.len(59.0), paint(d::TEXT), name);
        text(ui, f, Face::Regular, f.len(30.4), r[0] + f.wid(201.0), r[1] + f.len(85.0),
            paint_a(d::TEXT, d::TEXT_DIM), note);
        hit(hits, r, Act::SettingsCard(i));
    }

    let buttons = ["News", "Discord", "GitHub"];
    let mut bx = f.x(d::RIGHT);
    for (i, label) in buttons.iter().enumerate().rev() {
        let bw = f.wid(96.0);
        let bh = f.len(40.0);
        bx -= bw;
        let by = f.y(d::DESIGN_H - 64.0 + 12.0);
        ui.rounded(bx, by, bw, bh, f.len(12.0), paint_a(d::TEXT, d::TILE_FILL));
        ui.border(bx, by, bw, bh, f.len(12.0), paint_a(d::TEXT, d::TILE_LINE));
        let lw = ui.measure(Face::Medium, f.len(32.3), label);
        text(ui, f, Face::Medium, f.len(32.3), bx + (bw - lw) / 2.0, by + bh / 2.0 + f.len(6.0),
            paint_a(d::TEXT, d::TEXT_DIM), label);
        hit(hits, [bx, by, bw, bh], Act::Footer(i));
        bx -= f.wid(10.0);
    }
}

fn draw_help(ui: &mut Ui, f: &Frame, hits: &mut Vec<Hit>) {
    // Each topic carries the launcher's own instructions, so a tap opens the answer rather than a
    // message saying the row is not wired.
    const TOPICS: [(&str, &str, &str); 4] = [
        (
            "Getting started",
            "Prepare the game files and launch for the first time",
            "Sign in with a Microsoft account under Settings, or pick a name to play offline. The game prepares its files on its own setup screen the first time you press Launch. When the pill reads LAUNCH GAME the files are in place and Play starts the game.",
        ),
        (
            "Controls",
            "Touch layout, controllers and the keyboard",
            "In game, open the pause menu and choose Controls to pick a touch layout, change button size and sensitivity, or use a controller. The launcher itself takes touch and a mouse wheel; drag a list to scroll it.",
        ),
        (
            "Mods and packs",
            "Installing, updating and removing them",
            "Mods are installed and removed under Installed. The Mods page here lists what is installed in the profile that is open, with the launcher's own verdict on whether each mod works.",
        ),
        (
            "Problems",
            "Diagnostics, logs and what to send",
            "If the game fails to start, the launcher keeps the error it was given. Open Settings, then Diagnostics, to see the last run's report and copy it.",
        ),
    ];
    let topic = HELP_TOPIC.with(|t| t.get());
    if topic == 0 || topic > TOPICS.len() {
        let _ = page_head(ui, f, "Help", "Guides and shortcuts", "");
        rows_plate(ui, f, TOPICS.len());
        for (i, (name, note, _)) in TOPICS.iter().enumerate() {
            let r = row_rect(f, i);
            text(ui, f, Face::Medium, f.len(38.0), r[0] + f.wid(26.0), r[1] + f.len(34.0), paint(d::TEXT), name);
            text(ui, f, Face::Regular, f.len(28.5), r[0] + f.wid(26.0), r[1] + f.len(57.0),
                paint_a(d::TEXT, d::TEXT_FAINT), note);
            chevron_right(ui, f, r[0] + r[2] - f.wid(30.0), r[1] + r[3] / 2.0, paint_a(d::TEXT, d::TEXT_DIM));
            hit(hits, r, Act::HelpTopic(i + 1));
        }
        return;
    }
    let (title, subtitle, body) = TOPICS[topic - 1];
    let _ = page_head(ui, f, title, subtitle, "");
    let back = f.rect(d::LEFT, ROW_TOP, d::RIGHT - d::LEFT, ROW_H);
    ui.rounded(back[0], back[1], back[2], back[3], f.len(18.0), paint(d::CARD_TOP));
    ui.border(back[0], back[1], back[2], back[3], f.len(18.0), paint_a(d::TEXT, d::HAIRLINE));
    text(ui, f, Face::Medium, f.len(38.0), back[0] + f.wid(26.0), back[1] + f.len(46.0), paint(d::ACCENT), "< All topics");
    hit(hits, back, Act::HelpTopic(0));
    // The answer, wrapped to the page width.
    let text_rect = f.rect(d::LEFT, ROW_TOP + ROW_H + 24.0, d::RIGHT - d::LEFT, 200.0);
    let size = f.len(d::T_BODY * TYPE_BOOST);
    let mut y = text_rect[1] + f.len(24.0);
    for line in wrap_lines(ui, Face::Regular, size, body, text_rect[2] - f.wid(40.0)) {
        text(ui, f, Face::Regular, size, text_rect[0] + f.wid(20.0), y, paint_a(d::TEXT, 0.86), &line);
        y += size * 1.45;
    }
}

/// Splits `body` into lines that fit `max_w` at this face and size, so a paragraph reads as a block
/// of text instead of running off the page.
fn wrap_lines(ui: &Ui, face: Face, size: f32, body: &str, max_w: f32) -> Vec<String> {
    let mut lines = Vec::new();
    let mut line = String::new();
    for word in body.split_whitespace() {
        let candidate = if line.is_empty() { word.to_owned() } else { format!("{line} {word}") };
        if ui.measure(face, size, &candidate) <= max_w || line.is_empty() {
            line = candidate;
        } else {
            lines.push(std::mem::take(&mut line));
            line = word.to_owned();
        }
    }
    if !line.is_empty() {
        lines.push(line);
    }
    lines
}

/// A card in the pages' shared grammar: a lit plate, a title, a note, and an optional swatch.
fn card(ui: &mut Ui, f: &Frame, r: [f32; 4], title: &str, note: &str, swatch: Option<u32>) {
    ui.rounded(r[0], r[1], r[2], r[3], f.len(18.0), paint(d::CARD_TOP));
    ui.border(r[0], r[1], r[2], r[3], f.len(18.0), paint_a(d::TEXT, d::HAIRLINE));
    if let Some(colour) = swatch {
        let side = f.len(96.0);
        ui.rounded(r[0] + f.wid(26.0), r[1] + f.len(24.0), side, side, f.len(16.0), paint(colour));
        text(ui, f, Face::Medium, f.len(39.9), r[0] + f.wid(26.0), r[1] + side + f.len(52.0),
            paint(d::TEXT), title);
        text(ui, f, Face::Regular, f.len(30.4), r[0] + f.wid(26.0), r[1] + side + f.len(78.0),
            paint_a(d::TEXT, d::TEXT_DIM), note);
    } else {
        text(ui, f, Face::Medium, f.len(39.9), r[0] + f.wid(26.0), r[1] + f.len(102.0), paint(d::TEXT), title);
        text(ui, f, Face::Regular, f.len(30.4), r[0] + f.wid(26.0), r[1] + f.len(158.0),
            paint_a(d::TEXT, d::TEXT_DIM), note);
    }
}

/// News: the same six stories as Home, as a 2 by 3 grid of cards.
fn draw_news_page(ui: &mut Ui, f: &Frame, hits: &mut Vec<Hit>) {
    if let Some(rect) = page_head(ui, f, "Latest News", "12 unread", "Mark all read") {
        hit(hits, rect, Act::PageAction);
    }
    let cards = [
        ("Advent Calendar", "Day 1 is live"),
        ("Version 26.4", "What changed"),
        ("Host your server", "Partner offer"),
        ("Winter cosmetics", "New in store"),
        ("Christmas bundle", "Limited run"),
        ("Rimefell 0.2.0", "Release notes"),
    ];
    // The same geometry as Home's cards, so one story looks the same on both screens.
    for (i, (title, note)) in cards.iter().enumerate() {
        let x = d::LEFT + (i % 3) as f32 * (d::CARD_W + d::CARD_GAP);
        let y = d::CARD_Y + (i / 3) as f32 * (d::CARD_H + d::CARD_ROW_GAP);
        let r = f.rect(x, y, d::CARD_W, d::CARD_H);
        card(ui, f, r, title, note, None);
        hit(hits, r, Act::News(i));
    }
}

/// Cosmetics: four cards, each a large colour swatch with what it is and whether it is worn.
fn draw_cosmetics(ui: &mut Ui, f: &Frame, hits: &mut Vec<Hit>) {
    let _ = page_head(ui, f, "Cosmetics", "Nothing is installed in this build", "");
    empty_state(ui, f, "No cosmetics installed",
        "Capes, wings and hats would be listed here; this build has none.");
}

/// Themes: the same card grammar, a swatch for each look.
fn draw_themes(ui: &mut Ui, f: &Frame, hits: &mut Vec<Hit>) {
    let _ = page_head(ui, f, "Themes", "One look in this build", "");
    // The launcher has one theme, the one this screen is drawn in. Listing invented alternatives
    // would be inventing content; the single card is the truth.
    let w = (d::RIGHT - d::LEFT) / 3.0;
    let r = f.rect(d::LEFT, 186.0, w, 214.0);
    card(ui, f, r, "Rimefell Night", "The look this build ships with", Some(0x0B1524));
}

/// Screenshots: the same cards, with the empty state as one wide card.
fn draw_screenshots(ui: &mut Ui, f: &Frame, hits: &mut Vec<Hit>) {
    let shots = screenshots();
    let subtitle = if shots.is_empty() {
        "What you have captured in game".to_owned()
    } else if shots.len() == 1 {
        "1 screenshot in the game folder".to_owned()
    } else {
        format!("{} screenshots in the game folder", shots.len())
    };
    if let Some(rect) = page_head(ui, f, "Screenshots", &subtitle, "Open folder") {
        hit(hits, rect, Act::PageAction);
    }
    if shots.is_empty() {
        let r = f.rect(d::LEFT, 186.0, d::RIGHT - d::LEFT, 180.0);
        card(ui, f, r, "No screenshots yet", "They appear here after you take one in game", None);
        return;
    }
    // The game writes one file per shot; the shell lists them by name, newest first, because a
    // thumbnail needs the picture decoded and this page does not pretend to have done that.
    let off = list_offset(6, shots.len(), f);
    let shown = shots.len().clamp(1, LIST_ROWS);
    list_plate(ui, f, shown);
    let clip = f.rect(d::LEFT, ROW_TOP, d::RIGHT - d::LEFT, ROW_H * shown as f32);
    ui.set_clip(Some(clip));
    for (i, name) in shots.iter().enumerate() {
        let r0 = row_rect(f, i);
        let r = [r0[0], r0[1] - off, r0[2], r0[3]];
        if !row_visible(r, clip) {
            continue;
        }
        if i > 0 {
            row_rule(ui, f, r);
        }
        text(ui, f, Face::Medium, f.len(38.0), r[0] + f.wid(26.0), r[1] + f.len(34.0),
            paint(d::TEXT), name);
        text(ui, f, Face::Regular, f.len(28.5), r[0] + f.wid(26.0), r[1] + f.len(57.0),
            paint_a(d::TEXT, d::TEXT_FAINT), "In the game's screenshots folder");
        hit_capped(hits, r, Act::Row(i), MIN_TAP_DP, f.len(ROW_H));
    }
    ui.set_clip(None);
}

/// The row height and where the first row starts, in design pixels, for every list page.
const ROW_H: f32 = 140.0;
/// How many rows of a list fit on a page at the design's row height: ROW_TOP plus this many rows
/// still ends inside the 1080 design height, and anything longer scrolls.
const LIST_ROWS: usize = 5;
const ROW_TOP: f32 = 290.0;

// ---------------------------------------------------------------------------------------------
// Pieces

/// A frosted plate: the blurred copy of the background, cropped to this plate, under the design's
/// tint.
///
/// The `Ui` draws a whole picture and cannot crop one, so the blurred copy is scaled up until the
/// plate's own region of it fills the plate, then clipped to the plate less its corner radius: the
/// scissor is a rectangle, and clipping to the full plate would square off the corners.
fn glass(ui: &mut Ui, rect: [f32; 4], radius: f32, tint: f32) {
    let screen = SCREEN.with(std::cell::Cell::get);
    let inset = [
        rect[0] + radius * 0.6,
        rect[1] + radius * 0.6,
        rect[2] - radius * 1.2,
        rect[3] - radius * 1.2,
    ];
    if inset[2] > 1.0 && inset[3] > 1.0 && screen[2] > 1.0 && screen[3] > 1.0 {
        let _ = art::with("bg-blur", |p| {
            let dw = screen[2] * screen[2] / inset[2];
            let dh = screen[3] * screen[3] / inset[3];
            let dx = inset[0] - (inset[0] - screen[0]) / screen[2] * dw;
            let dy = inset[1] - (inset[1] - screen[1]) / screen[3] * dh;
            ui.set_clip(Some(inset));
            ui.image("rimefell-bg-blur", p.width, p.height, &p.rgba, dx, dy, dw, dh);
            ui.set_clip(None);
        });
    }
    ui.rounded(rect[0], rect[1], rect[2], rect[3], radius, rgba(0x0A1018, tint));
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
    // A flat-top hexagon outline: six edges, each stepped, so it reads as a line at any size.
    let r = size * 0.5;
    let t = f.len(2.4).max(f.rule());
    let pts: [(f32, f32); 6] = [
        (x - r, y),
        (x - r * 0.5, y - r * 0.87),
        (x + r * 0.5, y - r * 0.87),
        (x + r, y),
        (x + r * 0.5, y + r * 0.87),
        (x - r * 0.5, y + r * 0.87),
    ];
    for i in 0..6 {
        let (x0, y0) = pts[i];
        let (x1, y1) = pts[(i + 1) % 6];
        segment(ui, x0, y0, x1, y1, t, color);
    }
}

/// One straight line, stepped: the `Ui` has no rotation, so a line is a run of small squares.
fn segment(ui: &mut Ui, x0: f32, y0: f32, x1: f32, y1: f32, t: f32, color: u32) {
    let dx = x1 - x0;
    let dy = y1 - y0;
    let len = dx.abs().max(dy.abs());
    let steps = (len / (t * 0.6).max(0.5)).ceil().max(1.0) as usize;
    for i in 0..=steps {
        let k = i as f32 / steps as f32;
        ui.fill(x0 + dx * k - t * 0.5, y0 + dy * k - t * 0.5, t, t, color);
    }
}

/// A filled triangle pointing right: the play mark, row by row.
fn play_glyph(ui: &mut Ui, x: f32, y: f32, size: f32, color: u32) {
    let h = size * 2.0;
    let rows = 10;
    let step = h / rows as f32;
    for i in 0..rows {
        let k = (i as f32 + 0.5) / rows as f32;
        let w = size * (1.0 - (2.0 * k - 1.0).abs());
        if w > 0.0 {
            ui.fill(x, y - h * 0.5 + i as f32 * step, w, step, color);
        }
    }
}

/// The settings cards' own glyphs, one per card: video, sliders, touch, flask, sheet, account.
fn settings_glyph(ui: &mut Ui, f: &Frame, card: usize, cx: f32, cy: f32, s: f32, color: u32) {
    let t = f.len(2.0).max(f.rule());
    match card {
        0 => {
            ui.border(cx - s, cy - s * 0.8, s * 2.0, s * 1.6, f.len(4.0), color);
            play_glyph(ui, cx - s * 0.2, cy, s * 0.45, color);
        }
        1 => {
            for i in 0..3 {
                let y = cy - s * 0.7 + i as f32 * s * 0.7;
                ui.fill(cx - s, y, s * 2.0, t, color);
                let kx = cx - s + (i as f32 + 0.5) * s * 0.7;
                ui.fill(kx, y - s * 0.22, t * 2.0, s * 0.44, color);
            }
        }
        2 => {
            ui.border(cx - s * 0.8, cy - s, s * 1.6, s * 2.0, f.len(5.0), color);
            ui.fill(cx - t * 0.5, cy - s * 0.2, t, s * 0.6, color);
        }
        3 => {
            segment(ui, cx - s * 0.3, cy - s, cx - s * 0.3, cy + s, t, color);
            segment(ui, cx - s * 0.3, cy + s * 0.4, cx + s * 0.7, cy + s, t, color);
            segment(ui, cx + s * 0.7, cy + s, cx + s * 0.7, cy + s * 0.2, t, color);
        }
        4 => {
            ui.border(cx - s * 0.7, cy - s, s * 1.4, s * 2.0, f.len(3.0), color);
            for i in 0..3 {
                ui.fill(cx - s * 0.4, cy - s * 0.6 + i as f32 * s * 0.5, s * 0.8, t, color);
            }
        }
        _ => {
            ui.rounded(cx - s * 0.35, cy - s, s * 0.7, s * 0.7, s * 0.35, color);
            ui.fill(cx - s * 0.8, cy + s * 0.15, s * 1.6, s * 0.85, color);
        }
    }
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
            ui.fill(cx - s * 0.7, cy + s * 0.4, s * 1.4, s * 0.6, rgb(0x0A1018));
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
