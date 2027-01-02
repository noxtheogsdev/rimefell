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
// The real skin face is drawn by the launcher's own skin lookup, which is part of the Android
// launcher. The frame renderer builds this same file off Android, where that module does not
// exist, so the head has a host build that draws the tile without the face.
#[cfg(target_os = "android")]
use super::skin_head::AvatarHead;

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
    /// The profile the launcher has selected, as the launcher names it, and its index. The chip
    /// shows this, and the list marks it, rather than assuming the first row.
    pub profile: &'a str,
    pub profile_index: usize,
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
    // Only when they actually changed: the caller refreshes on a timer, and swapping an identical
    // list every time would make the page redraw for nothing.
    SHOTS.with(|s| {
        let mut slot = s.borrow_mut();
        if *slot != names {
            *slot = names;
        }
    });
}

fn screenshots() -> Vec<String> {
    SHOTS.with(|s| s.borrow().clone())
}

thread_local! {
    /// The control the finger is holding down. The app sets it on touch-down and clears it on
    /// release, so a press is drawn on the frame it happens rather than after the tap completes.
    static PRESSED: std::cell::RefCell<Option<Act>> = const { std::cell::RefCell::new(None) };
    /// How far the press has faded in, 0 to 1, so press and release animate instead of switching.
    static PRESS_ANIM: std::cell::Cell<f32> = const { std::cell::Cell::new(0.0) };
    /// The launcher's own UI scale, as a multiplier. The setting existed and did nothing here: the
    /// frame was always the surface divided by the design size, so changing the scale only moved the
    /// old layer's pages.
    static UI_SCALE: std::cell::Cell<f32> = const { std::cell::Cell::new(1.0) };
    /// The last pressed control's rectangle, kept so the fade-out has something to draw on.
    static PRESS_LAST: std::cell::RefCell<Option<([f32; 4], f32)>> = const { std::cell::RefCell::new(None) };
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
    /// Which Settings card is open: 0 is the cards, 1..6 are the cards in order. Every card used to
    /// open the same Settings screen, so all six read as one card that could not be entered.
    static SETTINGS_CARD: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Opens a Settings card; 0 goes back to the cards.
pub fn set_settings_card(card: usize) {
    SETTINGS_CARD.with(|c| c.set(card));
}

/// The rows under each Settings card: title, note, and the tag the launcher dispatches on. One
/// table feeds the drawing and the tap, so a row cannot appear without something behind it. A row
/// with an empty tag is one whose control really lives in the game, and says so when tapped.
pub fn settings_rows(card: usize) -> &'static [(&'static str, &'static str, &'static str)] {
    match card {
        0 => &[
            ("Renderer", "OpenGL ES or Vulkan, applied to the game", "renderer"),
            ("Resolution scale", "How large the game's framebuffer is", "render_scale"),
            ("Worker threads", "How many threads the game may use", "worker"),
            ("Graphics preset", "Fast, fancy or balanced", "graphics_preset"),
            ("Frame limit", "Cap the game's frame rate", "max_fps"),
            ("Vertical sync", "Match the screen's refresh", "vsync"),
        ],
        1 => &[
            ("Launcher UI scale", "Adapts the launcher to your phone's DPI", "ui_scale"),
            ("Profile", "Which profile the launcher opens", "profile"),
            ("Input", "Where input comes from: touch, or mouse and keyboard", "input_host"),
            ("Launcher animations", "The launcher's own motion, on or off", "launcher_animations"),
            ("Open straight into the game", "Skip the launcher on the next start", "open_directly"),
        ],
        2 => &[
            ("Touch layout", "Pick the in-game HUD preset", "control_profile"),
            ("Control editor", "Button size, sensitivity and placement", "control_editor"),
            ("Buttons and sensitivity", "Set in game, under Pause then Controls", ""),
        ],
        3 => &[
            ("Super performance mode", "Trades detail for frame rate", "super_perf"),
            ("Battery performance mode", "Less work on battery", "battery_perf"),
            ("Max frame rate mode", "Uncap the frame rate", "max_fps_mode"),
            ("Fast chunk upload", "Hand chunks to the game sooner", "fast_chunk"),
            ("Leaf culling", "Skip leaves that cannot be seen", "leaves"),
        ],
        4 => &[
            ("Logs", "The launcher's own log", "logs"),
            ("Export diagnostics", "Write a report you can send", "export_diagnostics"),
            ("Open reports folder", "Where the reports are kept", "reports_folder"),
        ],
        5 => &[
            ("Microsoft account", "Sign in, or see who is signed in", "account"),
            ("Saved accounts", "Switch between accounts", "saved_accounts"),
            ("Sign out", "Forget the account on this device", "sign_out"),
        ],
        _ => &[],
    }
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
    ui.rounded(r[0], r[1], r[2], r[3], f.len(18.0), paint(d::H2_PANEL));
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
    /// Design units across, into dp: the real window's width over the design's width.
    sx: f32,
    /// Design units down, into dp: the real window's height over the design's height.
    sy: f32,
    /// One scale for type, radii and marks, so a shape the design was not drawn for never stretches
    /// a glyph or turns a circle into an oval.
    st: f32,
    ox: f32,
    oy: f32,
    density: f32,
}

impl Frame {
    fn new(w: f32, h: f32, safe: d::SafeArea, density: f32) -> Self {
        // Layout is a pure function of the surface it is drawn on. The design's width maps across the
        // real width and its height down the real height, so the screen fills whatever shape the
        // window is. What this replaced - one scale from min(w/DESIGN_W, h/DESIGN_H), multiplied by
        // the UI scale setting - was a fixed canvas fitted into the surface: every phone that was
        // not 20:9 got bars, and the scale setting could shrink the whole screen inside it.
        let sx = (w / d::DESIGN_W).max(0.02);
        let sy = (h / d::DESIGN_H).max(0.02);
        // Type, radii and marks take the smaller of the two, so nothing distorts with the shape.
        let st = sx.min(sy);
        // Keeping the interface off the system bars without giving up the full screen: the design's
        // own margins absorb the insets, and where an inset is bigger on one side the whole frame
        // shifts that way instead of shrinking, so the screen stays full edge to edge.
        let ox = (safe.left - safe.right) * 0.5;
        let oy = (safe.top - safe.bottom) * 0.5;
        Self { sx, sy, st, ox, oy, density: density.max(0.5) }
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

    /// A height on the design scale: the vertical share of the real window.
    fn h(&self, v: f32) -> f32 {
        let px = self.px(v * self.sy);
        if v > 0.0 && px <= 0.0 { 1.0 / self.density } else { px }
    }

    /// Type sizes, radii and the marks that must keep their shape: one scale for both axes.
    fn len(&self, v: f32) -> f32 {
        let px = self.px(v * self.st);
        if v > 0.0 && px <= 0.0 { 1.0 / self.density } else { px }
    }

    /// Exactly one device pixel: a hairline that survives every density and stays a hairline.
    fn rule(&self) -> f32 {
        1.0 / self.density
    }

    /// A width on the design scale: the horizontal share of the real window.
    fn wid(&self, v: f32) -> f32 {
        self.px(v * self.sx)
    }


    fn rect(&self, x: f32, y: f32, w: f32, h: f32) -> [f32; 4] {
        [self.x(x), self.y(y), self.wid(w), self.h(h)]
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
    /// A settings card, by index: opens that card's own page.
    SettingsCard(usize),
    /// Back from a card's page to the cards.
    SettingsBack,
    /// A row under a Settings card: which card, which row.
    SettingsRow(usize, usize),
    /// One of the footer buttons, by index.
    Footer(usize),
    /// "Sign out" on the profile.
    SignOut,
    /// Open a Help topic by index; 0 returns to the list.
    HelpTopic(usize),
    /// A row picked in a chip's open list: which chip, which row.
    ChipPick(usize, usize),
    /// The account tile at the foot of the rail.
    Avatar,
    /// The update modal's two buttons.
    UpdateNow,
    UpdateLater,
    /// The search field across the top of the home screen, and its clear button.
    SearchField,
    SearchClear,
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

/// Sets the launcher's UI scale from its saved percentage, clamped to what stays usable on a phone.
pub fn set_ui_scale(percent: u32) {
    // 0 is the launcher's "Auto (Phone DPI)" setting, and Auto means the design at its own size.
    // The setting is kept because the settings page offers it, but it no longer scales the frame:
    // the layout is a function of the surface, so a percentage here used to shrink the whole
    // interface inside the screen and leave bars around it.
    let scale = if percent == 0 { 1.0 } else { percent.clamp(75, 150) as f32 / 100.0 };
    UI_SCALE.with(|s| s.set(scale));
}

/// The saved UI scale. It is read by nothing that draws: the frame derives its scale from the
/// surface, and this value only records what the settings page chose.
#[allow(dead_code)]
fn ui_scale() -> f32 {
    UI_SCALE.with(|s| s.get())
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

/// The shell's frame for a surface, for the client's overlays: the same safe area, letterbox and UI
/// scale the shell itself draws in, as `[x, y, width, height]` in dp. An overlay that centres on the
/// raw surface sits outside the frame the screen behind it was built in.
pub fn frame_bounds(w: f32, h: f32, safe: d::SafeArea, density: f32) -> [f32; 4] {
    let f = Frame::new(w, h, safe, density);
    [f.ox, f.oy, d::DESIGN_W * f.sx, d::DESIGN_H * f.sy]
}

/// Draws the whole launcher: the rail, the top bar, and `active`'s page. Returns every control it
/// drew, in the client's dp, for the caller to wire to its own actions.
pub fn draw(ui: &mut Ui, w: f32, h: f32, safe: d::SafeArea, view: &View<'_>) -> Vec<Hit> {
    begin_frame();
    let f = Frame::new(w, h, safe, ui.density);

    background(ui, w, h);

    let mut hits = Vec::new();
    draw_rail(ui, &f, view, &mut hits);
    // The home screen has its own header; the old top bar belongs to the pages that still use it.
    if view.active != 0 {
        draw_top_bar(ui, &f, view);
    }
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
    // The update modal is the topmost thing on the screen when there is an update to announce.
    if update_modal(ui, &f, &mut hits) {
        // The modal is the topmost thing on the screen, but its own buttons still need their press
        // wash, and a status line already on screen should not vanish behind it.
        pressed_wash(ui, &f, view, &hits);
        if let Some(status) = view.status {
            toast(ui, &f, status);
        }
        return hits;
    }

    pressed_wash(ui, &f, view, &hits);
    if let Some(status) = view.status {
        toast(ui, &f, status);
    }
    hits
}

/// The held control's pressed state: a wash and a hairline, drawn on the control's own rectangle and
/// last, so nothing covers it.
///
/// The press is animated rather than switched: it fades in while the finger is down and fades out
/// from the same rectangle after release, which is what stops the flicker of the first version - a
/// state that appeared and vanished between two frames, on a rectangle that could move with the
/// control's own layout.
fn pressed_wash(ui: &mut Ui, f: &Frame, view: &View<'_>, hits: &[Hit]) {
    let dt = dt_this_frame();
    let held = pressed_control();
    if let Some(act) = held
        && let Some(h) = hits.iter().find(|h| h.act == act)
    {
        // Remembered so the fade-out has a rectangle to draw on after the finger is gone.
        let radius = (h.drawn[3] * 0.5).min(f.len(12.0));
        PRESS_LAST.with(|p| *p.borrow_mut() = Some((h.drawn, radius)));
    }
    let target = if held.is_some() { 1.0 } else { 0.0 };
    let t = PRESS_ANIM.with(|a| {
        let next = approach(a.get(), target, dt, 24.0);
        a.set(next);
        next
    });
    if t <= 0.01 {
        return;
    }
    let Some((r, radius)) = PRESS_LAST.with(|p| *p.borrow()) else {
        return;
    };
    // The press follows the screen it lands on: the home screen's violet, and the theme's own accent
    // everywhere else.
    // Violet on every page. The theme accent is lime, and a lime wash on the shell's own screens
    // read as a different app's selection colour.
    let (wash, line) = (
        paint_a(d::H2_VIOLET_PRESS, 0.55 * t),
        paint_a(d::H2_VIOLET_PRESS, 0.95 * t),
    );
    let _ = view;
    ui.rounded(r[0], r[1], r[2], r[3], radius, wash);
    // One device pixel, drawn on the same rounded rectangle as the wash, so the outline is
    // continuous all the way round and does not thicken on the curves.
    ui.border(r[0], r[1], r[2], r[3], radius, line);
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
    // Above the footer links, not on top of them: the status line used to land on News/Discord/GitHub
    // on every page that has the footer. It sits in the band between the last row of a settings card
    // and the footer.
    let top = f.y(d::DESIGN_H - 162.0);
    ui.rounded(left, top, tw + pad * 2.0, th, th / 2.0, rgba(0x0A1018, 0.94));
    ui.border(left, top, tw + pad * 2.0, th, th / 2.0, paint_a(d::TEXT, d::HAIRLINE));
    text(ui, f, Face::Regular, size, left + pad, top + th / 2.0 + f.len(6.0), paint(d::TEXT), &shown);
}

/// The approved background, scaled to cover the window so nothing letterboxes, over the design's
/// near-black field in case the picture ever fails to decode.
fn background(ui: &mut Ui, w: f32, h: f32) {
    // The approved screen's page is flat near-black, and the frame is 16:9 inside a window that may
    // not be: filling the whole window with that colour makes the bars at the sides the page's own
    // colour instead of a second, different black.
    ui.fill(0.0, 0.0, w, h, paint(d::H2_PAGE));
    SCREEN.with(|screen| screen.set([0.0, 0.0, w, h]));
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

/// The mark at the head of the rail: a feather, the way the frozen board draws it. A leaf-shaped
/// blade on a diagonal with a shaft through it, built from short segments. The first version drew a
/// stem with four barbs, which read as a wheat ear rather than the render's mark.
fn feather(ui: &mut Ui, f: &Frame, cx: f32, cy: f32, s: f32, ink: u32) {
    let steps = 16;
    for i in 0..steps {
        let t = i as f32 / (steps as f32 - 1.0);
        let w = (std::f32::consts::PI * t).sin() * s * 0.46;
        let x = cx - s * 0.55 + t * s * 1.1;
        let y = cy + s * 0.55 - t * s * 1.1;
        let k = w * 0.707;
        segment(ui, x - k, y - k, x + k, y + k, f.len(2.6), ink);
    }
    // The shaft, a little past both ends of the blade.
    segment(ui, cx - s * 0.7, cy + s * 0.7, cx + s * 0.62, cy - s * 0.62, f.len(2.2), ink);
    // Three barbed interruptions along the lower-left edge, cut in the rail's own colour: they are
    // what makes the board's mark a feather rather than a leaf.
    let cut = paint(d::RAIL);
    for i in 0..3 {
        let t = 0.28 + i as f32 * 0.2;
        let x = cx - s * 0.55 + t * s * 1.1;
        let y = cy + s * 0.55 - t * s * 1.1;
        let w = (std::f32::consts::PI * t).sin() * s * 0.46;
        segment(ui, x - w * 0.95, y + w * 0.1, x - w * 0.35, y + w * 0.72, f.len(2.2), cut);
    }
}

fn draw_rail(ui: &mut Ui, f: &Frame, view: &View<'_>, hits: &mut Vec<Hit>) {
    let rail = f.rect(0.0, 0.0, d::RAIL_W, d::DESIGN_H);
    ui.fill(rail[0], rail[1], rail[2], rail[3], paint(d::RAIL));

    // The mark at the head of the rail.
    let mw = f.wid(34.0);
    let mx = f.x(d::H2_RAIL_X) + (f.wid(d::H2_RAIL_ICON) - mw) * 0.5;
    let my = f.y(23.0);
    let ink = paint(d::H2_VIOLET);
    feather(ui, f, mx + mw * 0.5, my + f.len(21.0), mw * 0.62, ink);

    // The board's six, on every page. Showing twelve on other pages made icons appear and vanish
    // when a rail tap changed the page, which read as a rendering glitch. A destination that is not
    // one of the six is reached from inside a page, not by adding a seventh icon.
    for (slot, index) in HOME_RAIL.iter().enumerate() {
        let item = &RAIL[*index];
        let top = d::H2_RAIL_FIRST + slot as f32 * d::H2_RAIL_STEP;
        let rect = f.rect(d::H2_RAIL_X, top, d::H2_RAIL_ICON, d::H2_RAIL_H);
        let on = *index == view.active;
        if on {
            // The locked treatment: the deep pill colour, no outline. The violet border and the
            // brighter fill were both off the board.
            ui.rounded(rect[0], rect[1], rect[2], rect[3], f.len(14.0), paint(d::H2_PILL_ACTIVE));
        }
        let ink = if on { paint(d::TEXT) } else { paint_a(d::TEXT, 0.55) };
        glyph(ui, f, item.glyph, rect[0] + rect[2] * 0.5, rect[1] + rect[3] * 0.5, f.len(26.0), ink);
        // The tap region is the item itself, widened to the rail but not grown down the pitch: with
        // the full pitch, neighbours met and a tap could land on the page next door.
        hit_capped(hits, rect, Act::Rail(*index), f.wid(d::RAIL_W), f.len(d::H2_RAIL_H));
    }

    // The account tile at the foot of the rail, with the player's own head.
    {
        let rect = f.rect(d::H2_RAIL_X, d::H2_AVATAR_Y, d::H2_RAIL_ICON, d::H2_AVATAR_H);
        ui.rounded(rect[0], rect[1], rect[2], rect[3], f.len(14.0), paint_a(d::TEXT, 0.06));
        ui.border(rect[0], rect[1], rect[2], rect[3], f.len(14.0), paint_a(d::TEXT, 0.08));
        let name = view.account.trim();
        let inner = f.len(6.0);
        if !name.is_empty() {
            head(ui, rect[0] + inner, rect[1] + inner, rect[2] - inner * 2.0, name);
        }
        if !name.is_empty() {
            let dot = f.len(4.5);
            ui.rounded(rect[0] + rect[2] - dot * 2.4, rect[1] + rect[3] - dot * 2.4, dot * 2.0, dot * 2.0,
                dot, paint(d::H2_GREEN));
        }
        hit(hits, rect, Act::Avatar);
    }
}

fn draw_top_bar(ui: &mut Ui, f: &Frame, view: &View<'_>) {
    let base = f.y(52.0);
    let size = f.len(d::T_NAV * TYPE_BOOST);
    let lead = "All Systems Go, ";
    let w0 = text(ui, f, Face::Regular, size, f.x(d::LEFT), base, paint_a(d::TEXT, d::TEXT_DIM), lead);
    // With no account the line read "All Systems Go, " and then a crown glyph the face does not
    // carry, which came out as a broken box. It says who is signed in, or that nobody is.
    let who = if view.account.trim().is_empty() { "not signed in" } else { view.account };
    let w1 = text(ui, f, Face::Medium, size, f.x(d::LEFT) + w0, base, paint(d::TEXT), who);
    // The owner's crown, then the account chevron.
    let cx = f.x(d::LEFT) + w0 + w1 + f.wid(14.0);
    // The crown glyph is not in the shipped face: drawn, it came out as a broken box after the
    // name. The chevron stays, because that one is drawn from segments and always renders.
    let _ = cx;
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

/// Everything the home screen reads, read once per draw. The lists and the feed are thread-local
/// state, and reading them three times per frame was work for nothing.
struct HomeData {
    version: String,
    /// How many mods this profile has installed: the one figure about the profile the launcher
    /// really measures, so the third chip carries a real number.
    mods: usize,
    /// Name, note and tint of each profile, as the launcher reports them.
    profiles: Vec<(String, String, u32)>,
    selected: usize,
    news: Vec<(String, String)>,
}

impl HomeData {
    fn read(view: &View<'_>) -> Self {
        let (instances, mods) = lists();
        Self {
            mods: mods.len(),
            // The game version this build runs, from the one place the launcher states it. It used
            // to say Unknown while the launcher knew perfectly well which version it targets.
            version: game_version().to_string(),
            profiles: instances
                .iter()
                .map(|r| (r.name.clone(), r.note.clone(), r.tint))
                .collect(),
            selected: view.profile_index.min(instances.len().saturating_sub(1)),
            news: news_items(),
        }
    }

    fn has_profile(&self) -> bool {
        !self.profiles.is_empty()
    }
}

fn draw_home(ui: &mut Ui, f: &Frame, view: &View<'_>, hits: &mut Vec<Hit>) {
    // The approved home screen: search, hero, three chips and Play, then the news and profiles
    // panels. Every block is placed from the frozen board's own coordinates.
    let data = HomeData::read(view);
    home_search(ui, f, view, hits);
    home_hero(ui, f, view, &data, hits);
    home_chips(ui, f, view, &data, hits);
    home_news(ui, f, &data, hits);
    home_profiles(ui, f, &data, hits);
    // The open chip's list is drawn last, over the panels below it, so nothing covers it.
    chip_popup(ui, f, &data, hits);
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

fn home_search(ui: &mut Ui, f: &Frame, view: &View<'_>, hits: &mut Vec<Hit>) {
    let r = f.rect(d::H2_SEARCH[0], d::H2_SEARCH[1], d::H2_SEARCH[2], d::H2_SEARCH[3]);
    let rad = f.len(14.0);
    ui.rounded(r[0], r[1], r[2], r[3], rad, paint(d::H2_FIELD));
    // The focused state is the accent ring, and it is drawn only when the field really has the
    // keyboard: the launcher reports that, so the ring is never a decoration.
    if view.searching {
        ui.border(r[0], r[1], r[2], r[3], rad, paint(d::H2_VIOLET));
    }
    magnifier(ui, f, r[0] + f.wid(36.0), r[1] + r[3] * 0.5, f.len(13.0), paint_a(d::TEXT, 0.5));
    let typed = view.query.trim();
    let base = r[1] + r[3] * 0.5 + f.len(7.0);
    if typed.is_empty() {
        // The placeholder ran past the field's right edge and was cut mid-word. It is now short
        // enough for the field, and fitted so it can never be cut whatever the width.
        let hint = ui.fit_text(Face::Regular, f.len(19.0), "Search profiles, mods, servers",
            r[2] - f.wid(110.0));
        text(ui, f, Face::Regular, f.len(19.0), r[0] + f.wid(66.0), base,
            paint_a(d::TEXT, 0.45), &hint);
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
        // The X was drawn with no target of its own, so tapping it only focused the field. It is a
        // clear button and now takes its own tap, over the field's target.
        hit_capped(hits, [cx - f.wid(22.0), cy - f.len(22.0), f.wid(44.0), f.len(44.0)],
            Act::SearchClear, MIN_TAP_DP, f.len(44.0));
    }
    hit(hits, r, Act::SearchField);
}

fn home_hero(ui: &mut Ui, f: &Frame, view: &View<'_>, data: &HomeData, hits: &mut Vec<Hit>) {
    let r = f.rect(d::H2_HERO[0], d::H2_HERO[1], d::H2_HERO[2], d::H2_HERO[3]);
    let rad = f.len(d::H2_R);
    ui.rounded(r[0], r[1], r[2], r[3], rad, paint(d::H2_PANEL));

    // The art: the player's own hero picture, covering the whole block. The crop is anchored 70% down
    // the frame, which is the band the design fixed: at this block's shape the cover scale shows a
    // 1280x247 band of the 1280x720 source, and 0.70 puts the fire inside it and the fox on its
    // bottom edge. The anchor is a constant, so it cannot drift. The scrim runs from 0.82 at the left
    // edge, where the words sit, to nothing on the right.
    // The hero picture is painted by the launcher's own art pass. The frame renderer builds this
    // file off Android, where that pass is not compiled, so a render draws the plate the picture
    // sits on: the blocks are where they are, the art is not in the picture.
    #[cfg(target_os = "android")]
    let _ = crate::ha_launcher::launcher::pages::paint_card(
        ui, "hero", r[0], r[1], r[2], r[3], 0.5, HERO_BAND_ANCHOR, rad, HERO_SCRIM_LEFT, 0.0,
    );

    // Welcome to / RimeFell, on the plate.
    // Type positions read off the board: baselines at 108, 172, 191 and 215 from the block's top.
    let tx = r[0] + f.wid(d::H2_HERO_PAD);
    text(ui, f, Face::Regular, f.len(24.0), tx, r[1] + f.len(108.0), paint_a(d::TEXT, 0.85), "Welcome to");
    text(ui, f, Face::SemiBold, f.len(66.0), tx, r[1] + f.len(172.0), paint(d::TEXT), "RimeFell");
    for (i, line) in HERO_SUB.iter().enumerate() {
        text(ui, f, Face::Regular, f.len(20.0), tx, r[1] + f.len(191.0) + i as f32 * f.len(24.0),
            paint_a(d::TEXT, 0.62), line);
    }

    // The hero's own Play button.
    // The hero's Play button, at the position and size measured on the board.
    let [bx, by, bw, bh] = d::H2_HERO_PLAY;
    let bx = r[0] + f.wid(bx);
    let by = r[1] + f.len(by);
    let bw = f.wid(bw);
    let bh = f.len(bh);
    // With nothing to launch the button keeps its place and loses its face and its tap, the same
    // rule as the wide Play under the chips.
    let (face, ink) = if data.has_profile() {
        (paint(d::H2_VIOLET), paint(d::TEXT))
    } else {
        (paint_a(d::TEXT, 0.06), paint_a(d::TEXT, 0.35))
    };
    ui.rounded(bx, by, bw, bh, f.len(10.0), face);
    play_glyph(ui, bx + f.wid(26.0), by + bh * 0.5, f.len(10.0), ink);
    text(ui, f, Face::Medium, f.len(21.0), bx + f.wid(48.0), by + bh * 0.5 + f.len(7.0),
        ink, "Play Minecraft");
    if data.has_profile() {
        hit(hits, [bx, by, bw, bh], Act::Launch);
    }

    // The Online pill and the version chip, inside the hero's top-right corner.
    let pill_w = f.wid(96.0);
    let pill_h = f.len(38.0);
    let chip_w = f.wid(140.0);
    // Anchored to the hero's own right edge, not to a board x: the hero's width changed with the
    // screen's shape, and a fixed x put the two pills somewhere in the middle of the picture.
    let pill_x = r[0] + r[2] - f.wid(265.0);
    let pill_y = r[1] + f.len(d::H2_HERO_ONLINE[1]);
    // The Online pill says Online only when something has reported a population; otherwise it is
    // not drawn at all, rather than claiming a state nothing confirmed.
    if view.online.is_some() {
        ui.rounded(pill_x, pill_y, pill_w, pill_h, pill_h * 0.5, paint(d::H2_FIELD));
        let dot = f.len(5.0);
        ui.rounded(pill_x + f.wid(18.0), pill_y + pill_h * 0.5 - dot, dot * 2.0, dot * 2.0, dot, paint(d::H2_GREEN));
        text(ui, f, Face::Regular, f.len(16.0), pill_x + f.wid(34.0), pill_y + pill_h * 0.5 + f.len(6.0),
            paint_a(d::TEXT, 0.8), "Online");
    }

    let chip_x = r[0] + r[2] - f.wid(157.0);
    ui.rounded(chip_x, pill_y, chip_w, pill_h, pill_h * 0.5, paint(d::H2_FIELD));
    text(ui, f, Face::Medium, f.len(16.0), chip_x + f.wid(20.0), pill_y + pill_h * 0.5 + f.len(6.0),
        paint_a(d::TEXT, 0.85), &data.version);
    chevron_down(ui, f, chip_x + chip_w - f.wid(30.0), pill_y + pill_h * 0.5 - f.len(7.0), paint_a(d::TEXT, 0.6));
    hit(hits, [chip_x, pill_y, chip_w, pill_h], Act::Chip(0));
}

thread_local! {
    /// Which chip on the home screen has its list open, if any.
    static OPEN_CHIP: std::cell::Cell<Option<usize>> = const { std::cell::Cell::new(None) };
}

/// Opens a chip's list, or closes it when it is already the open one.
pub fn toggle_chip(index: usize) {
    CHIP_SCROLL.with(|c| c.set(0.0));
    let next = if OPEN_CHIP.with(|c| c.get()) == Some(index) { None } else { Some(index) };
    if next.is_some() {
        LAST_CHIP.with(|c| c.set(next));
    }
    OPEN_CHIP.with(|c| c.set(next));
}

/// Closes whatever list is open.
pub fn close_chip() {
    OPEN_CHIP.with(|c| c.set(None));
}

fn open_chip() -> Option<usize> {
    OPEN_CHIP.with(|c| c.get())
}

thread_local! {
    /// How far the open chip's list is scrolled.
    static CHIP_SCROLL: std::cell::Cell<f32> = const { std::cell::Cell::new(0.0) };
    static CHIP_MAX_SCROLL: std::cell::Cell<f32> = const { std::cell::Cell::new(0.0) };
    /// The shell's own clock: the frame time it last drew at, so motion can be time-based rather
    /// than per-frame, which keeps the same speed whatever the frame rate.
    static LAST_DRAW: std::cell::Cell<Option<std::time::Instant>> = const { std::cell::Cell::new(None) };
    /// How far open the chip's list is, and the update modal: 0 shut, 1 open.
    static CHIP_ANIM: std::cell::Cell<f32> = const { std::cell::Cell::new(0.0) };
    /// Which chip was open last, so a list that is closing knows which one it is.
    static LAST_CHIP: std::cell::Cell<Option<usize>> = const { std::cell::Cell::new(None) };
    static MODAL_ANIM: std::cell::Cell<f32> = const { std::cell::Cell::new(0.0) };
}

thread_local! {
    /// The frame's own time step, read once at the start of the draw. Reading the clock twice in one
    /// frame gave the second caller a near-zero step, which is why the update modal never crossed its
    /// visibility threshold on the home screen: the chip popup had already taken the frame's time.
    static FRAME_DT: std::cell::Cell<Option<f32>> = const { std::cell::Cell::new(None) };
}

/// Reads the frame's time step once. Called at the top of [`draw`].
fn begin_frame() {
    let dt = frame_dt();
    FRAME_DT.with(|c| c.set(Some(dt)));
}

/// The step this frame was given. Every animation in the frame uses this same number.
fn dt_this_frame() -> f32 {
    FRAME_DT.with(|c| c.get()).unwrap_or(0.016)
}

/// The time since the last draw, capped so a long pause does not jump an animation to its end.
fn frame_dt() -> f32 {
    let now = std::time::Instant::now();
    LAST_DRAW.with(|last| {
        let dt = last
            .get()
            .map(|t| now.duration_since(t).as_secs_f32().min(0.1))
            .unwrap_or(0.016);
        last.set(Some(now));
        dt
    })
}

/// Moves `cur` toward `target` at `rate` per second, so opening and closing take the same time
/// whatever the frame rate is.
fn approach(cur: f32, target: f32, dt: f32, rate: f32) -> f32 {
    let step = (dt * rate).clamp(0.0, 1.0);
    let next = cur + (target - cur) * step;
    if (next - target).abs() < 0.002 { target } else { next }
}

fn chip_scroll() -> f32 {
    CHIP_SCROLL.with(|c| c.get())
}

fn chip_closing() -> Option<usize> {
    LAST_CHIP.with(|c| c.get())
}

thread_local! {
    /// The version an update is ready for, when the launcher has one. The launcher has no update
    /// check yet, so this stays empty and the modal never appears: the component is here for the
    /// moment there is something real to say.
    static UPDATE_READY: std::cell::RefCell<Option<String>> = const { std::cell::RefCell::new(None) };
    /// The last version announced, kept while the modal closes.
    static LAST_VERSION: std::cell::RefCell<Option<String>> = const { std::cell::RefCell::new(None) };
}

/// Tells the shell an update is ready for `version`, or clears it with `None`.
pub fn set_update(version: Option<String>) {
    if let Some(v) = &version {
        LAST_VERSION.with(|l| *l.borrow_mut() = Some(v.clone()));
    }
    UPDATE_READY.with(|u| *u.borrow_mut() = version);
}

fn update_ready() -> Option<String> {
    UPDATE_READY.with(|u| u.borrow().clone())
}

/// Scrolls the open chip's list.
pub fn scroll_chip(dy: f32) {
    // Clamped at both ends, and the far end is whatever the list actually overflows by: scrolling
    // past it used to accumulate, so a list that was dragged too far then felt stuck on the way back.
    let max = CHIP_MAX_SCROLL.with(|m| m.get());
    CHIP_SCROLL.with(|c| c.set((c.get() + dy).clamp(0.0, max)));
}

/// Records how far the open chip's list can scroll this frame. The popup knows its own height; the
/// tap handler only knows the drag.
fn set_chip_max_scroll(dp: f32) {
    CHIP_MAX_SCROLL.with(|m| m.set(dp.max(0.0)));
}

fn home_chips(ui: &mut Ui, f: &Frame, view: &View<'_>, data: &HomeData, hits: &mut Vec<Hit>) {
    let profile = if view.profile.trim().is_empty() {
        "No profile".to_string()
    } else {
        view.profile.trim().to_string()
    };
    // The board's third chip is Allocated RAM, and the launcher has no such figure: nothing in it
    // allocates memory. Rather than print "Not set" on a first run, the chip reports the one number
    // about this profile the launcher really measures - how many mods are installed in it.
    let chips: [(&str, String); 3] = [
        ("Latest Version", data.version.clone()),
        ("Current Profile", profile),
        ("Mods in this profile", format!("{}", data.mods)),
    ];
    for (i, (label, value)) in chips.iter().enumerate() {
        let x = d::H2_CHIP_W.mul_add(i as f32, d::H2_CHIP_GAP.mul_add(i as f32, d::H2_NEWS_X));
        let r = f.rect(x, d::H2_CHIP_Y, d::H2_CHIP_W, d::H2_CHIP_H);
        let rad = f.len(10.0);
        ui.rounded(r[0], r[1], r[2], r[3], rad, paint(d::H2_PANEL));
        let mark = f.len(26.0);
        let mx = r[0] + f.wid(16.0);
        let my = r[1] + (r[3] - mark) * 0.5;
        chip_mark(ui, f, i, mx + mark * 0.5, my + mark * 0.5, f.len(8.0), paint_a(d::TEXT, 0.85));
        let lx = mx + mark + f.wid(12.0);
        // The label was 11 units at half alpha: at this density it read as dust above the value.
        // It is 14 units at 0.78, so it names the number it sits over without competing with it.
        text(ui, f, Face::Regular, f.len(14.0), lx, r[1] + f.len(26.0), paint_a(d::TEXT, 0.78), label);
        let value_fit = ui.fit_text(Face::SemiBold, f.len(17.0), value, r[2] - (lx - r[0]) - f.wid(44.0));
        text(ui, f, Face::SemiBold, f.len(17.0), lx, r[1] + f.len(46.0), paint(d::TEXT), &value_fit);
        // The chevron only on the chip that opens something: a chevron on a control that takes no
        // tap promises a list that is not there.
        if i == 1 {
            chevron_down(ui, f, r[0] + r[2] - f.wid(28.0), r[1] + r[3] * 0.5 - f.len(5.0), paint_a(d::TEXT, 0.55));
        }
        // Only the profile chip has a list to open. The other two report a value nothing in this
        // build can change, so they take no tap: a control that opens onto one useless row is worse
        // than one that does nothing.
        if i == 1 {
            hit(hits, r, Act::Chip(i));
        }
    }

    // The wide Play button. With no profile there is nothing to start, so it draws its disabled face
    // and takes no tap.
    let r = f.rect(d::H2_PLAY_X, d::H2_CHIP_Y, d::H2_PLAY_W, d::H2_CHIP_H);
    let label = "Play";
    let lw = ui.measure(Face::SemiBold, f.len(19.0), label);
    let group = lw + f.wid(20.0);
    let (face, ink) = if data.has_profile() {
        (paint(d::H2_VIOLET), paint(d::TEXT))
    } else {
        (paint_a(d::TEXT, 0.06), paint_a(d::TEXT, 0.35))
    };
    ui.rounded(r[0], r[1], r[2], r[3], f.len(10.0), face);
    if !data.has_profile() {
        ui.border(r[0], r[1], r[2], r[3], f.len(10.0), paint_a(d::TEXT, 0.08));
    }
    play_glyph(ui, r[0] + (r[2] - group) * 0.5 + f.wid(3.0), r[1] + r[3] * 0.5, f.len(9.0), ink);
    text(ui, f, Face::SemiBold, f.len(19.0), r[0] + (r[2] - group) * 0.5 + f.wid(20.0),
        r[1] + r[3] * 0.5 + f.len(7.0), ink, label);
    if data.has_profile() {
        hit(hits, r, Act::Launch);
    }
}

/// The open chip's list. It is a selection control: each row is its own action, the selected row is
/// marked, a long list is capped and scrolls, and it draws after the panels so nothing covers it.
fn chip_popup(ui: &mut Ui, f: &Frame, data: &HomeData, hits: &mut Vec<Hit>) {
    // Only the profile chip opens. Even if an index were set for another chip, there is no list to
    // draw for it.
    if chip_closing() != Some(1) {
        return;
    }
    let dt = dt_this_frame();
    let open_now = open_chip();
    let anim = CHIP_ANIM.with(|a| {
        let next = approach(a.get(), if open_now.is_some() { 1.0 } else { 0.0 }, dt, 16.0);
        a.set(next);
        next
    });
    // A list that is closing is still drawn, shrinking, until it is shut.
    if anim <= 0.01 {
        return;
    }
    let Some(open) = open_now.or_else(chip_closing) else { return };
    let items: Vec<String> = match open {
        0 => vec![data.version.clone()],
        1 => data.profiles.iter().map(|(n, _, _)| n.clone()).collect(),
        _ => vec!["Not set".to_string()],
    };
    if items.is_empty() {
        return;
    }
    let x = d::H2_CHIP_W.mul_add(open as f32, d::H2_CHIP_GAP.mul_add(open as f32, d::H2_NEWS_X));
    // The rows were 30 design units with 13-unit type, a third of the scale of the chips that open
    // them. They now match the chip's own type size, and each row is tall enough for its tap floor.
    let row_h = f.len(52.0);
    let pad = f.len(10.0);
    let max_h = f.len(240.0);
    let want_h = row_h * items.len() as f32 + pad * 2.0;
    let list_h = want_h.min(max_h) * anim;
    let top = f.y(d::H2_CHIP_Y + d::H2_CHIP_H + 6.0);
    let left = f.x(x);
    let width = f.wid(d::H2_CHIP_W);
    ui.rounded(left, top, width, list_h, f.len(10.0), paint(d::H2_PANEL));
    ui.border(left, top, width, list_h, f.len(10.0), paint_a(d::TEXT, 0.12));

    // The scroll offset is the popup's own, so a long profile list can be walked.
    // What the list can scroll by, in design units, so the tap handler can clamp its drag.
    set_chip_max_scroll((want_h - list_h).max(0.0) / f.sy);
    let offset = chip_scroll().min((want_h - list_h).max(0.0));
    ui.set_clip(Some([left, top, width, list_h]));
    for (i, item) in items.iter().enumerate() {
        let y = top + pad + i as f32 * row_h - offset;
        if y + row_h < top || y > top + list_h {
            continue;
        }
        let selected = if open == 1 { i == data.selected } else { i == 0 };
        if selected {
            ui.rounded(left + f.wid(4.0), y, width - f.wid(8.0), row_h - f.len(2.0), f.len(6.0),
                paint(d::H2_PILL_ACTIVE));
        }
        let fitted = ui.fit_text(Face::Regular, f.len(18.0), item, width - f.wid(30.0));
        text(ui, f, Face::Regular, f.len(18.0), left + f.wid(14.0), y + f.len(32.0),
            if selected { paint(d::TEXT) } else { paint_a(d::TEXT, 0.75) }, &fitted);
        // Only a list that is open takes taps: while it is closing it is still drawn, and a tap on
        // a row that is on its way out would pick something the player cannot see.
        if open_now.is_some() {
            hit(hits, [left + f.wid(4.0), y, width - f.wid(8.0), row_h - f.len(2.0)], Act::ChipPick(open, i));
        }
    }
    ui.set_clip(None);
}

fn home_news(ui: &mut Ui, f: &Frame, data: &HomeData, hits: &mut Vec<Hit>) {
    let r = f.rect(d::H2_NEWS_X, d::H2_PANEL_Y, d::H2_NEWS_W, d::H2_PANEL_H);
    let rad = f.len(d::H2_R);
    ui.rounded(r[0], r[1], r[2], r[3], rad, paint(d::H2_PANEL));
    ui.border(r[0], r[1], r[2], r[3], rad, paint_a(d::TEXT, 0.05));

    let head_base = r[1] + f.len(42.0);
    bolt(ui, f, r[0] + f.wid(34.0), head_base - f.len(7.0), f.len(7.0), paint(d::H2_VIOLET));
    text(ui, f, Face::SemiBold, f.len(19.0), r[0] + f.wid(52.0), head_base, paint(d::TEXT), "Latest News");
    let all = "View All";
    let aw = ui.measure(Face::Regular, f.len(16.0), all);
    let ax = r[0] + r[2] - f.wid(30.0) - aw;
    text(ui, f, Face::Regular, f.len(16.0), ax, head_base, paint_a(d::H2_VIOLET, 1.0), all);
    chevron_right(ui, f, ax + aw + f.wid(8.0), head_base - f.len(9.0), paint(d::H2_VIOLET));
    hit(hits, [ax - f.wid(10.0), head_base - f.len(22.0), aw + f.wid(34.0), f.len(34.0)], Act::NewsAll);

    // The newest real item: its picture if the feed has one, its headline, its summary and its date.
    let items = &data.news;
    // Measured on the 20:9 board: the picture starts 21 in from the panel's left and 49 down from
    // its top, is 524 wide and 328 tall, and the text column starts 26 after it.
    let body_top = r[1] + f.len(49.0);
    let thumb_w = f.wid(524.0);
    let thumb_h = f.len(328.0);
    // The feed carries a headline and a summary, not a picture, so the panel draws a plate where a
    // picture would be. It is drawn as a plate on purpose - a soft gradient in the panel's own tones
    // with the shell's mark small and centred - because a flat tinted rectangle reads as an image
    // that failed to load. No screenshot goes here, and nothing claims to be the article's picture.
    // With nothing in the feed there is no article, so there is no picture slot either: the plate is
    // drawn only when there is an item, and the empty state below is what the panel shows instead.
    if !items.is_empty() {
    ui.rounded(r[0] + f.wid(21.0), body_top, thumb_w, thumb_h, f.len(14.0), paint(d::H2_FIELD));
    let plate_inner = [
        r[0] + f.wid(21.0),
        body_top + f.len(14.0),
        thumb_w,
        thumb_h - f.len(28.0),
    ];
    ui.fill_gradient(
        plate_inner[0],
        plate_inner[1],
        plate_inner[2],
        plate_inner[3],
        crate::ha_launcher::client::ui_theme::GradientDirection::Vertical,
        paint_a(d::H2_VIOLET, 0.20),
        paint(d::H2_FIELD),
        None,
        24,
    );
    ui.border(r[0] + f.wid(21.0), body_top, thumb_w, thumb_h, f.len(14.0), paint_a(d::TEXT, 0.07));
    bolt(
        ui,
        f,
        r[0] + f.wid(21.0) + thumb_w * 0.5,
        body_top + thumb_h * 0.5,
        f.len(16.0),
        paint_a(d::TEXT, 0.16),
    );
    }
    let tx = r[0] + f.wid(21.0) + thumb_w + f.wid(26.0);
    let tw = (r[0] + r[2] - f.wid(30.0) - tx).max(f.wid(120.0));
    match items.first() {
        Some((title, summary)) => {
            // The headline sits against the middle of the picture, as the board has it, rather than
            // pinned to the picture's top edge.
            let mid = body_top + thumb_h * 0.5;
            let fitted = ui.fit_text(Face::SemiBold, f.len(26.0), title, tw);
            text(ui, f, Face::SemiBold, f.len(26.0), tx, mid - f.len(6.0), paint(d::TEXT), &fitted);
            let mut y = mid + f.len(28.0);
            for line in wrap_lines(ui, Face::Regular, f.len(17.0), summary, tw).iter().take(4) {
                text(ui, f, Face::Regular, f.len(17.0), tx, y, paint_a(d::TEXT, 0.6), line);
                y += f.len(26.0);
            }
            // The panel opens the article, but not over the link in its heading: that link is drawn
            // first and keeps its own tap.
            let link_top = r[1];
            hit(hits, [r[0], link_top + f.len(64.0), r[2], r[3] - f.len(64.0)], Act::News(0));
        }
        None => {
            // A designed empty state rather than a bare slab: the mark, the heading and the line
            // that says when something will appear.
            let cx = r[0] + r[2] * 0.5;
            let cy = body_top + f.len(120.0);
            bolt(ui, f, cx, cy, f.len(14.0), paint_a(d::H2_VIOLET, 0.9));
            let head = "No news yet";
            let hw = ui.measure(Face::SemiBold, f.len(26.0), head);
            text(ui, f, Face::SemiBold, f.len(26.0), cx - hw * 0.5, cy + f.len(56.0),
                paint(d::TEXT), head);
            let note = "Messages from the team appear here after the next start.";
            let nw = ui.measure(Face::Regular, f.len(19.0), note);
            text(ui, f, Face::Regular, f.len(19.0), cx - nw * 0.5, cy + f.len(88.0),
                paint_a(d::TEXT, 0.45), note);
        }
    }
}

fn home_profiles(ui: &mut Ui, f: &Frame, data: &HomeData, hits: &mut Vec<Hit>) {
    let r = f.rect(d::H2_PROFILES_X, d::H2_PANEL_Y, d::H2_PROFILES_W, d::H2_PANEL_H);
    let rad = f.len(d::H2_R);
    ui.rounded(r[0], r[1], r[2], r[3], rad, paint(d::H2_PANEL));
    ui.border(r[0], r[1], r[2], r[3], rad, paint_a(d::TEXT, 0.05));
    star(ui, f, r[0] + f.wid(34.0), r[1] + f.len(35.0), f.len(7.0), paint(d::H2_VIOLET));
    text(ui, f, Face::SemiBold, f.len(19.0), r[0] + f.wid(52.0), r[1] + f.len(42.0),
        paint(d::TEXT), "Popular Profiles");

    // The profiles the launcher really has, in the order it lists them. Nothing is invented: with no
    // profiles the panel says so.
    if data.profiles.is_empty() {
        text(ui, f, Face::Regular, f.len(18.0), r[0] + f.wid(30.0), r[1] + f.len(96.0),
            paint_a(d::TEXT, 0.5), "No profiles yet.");
        return;
    }
    let row_h = f.len(111.0);
    for (i, (name, note, tint)) in data.profiles.iter().take(3).enumerate() {
        let cy = r[1] + f.len(84.0) + i as f32 * row_h;
        let mark = f.len(38.0);
        // The row's own tint, which the launcher sets per profile, so two profiles never look alike.
        // Measured on the 20:9 board: the row's mark sits 34 in from the panel's left edge, the
        // name 12 after it, and the Play pill is 74 wide with 21 between it and the panel's right
        // edge. The row was laid out for the 723-wide panel; in a 921-wide one the old 86-wide pill
        // and 30-unit margins left the row loose.
        ui.rounded(r[0] + f.wid(34.0), cy, mark, mark, f.len(10.0), paint_a(d::TEXT, 0.07));
        ui.rounded(r[0] + f.wid(34.0) + f.len(6.0), cy + f.len(6.0), mark - f.len(12.0), mark - f.len(12.0),
            f.len(6.0), color::with_alpha(*tint, 0.85));
        let nx = r[0] + f.wid(34.0) + mark + f.wid(12.0);
        let pill_w = f.wid(74.0);
        let avail = (r[0] + r[2] - f.wid(21.0) - pill_w - f.wid(12.0) - nx).max(f.wid(60.0));
        let name = ui.fit_text(Face::Medium, f.len(19.0), name, avail);
        text(ui, f, Face::Medium, f.len(19.0), nx, cy + f.len(20.0), paint(d::TEXT), &name);
        let note = ui.fit_text(Face::Regular, f.len(14.0), note, avail);
        text(ui, f, Face::Regular, f.len(14.0), nx, cy + f.len(42.0), paint_a(d::TEXT, 0.5), &note);

        let ph = f.len(34.0);
        let px = r[0] + r[2] - f.wid(21.0) - pill_w;
        let py = cy + (mark - ph) * 0.5;
        ui.rounded(px, py, pill_w, ph, f.len(10.0), paint(d::H2_PILL_ACTIVE));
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
            // The grass block the sheet marks the version chip with: dirt body, grass on top.
            let _ = color;
            ui.rounded(cx - s, cy - s * 0.55, s * 2.0, s * 1.55, f.len(2.0), paint(d::H2_DIRT));
            ui.rounded(cx - s, cy - s, s * 2.0, s * 0.85, f.len(2.0), paint(d::H2_GRASS));
        }
        1 => {
            // The sheet's hexagon for the profile chip.
            hexagon(ui, f, cx, cy, s * 1.7, color);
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
    // The heading was drawn at 83.6 design units, which is nearly twice the board's size and ran
    // into whatever the page put under it. This is the board's size, with the subtitle under it and
    // the page content starting at ROW_TOP.
    text(ui, f, Face::SemiBold, f.len(44.0), f.x(d::LEFT), f.y(218.0), paint(d::TEXT), title);
    if !subtitle.is_empty() {
        text(ui, f, Face::Regular, f.len(d::T_BODY * TYPE_BOOST), f.x(d::LEFT), f.y(262.0),
            paint_a(d::TEXT, d::TEXT_DIM), subtitle);
    }
    if !action.is_empty() {
        let bw = f.wid(260.0);
        let bh = f.len(80.0);
        let bx = f.x(d::RIGHT) - bw;
        let by = f.y(140.0);
        // The shell's violet, not the design's lime accent: on the phone the Back button came out
        // olive green, which is not a colour the approved screen has anywhere.
        ui.rounded(bx, by, bw, bh, f.len(12.0), paint_a(d::H2_VIOLET, 0.22));
        ui.border(bx, by, bw, bh, f.len(12.0), paint(d::H2_VIOLET));
        let lw = ui.measure(Face::Medium, f.len(34.2), action);
        text(ui, f, Face::Medium, f.len(34.2), bx + (bw - lw) / 2.0, by + bh / 2.0 + f.len(6.0), paint(d::TEXT), action);
        return Some([bx, by, bw, bh]);
    }
    None
}

/// One plate holding `count` rows with hairlines between them, as the renders draw a list.
fn rows_plate(ui: &mut Ui, f: &Frame, count: usize) -> [f32; 4] {
    let h = ROW_H * count as f32;
    let r = f.rect(d::LEFT, ROW_TOP, d::RIGHT - d::LEFT, h);
    // The shell's own panel, not the old launcher's steel-blue card: on the phone every row of a
    // list came out as a bright blue slab that is nowhere in the approved palette.
    ui.rounded(r[0], r[1], r[2], r[3], f.len(18.0), paint(d::H2_PANEL));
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
    // The account line says what the launcher knows: a Microsoft sign-in when there is one, and
    // "Not signed in" when there is not, rather than always claiming a Microsoft account.
    let signed_in = !view.account.trim().is_empty();
    let subtitle = if signed_in { "Microsoft account" } else { "Not signed in" };
    if let Some(rect) = page_head(ui, f, "Profile", subtitle, "Sign out") {
        hit(hits, rect, Act::SignOut);
    }

    let r = f.rect(d::LEFT, ROW_TOP, d::RIGHT - d::LEFT, 320.0);
    ui.rounded(r[0], r[1], r[2], r[3], f.len(18.0), paint(d::CARD_TOP));
    ui.border(r[0], r[1], r[2], r[3], f.len(18.0), paint_a(d::TEXT, d::HAIRLINE));

    let side = f.len(120.0);
    let ax = r[0] + f.wid(30.0);
    let ay = r[1] + f.len(30.0);
    ui.rounded(ax, ay, side, side, f.len(16.0), paint_a(d::TEXT, 0.06));
    {
        // The player's own head, the same drawing the rail's account tile uses. With no name there
        // is no head to draw, so the tile stays empty rather than showing an invented letter.
        let name = view.account.trim();
        if !name.is_empty() {
            head(ui, ax, ay, side, name);
        }
    }
    text(ui, f, Face::SemiBold, f.len(49.4), ax + side + f.wid(22.0), r[1] + f.len(90.0),
        paint(d::TEXT), view.account);
    text(ui, f, Face::Regular, f.len(30.4), ax + side + f.wid(22.0), r[1] + f.len(146.0),
        paint_a(d::TEXT, d::TEXT_DIM),
        &format!("Rimefell Client {}", version_text()));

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
    // An empty server list used to draw an empty plate and nothing else, which reads as a page that
    // failed rather than a page with nothing on it yet.
    if rows == 0 {
        empty_state(
            ui,
            f,
            "No servers yet",
            "The server list has not reported anything in this build.",
        );
        return;
    }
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
    let cards = [
        ("Video Settings", "Rendering, resolution and performance", Glyph::Themes),
        ("Launcher Settings", "Theme customization, profiles, DPI scale and preferences", Glyph::Settings),
        ("Controls", "HUD touch layout, buttons, sensitivity and profiles", Glyph::Mods),
        ("Experimental Stuff", "Unstable features. We put the weird stuff here.", Glyph::Cosmetics),
        ("Diagnostics", "Logs, device info and troubleshooting", Glyph::News),
        ("Account", "Microsoft and Xbox sign-in", Glyph::Profile),
    ];
    // A card's own page: its rows, with Back where the heading's action was. The rows run the
    // launcher's real controls, so the card opens the chooser or toggle the setting already has.
    let open = SETTINGS_CARD.with(|c| c.get());
    if open > 0 && open <= cards.len() {
        let (name, note, _) = cards[open - 1];
        if let Some(rect) = page_head(ui, f, name, note, "Back") {
            hit(hits, rect, Act::SettingsBack);
        }
        let rows = settings_rows(open - 1);
        // Six rows at the list height ran past the bottom of the screen and under the footer links.
        // A settings row carries a title and a note, so it has its own, shorter height, and the six
        // of them end well above the footer.
        const SETTING_ROW: f32 = 104.0;
        if rows.is_empty() {
            empty_state(ui, f, "Nothing here yet", "This card has no settings in this build.");
        } else {
            let shown = rows.len().min(6);
            let plate = f.rect(d::LEFT, ROW_TOP, d::RIGHT - d::LEFT, SETTING_ROW * shown as f32);
            ui.rounded(plate[0], plate[1], plate[2], plate[3], f.len(18.0), paint(d::H2_PANEL));
            ui.border(plate[0], plate[1], plate[2], plate[3], f.len(18.0), paint_a(d::TEXT, d::HAIRLINE));
            for i in 1..shown {
                let y = f.y(ROW_TOP + SETTING_ROW * i as f32);
                ui.fill(plate[0] + f.wid(24.0), y, plate[2] - f.wid(48.0), f.rule(), paint_a(d::TEXT, 0.07));
            }
            for (i, (title, row_note, _)) in rows.iter().take(shown).enumerate() {
                let r = f.rect(d::LEFT, ROW_TOP + SETTING_ROW * i as f32, d::RIGHT - d::LEFT, SETTING_ROW);
                // The note sat on its own title: the two lines were 23 units apart with a 38-unit
                // title. The title is now the row's first line and the note has its own band.
                text(ui, f, Face::Medium, f.len(32.0), r[0] + f.wid(26.0), r[1] + f.len(42.0),
                    paint(d::TEXT), title);
                text(ui, f, Face::Regular, f.len(24.0), r[0] + f.wid(26.0), r[1] + f.len(74.0),
                    paint_a(d::TEXT, d::TEXT_FAINT), row_note);
                chevron_right(ui, f, r[0] + r[2] - f.wid(30.0), r[1] + r[3] / 2.0,
                    paint_a(d::TEXT, d::TEXT_DIM));
                hit(hits, r, Act::SettingsRow(open - 1, i));
            }
        }
        footer_buttons(ui, f, hits);
        return;
    }
    if let Some(rect) = page_head(ui, f, "Settings", "Everything for the launcher and the game", "Reset") {
        hit(hits, rect, Act::PageAction);
    }
    let gap_x = 23.0;
    let gap_y = 19.0;
    let w = (d::RIGHT - d::LEFT - gap_x) / 2.0;
    let top = ROW_TOP;
    let h = 135.0;
    for (i, (name, note, glyph_kind)) in cards.iter().enumerate() {
        let x = d::LEFT + (i % 2) as f32 * (w + gap_x);
        let y = top + (i / 2) as f32 * (h + gap_y);
        let r = f.rect(x, y, w, h);
        ui.rounded(r[0], r[1], r[2], r[3], f.len(18.0), paint(d::H2_PANEL));
        ui.border(r[0], r[1], r[2], r[3], f.len(18.0), paint_a(d::TEXT, d::HAIRLINE));
        settings_glyph(ui, f, i, r[0] + f.wid(92.0), r[1] + r[3] / 2.0, f.len(11.0),
            paint_a(d::TEXT, d::TEXT_DIM));
        let _ = glyph_kind;
        ui.fill(r[0] + f.wid(170.0), r[1] + f.len(30.0), f.rule(), r[3] - f.len(30.0),
            paint_a(d::TEXT, d::HAIRLINE));
        // The note sat 26 units under a 41.8-unit title, so the title's descenders ran into the
        // note's caps and the two lines read as one smudged block. The note now has 34 units of
        // its own: 4.6 units of daylight between the title's lowest ink and the note's tallest.
        text(ui, f, Face::Medium, f.len(41.8), r[0] + f.wid(201.0), r[1] + f.len(62.0), paint(d::TEXT), name);
        text(ui, f, Face::Regular, f.len(30.4), r[0] + f.wid(201.0), r[1] + f.len(96.0),
            paint_a(d::TEXT, d::TEXT_DIM), note);
        hit(hits, r, Act::SettingsCard(i));
    }

    footer_buttons(ui, f, hits);
}

/// The three links at the foot of Settings: the team's news, the Discord and the repository.
fn footer_buttons(ui: &mut Ui, f: &Frame, hits: &mut Vec<Hit>) {
    let buttons = ["News", "Discord", "GitHub"];
    let mut bx = f.x(d::RIGHT);
    for (i, label) in buttons.iter().enumerate().rev() {
        // The label was drawn at nearly twice the width of the box it sat in, so the three ran into
        // each other and read as one word. The box now fits its own label, and the type is the
        // footer's own size rather than the page heading's.
        let size = f.len(26.0);
        let bw = ui.measure(Face::Medium, size, label) + f.wid(56.0);
        let bh = f.len(56.0);
        bx -= bw;
        let by = f.y(d::DESIGN_H - 96.0);
        ui.rounded(bx, by, bw, bh, f.len(12.0), paint_a(d::TEXT, d::TILE_FILL));
        ui.border(bx, by, bw, bh, f.len(12.0), paint_a(d::TEXT, d::TILE_LINE));
        let lw = ui.measure(Face::Medium, size, label);
        text(ui, f, Face::Medium, size, bx + (bw - lw) / 2.0, by + bh / 2.0 + f.len(6.0),
            paint_a(d::TEXT, d::TEXT_DIM), label);
        hit(hits, [bx, by, bw, bh], Act::Footer(i));
        bx -= f.wid(14.0);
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
    // The body was drawn into a fixed 200-unit box, so a topic with more text than that ran off the
    // page. The box is the page's remaining height and the text is clipped to it.
    let body_top = ROW_TOP + ROW_H + 24.0;
    let text_rect = f.rect(d::LEFT, body_top, d::RIGHT - d::LEFT, d::DESIGN_H - body_top - 24.0);
    let size = f.len(d::T_BODY * TYPE_BOOST);
    ui.set_clip(Some(text_rect));
    let mut y = text_rect[1] + f.len(24.0);
    for line in wrap_lines(ui, Face::Regular, size, body, text_rect[2] - f.wid(40.0)) {
        text(ui, f, Face::Regular, size, text_rect[0] + f.wid(20.0), y, paint_a(d::TEXT, 0.86), &line);
        y += size * 1.45;
    }
    ui.set_clip(None);
}

/// Splits `body` into lines that fit `max_w` at this face and size, so a paragraph reads as a block
/// of text instead of running off the page.
fn wrap_lines(ui: &Ui, face: Face, size: f32, body: &str, max_w: f32) -> Vec<String> {
    let mut lines = Vec::new();
    let mut line = String::new();
    for word in body.split_whitespace() {
        // A single word wider than the line - a path, a URL - used to be kept whole and drawn past
        // the edge. It is cut into pieces that fit instead.
        if ui.measure(face, size, word) > max_w {
            if !line.is_empty() {
                lines.push(std::mem::take(&mut line));
            }
            let mut piece = String::new();
            for ch in word.chars() {
                let mut next = piece.clone();
                next.push(ch);
                if ui.measure(face, size, &next) > max_w && !piece.is_empty() {
                    lines.push(std::mem::take(&mut piece));
                }
                piece.push(ch);
            }
            line = piece;
            continue;
        }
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
    // The stories the client actually has. The first version of this page drew six invented cards
    // ("Advent Calendar", "Winter cosmetics", a store offer) and an invented unread count, which is
    // the one thing a news page must never do: it would be telling the player about releases and
    // offers that do not exist.
    let news = news_items();
    let count = news.len();
    let note = if count == 0 {
        "Nothing to report".to_string()
    } else if count == 1 {
        "1 story".to_string()
    } else {
        format!("{count} stories")
    };
    let _ = page_head(ui, f, "Latest News", &note, "");
    if news.is_empty() {
        empty_state(
            ui,
            f,
            "No news yet",
            "Nothing has been posted that this build knows about.",
        );
        return;
    }
    for (i, (title, line)) in news.iter().enumerate() {
        let x = d::LEFT + (i % 3) as f32 * (d::CARD_W + d::CARD_GAP);
        let y = d::CARD_Y + (i / 3) as f32 * (d::CARD_H + d::CARD_ROW_GAP);
        let r = f.rect(x, y, d::CARD_W, d::CARD_H);
        card(ui, f, r, title, line, None);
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
    let r = f.rect(d::LEFT, ROW_TOP, w, 214.0);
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
        let r = f.rect(d::LEFT, ROW_TOP, d::RIGHT - d::LEFT, 180.0);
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
    // The render's rail marks are drawn at a heavier weight than the first pass used: at 26 dp the
    // old 0.22 stroke thinned to a hairline on a phone and read as a broken outline.
    let t = (s * 0.30).max(2.0);
    match kind {
        // The render's six are solid marks, not outlines. Home is a house: a stepped roof over a
        // solid body, drawn from bars so it stays crisp at 26 dp.
        Glyph::Home => {
            let body = s * 0.9;
            ui.fill(cx - body * 0.5, cy - s * 0.05, body, s * 0.85, color);
            for i in 0..4 {
                let w = body * (0.62 + i as f32 * 0.13);
                let y = cy - s * 0.05 - (i as f32 + 1.0) * t;
                ui.fill(cx - w * 0.5, y, w, t * 1.05, color);
            }
        }
        // A newspaper card, the way the board draws it: a filled tile with a tall column on the
        // left and two short rows on the right cut out of it. The cut-outs are drawn in the rail's
        // own colour, so they read as holes rather than as more ink.
        Glyph::News => {
            let side = s * 1.3;
            let x = cx - side * 0.5;
            let y = cy - side * 0.5;
            ui.rounded(x, y, side, side, f.len(5.0), color);
            let bg = paint(d::RAIL);
            ui.rounded(x + side * 0.18, y + side * 0.18, side * 0.22, side * 0.64, f.len(2.0), bg);
            for i in 0..2 {
                let ry = y + side * 0.2 + i as f32 * side * 0.3;
                ui.rounded(x + side * 0.46, ry, side * 0.36, side * 0.18, f.len(2.0), bg);
            }
        }
        // A solid play triangle, the second mark in the render's rail. Drawn from thin columns
        // whose heights follow the slope continuously, so the edge is straight instead of stepped.
        Glyph::Instances => {
            let cols = 48;
            let step = s * 1.15 / cols as f32;
            for i in 0..cols {
                let k = i as f32 / (cols as f32 - 1.0);
                let hh = s * 1.2 * (1.0 - k);
                ui.fill(cx - s * 0.6 + i as f32 * step, cy - hh * 0.5, step + 0.6, hh.max(0.8), color);
            }
        }
        // The render's fourth mark is a gear drawn as an outline, so this one stays an outline: a
        // ring with eight teeth around it.
        Glyph::Mods => {
            ui.border(cx - s * 0.55, cy - s * 0.55, s * 1.1, s * 1.1, s * 0.55, color);
            for i in 0..8 {
                let a = i as f32 * std::f32::consts::FRAC_PI_4;
                ui.fill(cx + a.cos() * s * 0.82 - t * 0.6, cy + a.sin() * s * 0.82 - t * 0.6, t * 1.2, t * 1.2, color);
            }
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
            ui.border(cx - s, cy - s * 0.7, s * 2.0, s * 1.4, f.len(3.0), color);
            ui.border(cx - s * 0.35, cy - s * 0.35, s * 0.7, s * 0.7, s * 0.35, color);
        }
        Glyph::Servers => {
            for i in 0..2 {
                let y = cy - s * 0.75 + i as f32 * s * 0.85;
                ui.border(cx - s, y, s * 2.0, s * 0.6, f.len(3.0), color);
                ui.fill(cx + s * 0.5, y + s * 0.22, t, t, color);
            }
        }
        // A solid person: head and shoulders, the third mark in the render.
        Glyph::Profile => {
            let r = s * 0.42;
            ui.rounded(cx - r, cy - s * 0.95, r * 2.0, r * 2.0, r, color);
            ui.rounded(cx - s * 0.9, cy + s * 0.1, s * 1.8, s * 0.8, s * 0.38, color);
        }
        Glyph::Store => {
            ui.fill(cx - s, cy - s * 0.4, s * 2.0, s * 1.3, color);
            ui.fill(cx - s * 0.45, cy - s, s * 0.9, t, color);
        }
        // A four-point star: four triangles meeting at the centre, so the edges curve in the way the
        // board draws them. Two crossed bars read as a plus sign, not a star.
        Glyph::Settings => {
            let steps = 10;
            for i in 0..steps {
                let k = i as f32 / (steps as f32 - 1.0);
                let w = s * 0.34 * k;
                let band = s / steps as f32 + 0.4;
                let d = s * (1.0 - k);
                ui.fill(cx - w, cy - d - band, w * 2.0, band, color);
                ui.fill(cx - w, cy + d, w * 2.0, band, color);
                ui.fill(cx - d - band, cy - w, band, w * 2.0, color);
                ui.fill(cx + d, cy - w, band, w * 2.0, color);
            }
        }
        Glyph::Help => {
            ui.border(cx - s * 0.8, cy - s * 0.8, s * 1.6, s * 1.6, s * 0.8, color);
            ui.fill(cx - t / 2.0, cy - t / 2.0, t, t, color);
        }
    }
}

/// The game version this build runs, from the one place the launcher states it. The frame renderer
/// has no `browser` module, so it repeats the constant: a render only labels a chip with it.
fn game_version() -> &'static str {
    #[cfg(target_os = "android")]
    {
        crate::ha_launcher::browser::GAME
    }
    #[cfg(not(target_os = "android"))]
    {
        "26.3"
    }
}

/// The client's version, from the one place the launcher states it. The frame renderer has no
/// launcher around it, so it names itself rather than printing a version it was not built with.
fn version_text() -> &'static str {
    #[cfg(target_os = "android")]
    {
        crate::ha_launcher::backend::VERSION
    }
    #[cfg(not(target_os = "android"))]
    {
        "render"
    }
}

/// The account's head: the real 8x8 skin face on the phone, a plain tile where that lookup is not
/// compiled in (the frame renderer's host build). One shape either way, so a screen never changes
/// layout between the app and its render.
fn head(ui: &mut Ui, x: f32, y: f32, size: f32, name: &str) {
    #[cfg(target_os = "android")]
    {
        ui.avatar_head_2d(x, y, size, name);
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = name;
        let radius = size * 0.30;
        ui.rounded(x, y, size, size, radius, paint(d::H2_FIELD));
        ui.border(x, y, size, size, radius, paint_a(d::TEXT, 0.10));
    }
}

/// The news bolt: the sheet's lightning mark before "Latest News".
fn bolt(ui: &mut Ui, f: &Frame, cx: f32, cy: f32, s: f32, color: u32) {
    segment(ui, cx + s * 0.3, cy - s, cx - s * 0.4, cy + s * 0.1, f.len(2.0), color);
    segment(ui, cx - s * 0.4, cy + s * 0.1, cx + s * 0.2, cy + s * 0.1, f.len(2.0), color);
    segment(ui, cx + s * 0.2, cy + s * 0.1, cx - s * 0.3, cy + s, f.len(2.0), color);
}

/// The star before "Popular Profiles".
fn star(ui: &mut Ui, f: &Frame, cx: f32, cy: f32, s: f32, color: u32) {
    let mut prev = (cx, cy - s);
    for i in 1..=10 {
        let a = -std::f32::consts::FRAC_PI_2 + (i as f32 / 10.0) * std::f32::consts::TAU;
        let r = if i % 2 == 0 { s * 0.45 } else { s };
        let next = (cx + r * a.cos(), cy + r * a.sin());
        segment(ui, prev.0, prev.1, next.0, next.1, f.len(1.8), color);
        prev = next;
    }
}

/// The approved update modal: a dimmed page, one panel, the kicker, the title, the body and two
/// buttons. It is drawn only when the launcher reports a real update, and returns whether it drew.
fn update_modal(ui: &mut Ui, f: &Frame, hits: &mut Vec<Hit>) -> bool {
    let dt = dt_this_frame();
    let ready = update_ready();
    let anim = MODAL_ANIM.with(|a| {
        let next = approach(a.get(), if ready.is_some() { 1.0 } else { 0.0 }, dt, 14.0);
        a.set(next);
        next
    });
    if anim <= 0.01 {
        return false;
    }
    let version = match ready {
        Some(v) => v,
        // Closing: the words stay until the panel has gone.
        None => LAST_VERSION.with(|v| v.borrow().clone()).unwrap_or_default(),
    };
    let safe = SCREEN.with(|s| s.get());
    ui.fill(safe[0], safe[1], safe[2], safe[3], paint_a(d::H2_PAGE, 0.86 * anim));

    // It grows into place rather than appearing at full size.
    let w = f.wid(640.0) * (0.92 + 0.08 * anim);
    let h = f.len(300.0) * (0.92 + 0.08 * anim);
    let cx = f.x(d::DESIGN_W * 0.5) - w * 0.5;
    let cy = f.y(d::DESIGN_H * 0.5) - h * 0.5;
    ui.rounded(cx, cy, w, h, f.len(22.0), paint(d::H2_PANEL));
    ui.border(cx, cy, w, h, f.len(22.0), paint_a(d::TEXT, 0.10));

    bolt(ui, f, cx + f.wid(40.0), cy + f.len(48.0), f.len(7.0), paint(d::H2_VIOLET));
    text(ui, f, Face::Medium, f.len(12.0), cx + f.wid(58.0), cy + f.len(52.0),
        paint(d::H2_VIOLET), "UPDATE READY");
    let title = format!("Minecraft {version} is ready");
    let fitted = ui.fit_text(Face::SemiBold, f.len(26.0), &title, w - f.wid(80.0));
    text(ui, f, Face::SemiBold, f.len(26.0), cx + f.wid(40.0), cy + f.len(100.0), paint(d::TEXT), &fitted);
    let body = "Close the game to install the update, then launch again. Your profiles and mods stay as they are.";
    let mut y = cy + f.len(140.0);
    for line in wrap_lines(ui, Face::Regular, f.len(16.0), body, w - f.wid(80.0)).iter().take(3) {
        text(ui, f, Face::Regular, f.len(16.0), cx + f.wid(40.0), y, paint_a(d::TEXT, 0.65), line);
        y += f.len(24.0);
    }

    let bh = f.len(44.0);
    let bw = f.wid(150.0);
    let by = cy + h - f.len(30.0) - bh;
    let later = [cx + w - f.wid(40.0) - bw * 2.0 - f.wid(12.0), by, bw, bh];
    let now = [cx + w - f.wid(40.0) - bw, by, bw, bh];
    ui.rounded(later[0], later[1], later[2], later[3], f.len(10.0), paint_a(d::TEXT, 0.06));
    let ll = ui.measure(Face::Medium, f.len(16.0), "Not now");
    text(ui, f, Face::Medium, f.len(16.0), later[0] + (bw - ll) * 0.5, by + bh * 0.5 + f.len(6.0),
        paint_a(d::TEXT, 0.8), "Not now");
    hit(hits, later, Act::UpdateLater);
    ui.rounded(now[0], now[1], now[2], now[3], f.len(10.0), paint(d::H2_VIOLET));
    let nl = ui.measure(Face::Medium, f.len(16.0), "Update");
    text(ui, f, Face::Medium, f.len(16.0), now[0] + (bw - nl) * 0.5, by + bh * 0.5 + f.len(6.0),
        paint(d::TEXT), "Update");
    hit(hits, now, Act::UpdateNow);
    true
}
