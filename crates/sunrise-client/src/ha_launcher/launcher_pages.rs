use super::*;
use crate::ha_launcher::catalog::SettingsCategory;
use crate::ha_launcher::client::{
    android_display::DisplayOption,
    osk::Output,
    ui_theme::{Icon, color, GradientDirection},
};
#[path = "display_settings.rs"]
mod display_settings;
use crate::ha_launcher::game::Renderer;
use std::sync::atomic::Ordering;
use winit::{
    event::{KeyEvent, Touch},
    keyboard::{KeyCode, PhysicalKey},
};

thread_local! {
    /// Set when the Rimefell shell panicked while drawing a frame. From then on the launcher draws
    /// its original pages instead: a launcher that fails to draw is worse than an old-looking one.
    static SHELL_BROKEN: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// Why the shell was switched off, so the frame can say so instead of the new screen silently
    /// turning into the old one.
    static SHELL_ERROR: std::cell::RefCell<Option<String>> = const { std::cell::RefCell::new(None) };
    static ACTIVE_SLIDER_DRAG: std::cell::Cell<Option<(Action, f32, f32)>> = const { std::cell::Cell::new(None) };
    static SLIDER_TRACK_TARGETS: std::cell::RefCell<Vec<([f32; 4], Action, f32, f32)>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// Clears the shell's cached lists so the next frame reads them again. Called whenever a profile is
/// created, switched, renamed or deleted, and whenever a mod is installed or removed: a list that
/// lags two seconds behind the tap reads as a launcher that ignored it.
pub(crate) fn invalidate_shell_lists() {
    // Cleared, not rebuilt: the next draw builds it once and the worker takes over from there.
    if let Ok(mut slot) = shell_snapshot().lock() {
        *slot = None;
    }
}

/// The shell's filesystem-backed lists: the profiles, the mods installed in the one that is open,
/// and the screenshots in the game folder.
#[derive(Clone)]
struct ShellSnapshot {
    profile: u32,
    home: std::path::PathBuf,
    instances: Vec<crate::ha_launcher::rimefell_ui::ListRow>,
    mods: Vec<crate::ha_launcher::rimefell_ui::ListRow>,
    shots: Vec<String>,
}

fn shell_snapshot() -> &'static std::sync::Mutex<Option<ShellSnapshot>> {
    static SNAPSHOT: std::sync::OnceLock<std::sync::Mutex<Option<ShellSnapshot>>> =
        std::sync::OnceLock::new();
    SNAPSHOT.get_or_init(|| std::sync::Mutex::new(None))
}

fn shell_wanted() -> &'static std::sync::Mutex<(u32, std::path::PathBuf, std::path::PathBuf)> {
    static WANTED: std::sync::OnceLock<std::sync::Mutex<(u32, std::path::PathBuf, std::path::PathBuf)>> =
        std::sync::OnceLock::new();
    WANTED.get_or_init(|| std::sync::Mutex::new((0, std::path::PathBuf::new(), std::path::PathBuf::new())))
}

fn publish_shell_snapshot(snapshot: ShellSnapshot) {
    if let Ok(mut slot) = shell_snapshot().lock() {
        *slot = Some(snapshot);
    }
}

fn shell_snapshot_matching(profile: u32, home: &std::path::Path) -> Option<ShellSnapshot> {
    let guard = shell_snapshot().lock().ok()?;
    guard
        .as_ref()
        .filter(|s| s.profile == profile && s.home.as_path() == home)
        .cloned()
}

/// The filesystem work, on whatever thread calls it. Nothing here touches the UI.
fn build_shell_snapshot(
    profile: u32,
    home: &std::path::Path,
    game_home: &std::path::Path,
) -> ShellSnapshot {
    let mut instances: Vec<crate::ha_launcher::rimefell_ui::ListRow> = Vec::new();
    {
        let mut ids = vec![0u32];
        ids.extend(
            std::fs::read_dir(home.join("profiles"))
                .into_iter()
                .flatten()
                .flatten()
                .filter(|e| e.path().is_dir())
                .filter_map(|e| {
                    e.file_name()
                        .to_str()?
                        .strip_prefix("profile-")?
                        .parse::<u32>()
                        .ok()
                }),
        );
        ids.sort_unstable();
        ids.dedup();
        const TINTS: [u32; 4] = [0x3DDC84, 0x3FA9F5, 0xF5A623, 0xE05B5B];
        for (n, id) in ids.into_iter().enumerate() {
            // to_path_buf, not clone: `home` is a &Path here, and cloning a reference gives another
            // reference, which does not match the PathBuf the other arm builds.
            let home = if id == 0 {
                home.to_path_buf()
            } else {
                home.join("profiles").join(format!("profile-{id}"))
            };
            let mods = crate::ha_launcher::rimefell_servers::installed(&home)
                .iter()
                .filter(|e| e.kind == crate::ha_launcher::browser::Kind::Mod)
                .count();
            // Profile 0 is the game folder itself and the launcher calls it Default everywhere
            // else; the panel said "Profile 1" and "the game folder", which reads as a placeholder.
            instances.push(crate::ha_launcher::rimefell_ui::ListRow {
                name: if id == 0 { "Default".to_string() } else { format!("Profile {}", id + 1) },
                note: match (id, mods) {
                    (0, 0) => "No mods yet · saves and settings".to_string(),
                    (0, n) => format!("{n} mods · saves and settings"),
                    (_, 0) => "No mods yet · its own saves".to_string(),
                    (_, n) => format!("{n} mods · its own saves"),
                },
                badge: None,
                on: None,
                tint: TINTS[n % TINTS.len()],
            });
        }
    }
    let mods: Vec<crate::ha_launcher::rimefell_ui::ListRow> =
        crate::ha_launcher::rimefell_servers::installed(game_home)
        .into_iter()
        .filter(|e| e.kind == crate::ha_launcher::browser::Kind::Mod)
        .map(|e| crate::ha_launcher::rimefell_ui::ListRow {
            name: e.title.clone(),
            note: if e.version.is_empty() {
                e.file.clone()
            } else {
                format!("{} · {}", e.version, e.file)
            },
            badge: e.verdict.clone(),
            on: Some(true),
            tint: 0x3DDC84,
        })
        .collect();
    ShellSnapshot {
        profile,
        home: home.to_path_buf(),
        instances,
        mods,
        shots: crate::ha_launcher::rimefell_servers::screenshots(game_home),
    }
}

/// Starts the worker that rebuilds the snapshot every two seconds, and tells it which profile and
/// home the shell is drawing. Safe to call every frame: the thread is started once.
fn ensure_shell_worker(profile: u32, home: std::path::PathBuf, game_home: std::path::PathBuf) {
    if let Ok(mut wanted) = shell_wanted().lock() {
        *wanted = (profile, home, game_home);
    }
    static START: std::sync::Once = std::sync::Once::new();
    START.call_once(|| {
        std::thread::spawn(|| loop {
            std::thread::sleep(std::time::Duration::from_secs(2));
            let want = shell_wanted().lock().ok().map(|w| w.clone());
            if let Some((profile, home, game_home)) = want
                && !home.as_os_str().is_empty()
            {
                let built = build_shell_snapshot(profile, &home, &game_home);
                publish_shell_snapshot(built);
            }
        });
    });
}

/// Centralized dynamic theme accessors backed by `crate::ha_launcher::client::ui_theme::active_theme()`.
#[inline]
fn my3_bg() -> u32 {
    crate::ha_launcher::client::ui_theme::active_theme().bg_solid
}
#[inline]
fn my3_surface() -> u32 {
    crate::ha_launcher::client::ui_theme::active_theme().surface
}
#[inline]
fn my3_card_bg() -> u32 {
    crate::ha_launcher::client::ui_theme::active_theme().surface_dim
}
#[inline]
fn my3_card_border() -> u32 {
    crate::ha_launcher::client::ui_theme::active_theme().border
}
#[inline]
fn my3_surface_high() -> u32 {
    crate::ha_launcher::client::ui_theme::active_theme().surface_bright
}
#[inline]
fn my3_border() -> u32 {
    crate::ha_launcher::client::ui_theme::active_theme().border
}
#[inline]
fn my3_nav_active() -> u32 {
    crate::ha_launcher::client::ui_theme::active_theme().surface_selected
}
#[inline]
fn my3_accent() -> u32 {
    crate::ha_launcher::client::ui_theme::active_theme().accent
}
#[inline]
fn my3_accent_soft() -> u32 {
    crate::ha_launcher::client::ui_theme::active_theme().accent_soft
}

/// The approved background picture, painted behind the default pages.
///
/// One path for every surface, so a phone held wide (about 2.23:1, which is how this launcher runs
/// on his phone), a phone held tall (9:20), a tablet and a desktop window all get the same
/// background. The picture is drawn whole, centred and unmodified, scaled to fit inside the
/// surface; the rest of the surface is the picture's own blurred copy stretched to fill it, so there
/// is never a bar, a letterbox or a stretched picture. One scrim over the whole composition keeps the
/// pages' light text readable on top of it.
///
/// Measured, not assumed, on this picture: it is far brighter than the old plate (snow field and
/// starfield), so the scrim is doing real work. With 140/255 over the composition the worst 16x16 px
/// block of the result sits at 0.0276 linear luminance on the wide surface and 0.0203 on the tall
/// one, which puts the pages' muted text (0xA39BBF, luminance 0.350) at 5.15:1 and 5.69:1
/// respectively, and primary text far above that. Nothing about text, layout or colour changed.
///
/// Both pictures decode once and live in `rimefell_assets`' cache, so a frame costs two textured
/// quads and one scrim, never a PNG decode. False when a picture is missing or would not decode, so
/// the caller paints the theme's own background instead of leaving a black screen.
pub(crate) fn draw_rimefell_background(ui: &mut Ui, w: f32, h: f32) -> bool {
    if !paint_stretched(ui, "bg-blur", w, h) || !paint_contained(ui, "bg", w, h) {
        return false;
    }
    ui.fill(0.0, 0.0, w, h, crate::ha_launcher::client::hud::rgba(2, 4, 8, 140));
    true
}

/// Registers one of the launcher's own pictures with the atlas, once, and says whether it is there.
///
/// These are standalone GPU textures, not entries in the atlas's shared 2048x1024 UI region: the
/// picture keeps its full 1680x1028 and its own linear-filtered sampler, so the background is sharp
/// rather than blocky, and the region keeps all of its room for text and corner masks. The atlas
/// holds the texture for as long as it lives; a rebuilt atlas forgets it and this registers it
/// again.
fn ensure_picture(atlas: &crate::ha_launcher::client::hud::HudAtlas, key: &'static str) -> bool {
    let name = match key {
        "bg" => "rimefell/bg",
        "bg-blur" => "rimefell/bg-blur",
        "card" => "rimefell/card",
        _ => return false,
    };
    if atlas.has_picture(name) {
        return true;
    }
    let Some(picture) = crate::ha_launcher::rimefell_assets::full(key) else {
        return false;
    };
    atlas.put_picture(
        name,
        picture.width,
        picture.height,
        picture.rgba,
        crate::ha_launcher::client::hud::TextureFlags {
            // A photograph: sampled linearly, clamped at the edges.
            blur: true,
            clamp: true,
        },
    );
    true
}

/// One of the launcher's own pictures, drawn at its own resolution through the batch's standalone
/// picture path (`HudBatch::picture`), which uploads it once and samples it linearly.
fn paint_picture(ui: &mut Ui, key: &'static str, x: f32, y: f32, dw: f32, dh: f32) -> bool {
    let name = match key {
        "bg" => "rimefell/bg",
        "bg-blur" => "rimefell/bg-blur",
        "card" => "rimefell/card",
        _ => return false,
    };
    let atlas = ui.atlas;
    if !ensure_picture(atlas, key) {
        return false;
    }
    // `Ui` works in dp; the batch works in GUI pixels, and `Ui` itself converts with
    // `px_x(v) = (v * density).round()` (android_control_theme.rs:930). The picture has to land on
    // the same grid as the fills drawn around it, so it converts the same way.
    let k = ui.density;
    let batch = &mut *ui.batch;
    batch.picture(atlas, name, x * k, y * k, dw * k, dh * k, u32::MAX);
    true
}

/// The picture's blurred copy, stretched over the whole surface: the filled bands beside the plate.
fn paint_stretched(ui: &mut Ui, key: &'static str, w: f32, h: f32) -> bool {
    paint_picture(ui, key, 0.0, 0.0, w, h)
}

/// The picture itself, whole, centred and unscaled apart from the fit, inside the surface.
fn paint_contained(ui: &mut Ui, key: &'static str, w: f32, h: f32) -> bool {
    let Some((pw, ph)) = crate::ha_launcher::rimefell_assets::size(key) else {
        return false;
    };
    let scale = (w / pw as f32).min(h / ph as f32);
    let (dw, dh) = (pw as f32 * scale, ph as f32 * scale);
    let (dx, dy) = ((w - dw) * 0.5, (h - dh) * 0.5);
    paint_picture(ui, key, dx, dy, dw, dh)
}

/// The card's picture, filling the card's rectangle exactly.
///
/// The picture is resampled once to the card's own pixel size: cropped to cover it around a focal
/// point, darkened from `dark_left` at its left edge to `dark_right` at its right so the card's words
/// stay readable, and rounded to the card's own corner radius. It fills the card edge to edge with no
/// gap and no letterbox, and its corners are the card's corners. The baked copy is cached under a
/// name that carries the size, so a resized window builds it again and nothing else does.
pub(crate) fn paint_card(
    ui: &mut Ui,
    key: &'static str,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    fx: f32,
    fy: f32,
    radius: f32,
    dark_left: f32,
    dark_right: f32,
) -> bool {
    let density = ui.density.max(0.5);
    let out_w = ((w * density).round() as u32).max(1);
    let out_h = ((h * density).round() as u32).max(1);
    let r = ((radius * density).round() as u32).min(out_w.min(out_h) / 2);
    let name = format!("rimefell/card-{out_w}x{out_h}-r{r}");
    let atlas = ui.atlas;
    if atlas.has_picture(&name) {
        return ui.picture(&name, out_w, out_h, &[], x, y, w, h);
    }
    let Some(baked) =
        crate::ha_launcher::rimefell_assets::cover_baked(key, out_w, out_h, fx, fy, r, dark_left, dark_right)
    else {
        return false;
    };
    ui.picture(&name, baked.width, baked.height, &baked.rgba, x, y, w, h)
}
#[inline]
fn my3_on_accent() -> u32 {
    crate::ha_launcher::client::ui_theme::active_theme().on_accent
}
#[inline]
fn my3_track() -> u32 {
    crate::ha_launcher::client::ui_theme::active_theme().surface_dim
}
#[inline]
fn my3_pause_bg() -> u32 {
    crate::ha_launcher::client::ui_theme::active_theme().surface_bright
}
#[inline]
fn my3_cancel_bg() -> u32 {
    color::with_alpha(
        crate::ha_launcher::client::ui_theme::active_theme().danger,
        0.28,
    )
}
#[inline]
fn my3_text() -> u32 {
    crate::ha_launcher::client::ui_theme::active_theme().text_primary
}
#[inline]
fn my3_muted() -> u32 {
    crate::ha_launcher::client::ui_theme::active_theme().text_muted
}

/// Smooth 60fps UI animation state across navigation, pages, accordions, theme previews, progress bars, and modals.
/// Automatically respects `motion::reduced_motion()` on low-end Android hardware.
pub struct AnimState {
    pub last_tick: std::time::Instant,
    pub last_page: Page,
    pub last_category: SettingsCategory,
    pub last_has_modal: bool,
    pub nav_pill_y: f32,
    pub target_nav_y: f32,
    pub page_fade: f32,
    pub page_slide: f32,
    pub progress_smooth: f32,
    pub modal_anim: f32,
    pub shimmer_phase: f32,
    pub section_expand: [f32; 3],
    pub theme_pulse: f32,
    pub intro_start: Option<std::time::Instant>,
    pub intro_elapsed: f32,
    pub intro_done: bool,
}

impl Default for AnimState {
    fn default() -> Self {
        Self {
            last_tick: std::time::Instant::now(),
            last_page: Page::Play,
            last_category: SettingsCategory::Overview,
            last_has_modal: false,
            nav_pill_y: 62.0,
            target_nav_y: 62.0,
            page_fade: 1.0,
            page_slide: 0.0,
            progress_smooth: 0.0,
            modal_anim: 0.0,
            shimmer_phase: 0.0,
            section_expand: [0.0; 3],
            theme_pulse: 1.0,
            intro_start: Some(std::time::Instant::now()),
            intro_elapsed: 0.0,
            intro_done: false,
        }
    }
}

impl AnimState {
    pub fn step(
        &mut self,
        page: Page,
        category: SettingsCategory,
        target_nav_y: f32,
        has_modal: bool,
        sections: [bool; 3],
    ) {
        let now = std::time::Instant::now();
        let intro_t0 = *self.intro_start.get_or_insert(now);
        self.intro_elapsed = now.duration_since(intro_t0).as_secs_f32();
        let raw_dt = now
            .duration_since(self.last_tick)
            .as_secs_f32()
            .clamp(0.001, 0.08);
        self.last_tick = now;
        self.target_nav_y = target_nav_y;

        if crate::ha_launcher::client::ui_theme::motion::reduced_motion() {
            self.intro_done = true;
            self.last_page = page;
            self.last_category = category;
            self.last_has_modal = has_modal;
            self.nav_pill_y = target_nav_y;
            self.page_fade = 1.0;
            self.page_slide = 0.0;
            self.modal_anim = if has_modal { 1.0 } else { 0.0 };
            self.theme_pulse = 1.0;
            for i in 0..3 {
                self.section_expand[i] = if sections[i] { 1.0 } else { 0.0 };
            }
            return;
        }

        let page_changed =
            page != self.last_page || (page == Page::Settings && category != self.last_category);
        let modal_changed = has_modal != self.last_has_modal;
        self.last_has_modal = has_modal;

        if page_changed {
            self.last_page = page;
            self.last_category = category;
            self.page_fade = 0.0;
            self.page_slide = 18.0;
        }
        if modal_changed && has_modal {
            self.modal_anim = 0.0;
        }

        // Clamp first transition frame dt to 16ms so an idle gap before a tap never
        // consumes most of the entrance animation before the first frame renders.
        let dt = if page_changed || modal_changed {
            raw_dt.min(0.016)
        } else {
            raw_dt
        };

        let speed = (dt * 14.0).min(1.0);
        self.nav_pill_y += (target_nav_y - self.nav_pill_y) * (dt * 18.0).min(1.0);
        self.page_fade = (self.page_fade + dt * 7.5).min(1.0);
        self.page_slide *= (1.0 - speed).max(0.0);
        let modal_target = if has_modal { 1.0 } else { 0.0 };
        self.modal_anim += (modal_target - self.modal_anim) * (dt * 14.0).min(1.0);
        self.theme_pulse = (self.theme_pulse + dt * 6.5).min(1.0);
        for i in 0..3 {
            let target = if sections[i] { 1.0 } else { 0.0 };
            self.section_expand[i] += (target - self.section_expand[i]) * (dt * 14.0).min(1.0);
        }
        self.shimmer_phase = (self.shimmer_phase + dt * 0.95) % 1.0;
    }

    pub fn trigger_page_transition(&mut self) {
        if !crate::ha_launcher::client::ui_theme::motion::reduced_motion() {
            self.last_tick = std::time::Instant::now();
            self.page_fade = 0.0;
            self.page_slide = 18.0;
        }
    }

    pub fn trigger_theme_pulse(&mut self) {
        if !crate::ha_launcher::client::ui_theme::motion::reduced_motion() {
            self.last_tick = std::time::Instant::now();
            self.theme_pulse = 0.0;
        }
    }

    pub fn is_active(&self) -> bool {
        if !self.intro_done {
            return true;
        }
        if crate::ha_launcher::client::ui_theme::motion::reduced_motion() {
            return false;
        }
        self.page_fade < 0.99
            || self.page_slide.abs() > 0.35
            || (self.nav_pill_y - self.target_nav_y).abs() > 0.5
            || (self.modal_anim > 0.01 && self.modal_anim < 0.99)
            || self.theme_pulse < 0.99
            || self.section_expand.iter().any(|v| *v > 0.01 && *v < 0.99)
    }
}

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Action {
    Page(Page),
    /// A tap on a control the Rimefell shell drew: its rail, its banner, a row, a card.
    Rimefell(crate::ha_launcher::rimefell_ui::Act),
    SettingsCat(SettingsCategory),
    Play,
    ChooseSetupDestination(bool),
    PauseInstall,
    CancelInstall,
    PauseCatalogDownload,
    CancelCatalogDownload,
    Search,
    ShaderSource(crate::ha_launcher::shader_catalog::Origin),
    ModSource(crate::ha_launcher::shader_catalog::Origin),
    Field(&'static str),
    FinishNameEdit,
    Install(usize),
    OpenProject(usize),
    OpenBundledProject(&'static str),
    CloseProjectModal,
    SelectModalVersion(usize),
    InstallModalProject,
    Import(crate::ha_launcher::client::content_files::Kind),
    OpenFolder(crate::ha_launcher::client::content_files::Kind),
    ToggleSection(usize),
    ToggleLocal(usize),
    DeleteLocal(usize),
    ConfirmDeleteLocal,
    ConfirmExit,
    Next,
    Previous,
    Profile,
    Logs,
    RecordPerformance,
    ExportPerformance,
    ExportDiagnostics,
    Account,
    AddAccount,
    SignIn,
    ElySignIn,
    MicrosoftAccount,
    OfflineAccount,
    SubmitEly,
    SavedAccounts,
    SavedPage(bool),
    SelectAccount(usize),
    SelectOffline,
    WardrobeKind(bool),
    WardrobeSelect(usize),
    WardrobeImport,
    WardrobeCloud,
    WardrobeUpload,
    WardrobeActivateCape(usize),
    WardrobeUseCloud,
    WardrobeModel,
    WardrobeRotate(i8),
    WardrobeZoom(bool),
    WardrobeHideCape,
    DeviceSignIn,
    CopyLoginCode,
    CancelLogin,
    ReviewApp,
    Repository,
    Discord,
    SignOut,
    LoginLink,
    CloseLogin,
    Renderer,
    RenderScale,
    ChooseRenderScale(crate::ha_launcher::display::RenderScale),
    UiScale,
    ChooseUiScale(u32),
    GameDisplay(DisplayOption),
    InputHost,
    ChooseInputHost(crate::ha_launcher::catalog::InputHost),
    ChooseDisplay(DisplayOption, i32),
    ChooseRenderer(crate::ha_launcher::catalog::RendererMode),
    ChooseProfile(u32),
    /// Starling: a profile's Delete, then its confirmation (the profile's folder goes).
    DeleteProfile(u32),
    ConfirmDeleteProfile(u32),
    Dismiss,
    /// The link of the team's message on the screen.
    OpenNotice,
    /// The team's messages, all of them.
    News,
    OpenNews(usize),
    DisplayMarginDelta(DisplayOption, i32),
    ToggleBundled(&'static str),
    WorldFiles,
    GameFiles,
    WorkerLimit,
    ChooseWorkerLimit(u32),
    GpuProfile,
    // Video settings actions (options.txt)
    RenderScaleDelta(i32),
    RenderDistDelta(i32),
    SimDistDelta(i32),
    CycleMaxFps,
    CycleGraphicsPreset,
    ToggleVsync,
    ToggleSmoothLighting,
    CycleClouds,
    ToggleMenuBlur,
    FovDelta(f32),
    // Animation & Diagnostics Modal actions
    ToggleLauncherAnimations,
    ToggleOpenDirectly,
    ToggleGameAnimations,
    CloseDiagnosticsSummary,
    OpenReportsFolder,
    // Experimental settings actions
    ToggleSuperPerf,
    ToggleBatteryPerf,
    ToggleMaxFpsMode,
    ToggleFastChunkUpload,
    ToggleExperimentalLeaves,
    // Controls & Control Editor actions
    OpenControlEditor,
    CloseControlEditor,
    ControlProfileChooser,
    ChooseControlProfile(u32),
    SaveControlProfileAsNew,
    ExportControlProfile,
    ImportControlProfile,
    MouseSensDelta(f32),
    TouchSensDelta(f32),
    VirtualMouseSpeedDelta(f32),
    ButtonScaleDelta(f32),
    ToggleControlScheme,
    SelectControlMode(crate::ha_launcher::client::touch::ControlStyle),
    CopyActivePreset,
    EditActivePresetMeta,
    ToggleSplitControls,
    ToggleSprintLatch,
    ToggleLeftHanded,
    ToggleInvertY,
    ToggleGyro,
    GyroSensDelta(f32),
    ToggleVirtualMouseEnabled,
    PointerSizeDelta(f32),
    CycleJoystickZone,
    ToggleTouchVibrate,
    ToggleTouchUiVibrate,
    ToggleControlHub,
    ToggleAutoJump,
    ToggleInventoryControls,
    // Theme customization actions (Settings -> Launcher Settings -> Theme)
    SelectThemePreset(crate::ha_launcher::client::ui_theme::ThemePreset),
    SetThemeAppearance(crate::ha_launcher::client::ui_theme::ThemeAppearance),
    SetThemeBackgroundMode(crate::ha_launcher::client::ui_theme::BackgroundMode),
    SetGradientDirection(crate::ha_launcher::client::ui_theme::GradientDirection),
    ToggleGradientThreeStops,
    StepGradientMidPos(i8),
    SelectAccentSwatch(u32),
    SelectBgSwatch(u32),
    SelectGradStartSwatch(u32),
    SelectGradEndSwatch(u32),
    ResetTheme,
    // Intro & Installed / File Manager actions
    SkipIntro,
    SetInstalledSubTab(crate::ha_launcher::catalog::InstalledSubTab),
    SetInstalledFilter(crate::ha_launcher::catalog::InstalledFilter),
    CycleInstalledSort,
    ExportLocal(usize),
    FmNavigateRoot(&'static str),
    FmBreadcrumb(usize),
    FmBack,
    FmForward,
    FmUp,
    FmOpenEntry(usize),
    FmToggleSelect(usize),
    FmSelectAll,
    FmClearSelection,
    FmCopy,
    FmCut,
    FmPaste,
    FmImportHere,
    FmOpenNewFolder,
    FmSubmitNewFolder,
    FmOpenRename(usize),
    FmOpenRenameSelected,
    FmSubmitRename,
    FmRequestDeleteSingle(usize),
    FmRequestDeleteSelected,
    FmConfirmDelete,
    FmOpenDetails(usize),
    FmExportSingle(usize),
    FmExportSelected,
    FmCloseModal,
}

pub(super) fn button(
    ui: &mut Ui,
    targets: &mut Vec<([f32; 4], Action)>,
    rect: [f32; 4],
    label: &str,
    action: Action,
    accent: bool,
) {
    let radius = (rect[3] * 0.42).clamp(10.0, 22.0);
    button_rounded(ui, targets, rect, label, action, accent, radius);
}

/// As [`button`], with corners of `radius` (Starling's choosers: squarer than the pills).
pub(super) fn button_rounded(
    ui: &mut Ui,
    targets: &mut Vec<([f32; 4], Action)>,
    rect: [f32; 4],
    label: &str,
    action: Action,
    accent: bool,
    radius: f32,
) {
    // The shell's palette: these buttons sit on the new screen, and the client's own theme made the
    // chooser's Cancel look like it belonged to a different app.
    use crate::ha_launcher::rimefell_design as shell;
    let line = crate::ha_launcher::client::hud::rgba(255, 255, 255, 22);
    let dim = crate::ha_launcher::client::hud::rgba(255, 255, 255, 140);
    let [x, y, w, h] = rect;
    ui.rounded(
        x,
        y,
        w,
        h,
        radius,
        if accent {
            shell::H2_VIOLET
        } else {
            shell::H2_FIELD
        },
    );
    if !accent {
        ui.border(x, y, w, h, radius, line);
    }
    let padding = (w * 0.10).clamp(8.0, 14.0);
    let font = if w < 90.0 {
        13.0
    } else if h <= 36.0 {
        14.0
    } else {
        15.0
    };
    // A label ending in " v" opens a list (Horizon Android's convention): the "v" is drawn as a
    // chevron at the right, not as a letter after the text.
    let dropdown = label.strip_suffix(" v");
    let label = dropdown.unwrap_or(label);
    let chevron = if dropdown.is_some() { 12.0 + 6.0 } else { 0.0 };
    let fitted = ui.fit_text(
        Face::Medium,
        font,
        label,
        (w - 2.0 * padding - chevron).max(16.0),
    );
    let text_w = ui.measure(Face::Medium, font, &fitted);
    if dropdown.is_some() {
        ui.icon(
            Icon::ChevronDown,
            x + w - padding - 12.0,
            y + (h - 12.0) * 0.5,
            12.0,
            if accent { shell::TEXT } else { dim },
        );
    }
    let left_align = matches!(action, Action::Field(_)) || dropdown.is_some();
    let tx = if left_align {
        x + padding
    } else {
        x + ((w - text_w) * 0.5).max(padding)
    };
    let ty = y + ((h - font * 1.45) * 0.5).max(2.0);
    ui.text(
        Face::Medium,
        font,
        tx,
        ty,
        if accent { shell::TEXT } else { shell::TEXT },
        &fitted,
    );
    if let Some(c) = ui.clip_rect(rect) {
        targets.push((c, action));
    }
}

fn toggle(
    ui: &mut Ui,
    targets: &mut Vec<([f32; 4], Action)>,
    rect: [f32; 4],
    on: bool,
    action: Action,
) {
    // Shell palette, like the buttons beside it.
    use crate::ha_launcher::rimefell_design as shell;
    let line = crate::ha_launcher::client::hud::rgba(255, 255, 255, 22);
    let dim = crate::ha_launcher::client::hud::rgba(255, 255, 255, 140);
    let [x, y, w, h] = rect;
    ui.text(
        Face::Medium,
        13.5,
        x,
        y + (h - 20.0) * 0.5,
        if on { shell::H2_VIOLET } else { dim },
        if on { "Enabled" } else { "Off" },
    );
    let track_x = x + w - 52.0;
    let track_y = y + (h - 26.0) * 0.5;
    ui.rounded(
        track_x,
        track_y,
        50.0,
        26.0,
        13.0,
        if on { shell::H2_VIOLET } else { crate::ha_launcher::client::hud::rgba(255, 255, 255, 30) },
    );
    ui.rounded(
        track_x + if on { 26.0 } else { 4.0 },
        track_y + 3.0,
        20.0,
        20.0,
        10.0,
        if on { shell::TEXT } else { dim },
    );
    if let Some(c) = ui.clip_rect([x, y, w, h]) {
        targets.push((c, action));
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_setting_card(
    ui: &mut Ui,
    targets: &mut Vec<([f32; 4], Action)>,
    list_targets: &mut Vec<([f32; 4], Action)>,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    title: &str,
    subtitle: &str,
    right_control: SettingControl<'_>,
) {
    if let SettingControl::SectionHeader(badge, icon) = right_control {
        ui.rounded(x, y + 6.0, w, h - 10.0, 16.0, my3_surface());
        ui.border(x, y + 6.0, w, h - 10.0, 16.0, my3_border());
        ui.rounded(x + 12.0, y + 13.0, 34.0, 34.0, 11.0, my3_accent_soft());
        ui.icon(icon, x + 20.0, y + 21.0, 18.0, my3_accent());
        // The section chip takes its width first; the title and subtitle are fitted into the rest.
        let chip_w = (ui.measure(Face::SemiBold, 10.5, badge) + 22.0).clamp(64.0, 124.0);
        let text_max = (w - 56.0 - chip_w - 24.0).max(60.0);
        let fitted_title = ui.fit_text(Face::SemiBold, 13.5, title, text_max);
        ui.text(
            Face::SemiBold,
            13.5,
            x + 56.0,
            y + 12.0,
            my3_accent(),
            &fitted_title,
        );
        let fitted_sub = ui.fit_text(Face::Regular, 11.5, subtitle, text_max);
        ui.text(
            Face::Regular,
            11.5,
            x + 56.0,
            y + 31.0,
            my3_muted(),
            &fitted_sub,
        );
        let chip_x = x + w - chip_w - 14.0;
        let chip_y = y + (h - 24.0) * 0.5 + 1.0;
        ui.rounded(chip_x, chip_y, chip_w, 24.0, 12.0, my3_accent_soft());
        ui.border(chip_x, chip_y, chip_w, 24.0, 12.0, my3_accent());
        ui.centered_fit(
            Face::SemiBold,
            10.0,
            [chip_x + 4.0, chip_y, chip_w - 8.0, 24.0],
            my3_accent(),
            badge,
        );
        return;
    }

    let is_active_card = matches!(
        right_control,
        SettingControl::Toggle(true, _)
            | SettingControl::Button(_, _, true)
            | SettingControl::TextField { active: true, .. }
    );
    ui.rounded(
        x,
        y,
        w,
        h,
        18.0,
        if is_active_card {
            my3_surface_high()
        } else {
            my3_card_bg()
        },
    );
    if is_active_card {
        ui.rounded(
            x + 4.0,
            y + 12.0,
            3.5,
            (h - 24.0).max(12.0),
            1.8,
            my3_accent(),
        );
    }

    // The right-hand control takes its width first and the text column gets what is left. A fixed
    // 236 dp reservation used to leave a button-sized gap beside every toggle, and on a narrow card
    // it let the title run under the control.
    let ctrl_w = match &right_control {
        SettingControl::Toggle(..) => 122.0,
        SettingControl::Button(..) => 176.0f32.min(w * 0.44) + 14.0,
        SettingControl::TextField { .. } => 186.0f32.min(w * 0.46) + 14.0,
        SettingControl::Stepper(..) => 186.0,
        SettingControl::Slider { .. } => 206.0,
        SettingControl::SectionHeader(..) => 122.0,
    };
    let text_max = (w - 16.0 - ctrl_w - 10.0).max(60.0);
    let fitted_title = ui.fit_text(Face::SemiBold, 15.0, title, text_max);
    ui.text(
        Face::SemiBold,
        15.0,
        x + 16.0,
        y + 10.0,
        my3_text(),
        &fitted_title,
    );
    let fitted_sub = ui.fit_text(Face::Regular, 12.5, subtitle, text_max);
    ui.text(
        Face::Regular,
        12.5,
        x + 16.0,
        y + 32.0,
        my3_muted(),
        &fitted_sub,
    );

    match right_control {
        SettingControl::SectionHeader(..) => {}
        SettingControl::Toggle(on, action) => {
            let rect = [x + w - 122.0, y + (h - 38.0) * 0.5, 108.0, 38.0];
            list_targets.push((rect, action));
            toggle(ui, targets, rect, on, action);
        }
        SettingControl::Button(label, action, accent) => {
            let bw = 176.0f32.min(w * 0.44);
            let rect = [x + w - bw - 14.0, y + (h - 38.0) * 0.5, bw, 38.0];
            list_targets.push((rect, action));
            button(ui, targets, rect, label, action, accent);
        }
        SettingControl::TextField {
            label,
            value,
            hint,
            active,
            action,
        } => {
            let bw = 186.0f32.min(w * 0.46);
            let fh = if label.is_empty() { 36.0 } else { 42.0 };
            let rect = ui.text_field(
                x + w - bw - 14.0,
                y + (h - fh) * 0.5,
                bw,
                fh,
                label,
                value,
                hint,
                active,
            );
            list_targets.push((rect, action));
            if let Some(c) = ui.clip_rect(rect) {
                targets.push((c, action));
            }
        }
        SettingControl::Stepper(value_label, minus_action, plus_action) => {
            let right_x = x + w - 14.0;
            let plus_rect = [right_x - 36.0, y + (h - 36.0) * 0.5, 36.0, 36.0];
            let val_w = 88.0;
            let val_x = plus_rect[0] - val_w - 6.0;
            let minus_rect = [val_x - 36.0 - 6.0, y + (h - 36.0) * 0.5, 36.0, 36.0];

            ui.rounded(
                val_x,
                y + (h - 36.0) * 0.5,
                val_w,
                36.0,
                12.0,
                my3_surface(),
            );
            ui.border(val_x, y + (h - 36.0) * 0.5, val_w, 36.0, 12.0, my3_border());
            let fitted_v = ui.fit_text(Face::SemiBold, 13.5, value_label, val_w - 10.0);
            let tw = ui.measure(Face::SemiBold, 13.5, &fitted_v);
            ui.text(
                Face::SemiBold,
                13.5,
                val_x + (val_w - tw) * 0.5,
                y + (h - 20.0) * 0.5,
                my3_accent(),
                &fitted_v,
            );
            list_targets.push((minus_rect, minus_action));
            list_targets.push((plus_rect, plus_action));
            button(ui, targets, minus_rect, "-", minus_action, false);
            button(ui, targets, plus_rect, "+", plus_action, true);
        }
        SettingControl::Slider {
            value_label,
            fraction,
            minus_action,
            plus_action,
        } => {
            let right_x = x + w - 14.0;
            let plus_rect = [right_x - 34.0, y + (h - 34.0) * 0.5, 34.0, 34.0];
            let track_w = 112.0f32.min((w * 0.26).max(76.0));
            let track_x = plus_rect[0] - track_w - 6.0;
            let minus_rect = [track_x - 34.0 - 6.0, y + (h - 34.0) * 0.5, 34.0, 34.0];

            let pill_y = y + (h - 36.0) * 0.5;
            ui.rounded(track_x, pill_y, track_w, 36.0, 12.0, my3_surface());
            ui.border(track_x, pill_y, track_w, 36.0, 12.0, my3_border());

            // M3 Expressive Value Label + Linear Track Bar with Active Thumb
            let fitted_v = ui.fit_text(Face::SemiBold, 12.0, value_label, track_w - 12.0);
            let tw = ui.measure(Face::SemiBold, 12.0, &fitted_v);
            ui.text(
                Face::SemiBold,
                12.0,
                track_x + (track_w - tw) * 0.5,
                pill_y + 4.0,
                my3_accent(),
                &fitted_v,
            );

            let bar_x = track_x + 10.0;
            let bar_w = (track_w - 20.0).max(24.0);
            let bar_y = pill_y + 24.0;
            let t = fraction.clamp(0.0, 1.0);
            ui.rounded(bar_x, bar_y, bar_w, 6.0, 3.0, my3_surface_high());
            let fill_w = (bar_w * t).max(6.0);
            ui.rounded(bar_x, bar_y, fill_w, 6.0, 3.0, my3_accent());
            let thumb_x = (bar_x + bar_w * t - 2.0).clamp(bar_x, bar_x + bar_w - 4.0);
            ui.rounded(thumb_x, bar_y - 2.0, 4.0, 10.0, 2.0, my3_text());

            let left_half = [track_x, pill_y, track_w * 0.5, 36.0];
            let right_half = [track_x + track_w * 0.5, pill_y, track_w * 0.5, 36.0];
            if let Some(c) = ui.clip_rect([track_x, pill_y, track_w, 36.0]) {
                SLIDER_TRACK_TARGETS.with(|t| t.borrow_mut().push((c, minus_action, bar_x, bar_w)));
            }
            if let Some(c) = ui.clip_rect(left_half) {
                targets.push((c, minus_action));
            }
            if let Some(c) = ui.clip_rect(right_half) {
                targets.push((c, plus_action));
            }
            list_targets.push((left_half, minus_action));
            list_targets.push((right_half, plus_action));
            list_targets.push((minus_rect, minus_action));
            list_targets.push((plus_rect, plus_action));
            button(ui, targets, minus_rect, "-", minus_action, false);
            button(ui, targets, plus_rect, "+", plus_action, true);
        }
    }
}

enum SettingControl<'a> {
    SectionHeader(&'a str, Icon),
    Toggle(bool, Action),
    Button(&'a str, Action, bool),
    TextField {
        label: &'a str,
        value: &'a str,
        hint: &'a str,
        active: bool,
        action: Action,
    },
    Stepper(&'a str, Action, Action),
    Slider {
        value_label: &'a str,
        fraction: f32,
        minus_action: Action,
        plus_action: Action,
    },
}

fn page_icon(page: Page) -> Icon {
    match page {
        Page::Play => Icon::Play,
        Page::Mods => Icon::Mods,
        Page::Packs => Icon::Packs,
        Page::Shaders => Icon::Shaders,
        Page::Installed => Icon::Installed,
        Page::Settings => Icon::Settings,
        Page::Skins => Icon::Installed,
    }
}

fn icon_action_button(
    ui: &mut Ui,
    targets: &mut Vec<([f32; 4], Action)>,
    rect: [f32; 4],
    bg: u32,
    icon: Icon,
    action: Action,
) {
    let [x, y, w, h] = rect;
    ui.rounded(x, y, w, h, 15.0, bg);
    let icon_size = 18.0;
    ui.icon(
        icon,
        x + (w - icon_size) * 0.5,
        y + (h - icon_size) * 0.5,
        icon_size,
        my3_text(),
    );
    targets.push((rect, action));
}

#[allow(clippy::too_many_arguments)]
fn draw_my3_progress_view(
    ui: &mut Ui,
    targets: &mut Vec<([f32; 4], Action)>,
    content_x: f32,
    content_w: f32,
    h: f32,
    title: &str,
    subtitle_left: &str,
    subtitle_right: &str,
    speed_label: &str,
    eta_label: &str,
    step_index: usize,
    steps: &[&str],
    fraction: f32,
    shimmer_phase: f32,
    stage_text: &str,
    paused: bool,
    pause_action: Action,
    cancel_action: Action,
) {
    let center_y = progress_center_y(h);
    let title_fitted = ui.fit_text(Face::SemiBold, 23.0, title, content_w);
    ui.text(
        Face::SemiBold,
        23.0,
        content_x,
        center_y - 68.0,
        my3_text(),
        &title_fitted,
    );

    // Step indicator pill badge next to subtitle
    let step_badge = format!(
        "Step {} of {}",
        (step_index + 1).min(steps.len()),
        steps.len().max(1)
    );
    let badge_w = (ui.measure(Face::SemiBold, 12.0, &step_badge) + 18.0).max(76.0);
    ui.rounded(
        content_x,
        center_y - 34.0,
        badge_w,
        22.0,
        11.0,
        my3_accent_soft(),
    );
    ui.text(
        Face::SemiBold,
        12.0,
        content_x + 9.0,
        center_y - 31.0,
        my3_accent(),
        &step_badge,
    );

    let right_w = ui.measure(Face::Medium, 13.5, subtitle_right);
    let left_x = content_x + badge_w + 10.0;
    // The right-hand figure is dropped only when the box cannot hold both it and a readable left
    // label; a floor on the left width used to let the two texts overlap.
    let show_right = badge_w + right_w + 90.0 <= content_w;
    let left_max = if show_right {
        (content_w - badge_w - right_w - 24.0).max(60.0)
    } else {
        (content_w - badge_w - 12.0).max(60.0)
    };
    let left_fitted = ui.fit_text(Face::Regular, 13.5, subtitle_left, left_max);
    ui.text(
        Face::Regular,
        13.5,
        left_x,
        center_y - 32.0,
        my3_muted(),
        &left_fitted,
    );
    if show_right {
        ui.text(
            Face::Medium,
            13.5,
            content_x + content_w - right_w,
            center_y - 32.0,
            my3_text(),
            subtitle_right,
        );
    }

    // Thick Material You 3 rounded progress bar (#9A7BFF on #2B2937) with animated shimmer.
    let bar_y = center_y + 2.0;
    let bar_h = 12.0;
    ui.rounded(content_x, bar_y, content_w, bar_h, 6.0, my3_track());
    let clamped = fraction.clamp(0.0, 1.0);
    if clamped > 0.0 {
        let fill_w = (content_w * clamped).max(bar_h).min(content_w);
        ui.rounded(content_x, bar_y, fill_w, bar_h, 6.0, my3_accent());
        if !paused && fill_w > 36.0 {
            let sw = (fill_w * 0.25).clamp(24.0, 72.0);
            let sx = content_x + (fill_w - sw) * shimmer_phase.clamp(0.0, 1.0);
            ui.rounded(
                sx,
                bar_y + 2.0,
                sw,
                bar_h - 4.0,
                4.0,
                color::hex(0xC9B8FF, 165),
            );
        }
    }

    // Stage description on left + Download Speed & ETA on right
    let metrics_line = format!("{speed_label}  •  {eta_label}");
    let metrics_w = ui.measure(Face::Medium, 13.0, &metrics_line);
    let stage_line = if paused {
        format!("Paused • {stage_text}")
    } else {
        stage_text.to_owned()
    };
    let show_metrics = metrics_w + 100.0 <= content_w;
    let stage_max = if show_metrics {
        (content_w - metrics_w - 16.0).max(60.0)
    } else {
        content_w
    };
    let stage_fitted = ui.fit_text(Face::Regular, 13.0, &stage_line, stage_max);
    ui.text(
        Face::Regular,
        13.0,
        content_x,
        bar_y + 20.0,
        my3_muted(),
        &stage_fitted,
    );
    if show_metrics {
        ui.text(
            Face::Medium,
            13.0,
            content_x + content_w - metrics_w,
            bar_y + 20.0,
            my3_accent(),
            &metrics_line,
        );
    }

    // Multi-step visual progress pills row
    if !steps.is_empty() {
        let step_y = bar_y + 48.0;
        // The pills share the content box exactly: a floor on their width used to push the last one
        // past the right edge on a narrow surface, so the width is what is left after the gaps and
        // the labels are fitted into it.
        let gap = if content_w < 260.0 { 3.0 } else { 6.0 };
        let n = steps.len() as f32;
        let pill_w = ((content_w - gap * (n - 1.0)) / n).max(1.0);
        for (idx, name) in steps.iter().enumerate() {
            let px = content_x + idx as f32 * (pill_w + gap);
            let done = idx < step_index;
            let active = idx == step_index;
            let bg = if active {
                my3_accent_soft()
            } else if done {
                my3_surface_high()
            } else {
                my3_surface()
            };
            let border_col = if active || done {
                my3_accent()
            } else {
                my3_border()
            };
            ui.rounded(px, step_y, pill_w, 26.0, 8.0, bg);
            ui.border(px, step_y, pill_w, 26.0, 8.0, border_col);
            let prefix = if done { "✓ " } else { "" };
            let step_txt = format!("{prefix}{name}");
            let fitted = ui.fit_text(Face::Medium, 11.5, &step_txt, (pill_w - 8.0).max(4.0));
            let tw = ui.measure(Face::Medium, 11.5, &fitted);
            ui.text(
                Face::Medium,
                11.5,
                px + (pill_w - tw) * 0.5,
                step_y + 5.0,
                if active || done {
                    my3_text()
                } else {
                    my3_muted()
                },
                &fitted,
            );
        }
    }

    // Bottom-right MY3 Pause (||) and Cancel (X) rounded square buttons.
    let btn_y = (h - 62.0).max(bar_y + 82.0);
    let cancel_x = content_x + content_w - 46.0;
    let pause_x = cancel_x - 56.0;
    icon_action_button(
        ui,
        targets,
        [pause_x, btn_y, 46.0, 46.0],
        my3_pause_bg(),
        if paused { Icon::Play } else { Icon::Pause },
        pause_action,
    );
    icon_action_button(
        ui,
        targets,
        [cancel_x, btn_y, 46.0, 46.0],
        my3_cancel_bg(),
        Icon::Close,
        cancel_action,
    );
}

impl Launcher {
    /// The same spatial focus algorithm as the game's controller menus.
    pub(super) fn navigate(&mut self, key: &KeyEvent) -> bool {
        self.navigate_key(&key.logical_key)
    }
    pub(super) fn navigate_key(&mut self, key: &winit::keyboard::Key) -> bool {
        use crate::ha_launcher::client::gamepad::{self, Button};
        use winit::keyboard::{Key, NamedKey};
        if self.pending_focus.is_some() {
            return true;
        }
        if self.catalog.editing.is_some() || self.targets.is_empty() {
            return false;
        }
        // News is text to read: up and down scroll it, left and right take its buttons.
        if self.notices.is_empty()
            && !self.exit_confirmation
            && let Some(news) = &mut self.news
            && let Some(step) = match key {
                Key::Named(NamedKey::ArrowUp) => Some(-60.0),
                Key::Named(NamedKey::ArrowDown) => Some(60.0),
                _ => None,
            }
        {
            news.scroll = (news.scroll + step).max(0.0);
            return true;
        }
        let button = match key {
            Key::Named(NamedKey::ArrowUp) => Button::DPadUp,
            Key::Named(NamedKey::ArrowDown) => Button::DPadDown,
            Key::Named(NamedKey::ArrowLeft) => Button::DPadLeft,
            Key::Named(NamedKey::ArrowRight) => Button::DPadRight,
            Key::Named(NamedKey::Tab) => {
                self.focus = Some(self.focus.map_or(0, |i| (i + 1) % self.targets.len()));
                return true;
            }
            _ => return false,
        };
        if matches!(button, Button::DPadUp | Button::DPadDown)
            && let Some((_, action)) = self.focus.and_then(|i| self.targets.get(i))
            && let Some(index) = self.list_targets.iter().position(|(_, a)| a == action)
        {
            let rects: Vec<_> = self.list_targets.iter().map(|(r, _)| *r).collect();
            if let Some(next) = gamepad::focus_step_strict(rects[index], button, &rects)
                && let Some(view) = self.list_view
            {
                let (rect, action) = self.list_targets[next];
                let scroll = if let Some(chooser) = &mut self.chooser {
                    &mut chooser.scroll
                } else if let Some(modal) = &mut self.catalog.project_modal {
                    &mut modal.scroll
                } else {
                    &mut self.catalog.scroll
                };
                *scroll = super::gesture::reveal(*scroll, rect, view);
                self.pending_focus = Some(action);
                self.focus = None;
                if let Some(window) = &self.window {
                    window.request_redraw();
                }
                return true;
            }
        }
        self.focus = Some(
            if let Some(index) = self.focus.filter(|i| *i < self.targets.len()) {
                let rects: Vec<_> = self.targets.iter().map(|(rect, _)| *rect).collect();
                gamepad::focus_step_rect(rects[index], button, &rects).unwrap_or(index)
            } else {
                0
            },
        );
        true
    }

    /// The press feedback every target gets: the plate under the finger while it is down, and a
    /// short flash after the tap lands. Shared by the legacy frame and the shell so a tap looks the
    /// same whichever one drew the frame.
    fn draw_press_feedback(&mut self, ui: &mut Ui) {
        // Every control in the launcher gets the same answer to a finger: a soft fill and a real
        // border around the control's own shape while it is held, then the same pair fading out
        // after the tap lands. The fill alone was invisible on a quick tap and it did not show the
        // control's outline, which is what he kept asking for.
        let accent = my3_accent();
        let tint = |alpha: f32| {
            crate::ha_launcher::client::hud::rgba(
                (accent & 0xFF) as u8,
                ((accent >> 8) & 0xFF) as u8,
                ((accent >> 16) & 0xFF) as u8,
                alpha.clamp(0.0, 255.0) as u8,
            )
        };
        let plate = |ui: &mut Ui, [x, y, w, h]: [f32; 4], k: f32| {
            let radius = (h * 0.42).clamp(10.0, 22.0);
            ui.rounded(
                x,
                y,
                w,
                h,
                radius,
                crate::ha_launcher::client::hud::rgba(255, 255, 255, (48.0 * k).clamp(0.0, 255.0) as u8),
            );
            ui.stroke_rounded(x, y, w, h, radius, 2.0, tint(235.0 * k));
        };
        if self.mouse_down || self.drag.as_ref().is_some_and(|drag| !drag.moved) {
            let point = [
                self.cursor.0 as f32 / ui.density,
                self.cursor.1 as f32 / ui.density,
            ];
            if let Some((rect, _)) = self.targets.iter().rev().find(|(rect, _)| {
                point[0] >= rect[0]
                    && point[0] <= rect[0] + rect[2]
                    && point[1] >= rect[1]
                    && point[1] <= rect[1] + rect[3]
            }) {
                plate(ui, *rect, 1.0);
            }
        }
        // The release flash: long enough to see on a fast tap, and it fades rather than blinking
        // off, so the eye catches the control that was just pressed.
        const FLASH: std::time::Duration = std::time::Duration::from_millis(420);
        if !self.mouse_down
            && self.drag.is_none()
            && let Some((action, time)) = self.feedback
            && time.elapsed() < FLASH
            && let Some((rect, _)) = self.targets.iter().find(|(_, a)| *a == action)
        {
            let k = 1.0 - time.elapsed().as_secs_f32() / FLASH.as_secs_f32();
            plate(ui, *rect, k * k);
        }
    }

/// The camera cutout's inset, in dp, for the shell to lay out inside. An associated function
/// because it needs no launcher state. Zero off Android, and zero
/// on a device that reports none, which is exactly how the design was drawn.
fn rimefell_safe_area(density: f32) -> crate::ha_launcher::rimefell_design::SafeArea {
    #[cfg(target_os = "android")]
    {
        let [left, top, right, bottom] = crate::ha_launcher::client::android::safe_insets();
        let d = density.max(0.5);
        crate::ha_launcher::rimefell_design::SafeArea {
            left: left as f32 / d,
            top: top as f32 / d,
            right: right as f32 / d,
            bottom: bottom as f32 / d,
        }
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = density;
        crate::ha_launcher::rimefell_design::SafeArea::ZERO
    }
}

    /// Opens a client page. This is what a rail tap did before the shell took the rail over, kept
    /// in one place so the shell's rail and any other caller take the same path.
    fn open_page(&mut self, page: Page) {
        if page == Page::Skins {
            self.wardrobe.open(
                &self.catalog.config.name,
                &self.catalog.config.microsoft_client_id,
            );
        }
        self.catalog.editing = None;
        self.catalog.project_modal = None;
        self.catalog.modal_worker = None;
        if crate::ha_launcher::platform::active() {
            crate::ha_launcher::platform::hide();
        }
        if page == Page::Settings && self.catalog.page == Page::Settings {
            self.catalog.settings_category = SettingsCategory::Overview;
        }
        self.catalog.page = page;
        self.catalog.scroll = 0.0;
        self.error = None;
        self.catalog.offset = 0;
        self.catalog.browse(&self.home);
    }

    pub(super) fn draw_pages(&mut self) -> Result<()> {
        // Page drawing borrows `self` mutably (settings and the project modal do), so lend the
        // renderer and its resources out as plain locals while the frame is built, and put them
        // back whatever the result is.
        let Some(mut r) = self.renderer.take() else {
            return Ok(());
        };
        let Some(gui) = self.gui.take() else {
            self.renderer = Some(r);
            return Ok(());
        };
        // The Rimefell shell has never run on a device, and a panic in its drawing would take the
        // whole frame - and with it the launcher - down. Draw it behind a guard: if it panics, the
        // shell is switched off for the rest of the session and the same frame is drawn the old
        // way, so the player still gets a working launcher and a note in the log.
        let result = match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            self.draw_pages_with(&mut r, &gui)
        })) {
            Ok(result) => result,
            Err(_) => {
                SHELL_BROKEN.with(|b| b.set(true));
                SHELL_ERROR.with(|e| {
                    *e.borrow_mut() = Some(
                        "The new interface failed to draw, so the original launcher is showing.\
                         This build has a fault; the log has the details."
                            .to_string(),
                    )
                });
                eprintln!("rimefell: the shell panicked while drawing; drawing the original launcher");
                self.targets.clear();
                self.draw_pages_with(&mut r, &gui)
            }
        };
        self.renderer = Some(r);
        self.gui = Some(gui);
        result
    }

    /// Draws one launcher frame with the renderer lent out (see `draw_pages`).
    fn draw_pages_with(&mut self, r: &mut Renderer, gui: &game::UiResources) -> Result<()> {
        if r.suspended {
            return Ok(());
        }
        self.targets.clear();
        SLIDER_TRACK_TARGETS.with(|t| t.borrow_mut().clear());
        self.list_targets.clear();
        self.list_view = None;

        // Fullscreen MCPE + GoyControl Editor with Draggable Floating Menu Pod
        if let Some(tc) = &mut self.control_editor {
            let game_home = self.catalog.config.game_home(&self.home);
            let prev_cwd = std::env::current_dir().ok();
            let _ = std::env::set_current_dir(&game_home);
            let mut b = HudBatch::scratch([r.config.width, r.config.height]);
            tc.viewport(r.config.width, r.config.height);
            let profile_name = tc.settings.active_profile.clone();
            crate::ha_launcher::client::touch_ui::draw_hud_editor(
                tc,
                &mut b,
                &gui.atlas,
                &profile_name,
                None,
            );
            if let Some(prev) = prev_cwd {
                let _ = std::env::set_current_dir(prev);
            }
            if !r.render(&game::loading_frame(&b))? && !b.patches.is_empty() {
                crate::ha_launcher::client::ui_theme::reset_atlas();
            }
            return Ok(());
        }

        let mut b = HudBatch::scratch([r.config.width, r.config.height]);
        let mut ui = Ui::mobile(&gui.atlas, &mut b, (0.0, 0.0));
        // Keep ui.w and ui.h synchronized with Launcher::ui_density(). When the soft keyboard is
        // active, compute ime_top_dp and bias scroll offsets / modal Y positions instead of shrinking ui.h.
        let ime_top_dp = if self.catalog.editing.is_some() {
            crate::ha_launcher::native_ime::viewport_bottom()
                .map(|bottom_px| (bottom_px as f32 / ui.density).clamp(110.0, ui.h))
        } else {
            None
        };
        let (w, h) = (ui.w, ui.h);
        let active_th = crate::ha_launcher::client::ui_theme::active_theme();
        if !draw_rimefell_background(&mut ui, w, h) {
            ui.draw_theme_background(0.0, 0.0, w, h, &active_th);
        }

        // ---- Top Header Bar (brand lockup ... account pill) ----
        ui.sunrise_logo(18.0, 12.0, 28.0);
        let account_name = self
            .login
            .profile
            .clone()
            .unwrap_or_else(|| self.catalog.config.name.clone());
        let account_text_w = ui.measure(Face::Medium, 13.5, &account_name).min(136.0);
        let pill_w = (account_text_w + 64.0).clamp(114.0, 204.0);
        let pill_x = (w - 18.0 - pill_w).max(190.0);
        let pill_y = 11.0;
        let pill_h = 36.0;

        let eq_btn_rect = [pill_x - 44.0, pill_y, 36.0, pill_h];
        ui.rounded(
            eq_btn_rect[0],
            eq_btn_rect[1],
            eq_btn_rect[2],
            eq_btn_rect[3],
            pill_h * 0.5,
            my3_surface(),
        );
        ui.border(
            eq_btn_rect[0],
            eq_btn_rect[1],
            eq_btn_rect[2],
            eq_btn_rect[3],
            pill_h * 0.5,
            my3_border(),
        );
        ui.icon(
            Icon::MenuEquals,
            eq_btn_rect[0] + 9.0,
            eq_btn_rect[1] + 9.0,
            18.0,
            my3_accent(),
        );
        self.targets.push((eq_btn_rect, Action::OpenControlEditor));

        let brand_w = (eq_btn_rect[0] - 66.0).max(70.0);
        ui.text(Face::SemiBold, 16.0, 54.0, 10.0, my3_text(), "Rimefell");
        let fitted_version = ui.fit_text(Face::Regular, 11.0, &self.app_version, brand_w);
        ui.text(
            Face::Regular,
            11.0,
            54.0,
            30.0,
            my3_muted(),
            &fitted_version,
        );

        // Top-right Account Selector Pill with circular avatar head, username, and chevron.
        ui.rounded(pill_x, pill_y, pill_w, pill_h, pill_h * 0.5, my3_surface());
        ui.border(pill_x, pill_y, pill_w, pill_h, pill_h * 0.5, my3_border());
        ui.avatar_head_2d(pill_x + 6.0, pill_y + 4.0, 28.0, &account_name);
        if self.login.signed_in {
            ui.rounded(pill_x + 26.0, pill_y + 24.0, 9.0, 9.0, 4.5, my3_bg());
            ui.rounded(
                pill_x + 27.0,
                pill_y + 25.0,
                7.0,
                7.0,
                3.5,
                color::hex(0x59D98E, 255),
            );
        }
        let fitted_acct = ui.fit_text(Face::Medium, 13.5, &account_name, pill_w - 62.0);
        ui.text(
            Face::Medium,
            13.5,
            pill_x + 37.0,
            pill_y + 8.0,
            my3_text(),
            &fitted_acct,
        );
        ui.icon(
            Icon::ChevronDown,
            pill_x + pill_w - 22.0,
            pill_y + 12.0,
            12.0,
            my3_muted(),
        );
        self.targets
            .push(([pill_x, pill_y, pill_w, pill_h], Action::Account));

        // ---- Left Vertical Navigation Rail + Smooth Gliding Active Pill ----
        let sidebar_w = if w < 560.0 { 136.0 } else { 184.0 };
        ui.rounded(
            sidebar_w,
            56.0,
            1.0,
            (h - 68.0).max(10.0),
            0.0,
            my3_border(),
        );
        let nav_start_y = 62.0;
        let nav_step = ((h - nav_start_y - 14.0) / 6.0).clamp(36.0, 48.0);
        let nav_h = (nav_step - 5.0).clamp(32.0, 41.0);
        let selected_idx = Page::ALL
            .iter()
            .position(|p| *p == self.catalog.page)
            .unwrap_or(0);
        let target_nav_y = nav_start_y + selected_idx as f32 * nav_step;
        let has_any_modal = self.catalog.project_modal.is_some()
            || self.catalog.fm_modal.is_some()
            || self.chooser.is_some()
            || self.login.visible
            || self.setup_destination_open
            || !self.notices.is_empty()
            || self.news.is_some()
            || self.exit_confirmation;
        self.anim.step(
            self.catalog.page,
            self.catalog.settings_category,
            target_nav_y,
            has_any_modal,
            self.catalog.sections,
        );

        // ---- Rimefell shell ----
        // The twelve-page shell draws instead of the client's own pages when this is true, and the
        // client's own pages draw as they originally did when it is false.
        //
        // It was false, which is why 0.2.14 shipped the original launcher: every screen drawn from
        // rimefell_ui.rs was in the build but never reached, because this one flag sent the draw to
        // the client's own pages in every state. That is the whole cause of the old home screen
        // appearing on the phone. The home screen the user approved is the shell, so it is on.
        const RIMEFELL_SHELL: bool = true;
        if RIMEFELL_SHELL && !SHELL_BROKEN.with(|b| b.get()) {
            use crate::ha_launcher::rimefell_ui;
            self.targets.clear();
            crate::ha_launcher::rimefell_servers::tick();
            let account = self
                .login
                .profile
                .clone()
                .unwrap_or_else(|| self.catalog.config.name.clone());
            let servers = crate::ha_launcher::rimefell_servers::rows();
            // The population the server list last reported: the sum of the servers that
            // answered. Nothing answered yet means no readout, not a made-up zero.
            let online_total: u32 = servers.iter().filter(|row| row.up).map(|row| row.online).sum();
            // The profile the launcher has selected, named the way the settings name it.
            let profile_label = {
                let custom = self.catalog.config.custom_profile_name.trim();
                if custom.is_empty() {
                    // Profile 0 is the game folder itself, and the launcher calls it Default
                    // everywhere else. The chip said "Profile 1", which names a profile the board
                    // does not have.
                    if self.catalog.config.profile == 0 {
                        "Default".to_string()
                    } else {
                        format!("Profile {}", self.catalog.config.profile + 1)
                    }
                } else {
                    custom.to_owned()
                }
            };
            // The launcher's saved UI scale, read every frame so a change in settings applies at once.
            rimefell_ui::set_ui_scale(self.catalog.config.ui_scale_percent);
            let view = rimefell_ui::View {
                active: rimefell_ui::active(),
                account: &account,
                online: (online_total > 0).then_some(online_total),
                unread: None,
                launching: self.launching,
                servers: &servers,
                status: (!self.catalog.status.is_empty()).then_some(self.catalog.status.as_str()),
                query: &self.catalog.query,
                searching: self.catalog.editing == Some("search"),
                profile: &profile_label,
                profile_index: self.catalog.config.profile as usize,
            };
            let safe = Self::rimefell_safe_area(ui.density);
            // The shell's lists come from a snapshot built off the draw thread. The walk for the
            // profiles, the mods and the screenshots used to run inside the draw every two seconds,
            // which is one long frame the player feels; the draw now only clones what the worker has
            // already built, and builds it once synchronously when there is nothing yet.
            let profile_now = self.catalog.config.profile;
            let game_home = self.catalog.config.game_home(&self.home);
            ensure_shell_worker(profile_now, self.home.clone(), game_home.clone());
            let snapshot = match shell_snapshot_matching(profile_now, &self.home) {
                Some(ready) => ready,
                None => {
                    let built = build_shell_snapshot(profile_now, &self.home, &game_home);
                    publish_shell_snapshot(built.clone());
                    built
                }
            };
            rimefell_ui::set_lists(snapshot.instances, snapshot.mods);
            crate::ha_launcher::rimefell_ui::set_screenshots(snapshot.shots);
            // The player's own screenshots, straight out of the game folder. Refreshed with the same
            // two-second cadence as the lists: reading the folder and cloning the names on every
            // frame was the last per-frame filesystem read on the shell's path.
            // What the pill can honestly say: the client prepares the game on its own setup screen,
            // so this only reports the three states it really has.
            rimefell_ui::set_launch(if self.launching {
                rimefell_ui::LaunchView::Starting {
                    cancelable: self.launch_pending_tick,
                }
            } else if crate::ha_launcher::client::official_install::ready(&self.home) {
                rimefell_ui::LaunchView::Ready
            } else {
                rimefell_ui::LaunchView::SetupRequired
            });
            for hit in rimefell_ui::draw(&mut ui, w, h, safe, &view) {
                self.targets.push((hit.rect, Action::Rimefell(hit.act)));
            }
            if let Some(action) = self.pending_focus.take() {
                self.focus = self.targets.iter().position(|(_, a)| *a == action);
            }
            // The client's own modals draw on top of the shell, and nothing else of the client's
            // drawing runs: the old pages used to draw under the new screen whenever a modal was
            // up, which is why the phone showed both launchers at once.
            self.draw_overlays(&mut ui, w, h, ime_top_dp);
            // No draw_press_feedback here: the shell draws its own press wash and hairline, and the
            // old layer's version put a white fill and a 2px ring at its own radius on top, which is
            // the ring that did not follow the chip's corners and lingered after release.
            if !self.anim.intro_done {
                if self.anim.intro_elapsed >= 1.55 {
                    self.anim.intro_done = true;
                } else {
                    ui.draw_sunrise_intro(self.anim.intro_elapsed, 1.0, "");
                    self.targets.clear();
                    self.targets.push(([0.0, 0.0, w, h], Action::SkipIntro));
                }
            }
            ui.finish();
            if !r.render(&game::loading_frame(&b))? && !b.patches.is_empty() {
                crate::ha_launcher::client::ui_theme::reset_atlas();
            }
            return Ok(());
        }

        {
        // The client's own pages, drawn in every state: with the shell off this is the launcher
        // the player sees, overlays included, exactly as it was before the shell existed.

        // Draw gliding MY3 active indicator pill
        ui.rounded(
            10.0,
            self.anim.nav_pill_y,
            sidebar_w - 20.0,
            nav_h,
            nav_h * 0.5,
            my3_nav_active(),
        );

        for (i, page) in Page::ALL.iter().enumerate() {
            let nx = 10.0;
            let ny = nav_start_y + i as f32 * nav_step;
            let nw = sidebar_w - 20.0;
            let selected = *page == self.catalog.page;
            let fg = if selected { my3_text() } else { my3_muted() };
            ui.icon(
                page_icon(*page),
                nx + 14.0,
                ny + (nav_h - 17.0) * 0.5,
                17.0,
                fg,
            );
            let label = ui.fit_text(Face::Medium, 13.5, page.name(), nw - 42.0);
            ui.text(
                Face::Medium,
                13.5,
                nx + 39.0,
                ny + (nav_h - 19.0) * 0.5,
                fg,
                &label,
            );
            self.targets
                .push(([nx, ny, nw, nav_h], Action::Page(*page)));
        }

        // ---- Main Content Area (with smooth slide transition offset) ----
        let content_x = sidebar_w + 22.0;
        let content_w = (w - content_x - 22.0).max(160.0);
        let compact = content_w < 430.0;
        // One frame's sizes, from the surface and the content box. Pages that have not moved onto it
        // yet read the same numbers they always did.
        let layout = Layout::new(w, h, sidebar_w);
        let page = self.catalog.page;
        let slide_y = self.anim.page_slide;

        // When any catalog item (Mod, Pack, Shader) is downloading/installing, take the entire
        // middle screen to show the MY3 downloading view with Speed, ETA, and Steps.
        if let Some((source_id, _)) = self
            .catalog
            .downloading
            .as_ref()
            .filter(|_| self.catalog.busy())
        {
            let frac = self.catalog.progress_fraction().clamp(0.0, 1.0);
            self.anim.progress_smooth += (frac - self.anim.progress_smooth) * 0.25;
            let smooth_frac = self.anim.progress_smooth.clamp(0.04, 1.0);
            let total_mib = f64::from(self.catalog.downloading_size_mib.max(1.0));
            let done_mib = (total_mib * f64::from(frac)).clamp(0.0, total_mib);
            let title = if self.catalog.downloading_title.is_empty() {
                "Downloading add-on...".to_owned()
            } else {
                format!("Installing {}", self.catalog.downloading_title)
            };
            let sub_left = format!(
                "Minecraft 26.3 • {} • Profile {}",
                source_id.label(),
                self.catalog.config.profile + 1
            );
            let sub_right = format!("{done_mib:.1} / {total_mib:.1} MiB ({:.0}%)", frac * 100.0);
            let stage = self.catalog.progress_stage();
            let step_idx = if frac < 0.15 {
                0
            } else if frac < 0.72 {
                1
            } else if frac < 0.92 {
                2
            } else {
                3
            };
            draw_my3_progress_view(
                &mut ui,
                &mut self.targets,
                content_x,
                content_w,
                h,
                &title,
                &sub_left,
                &sub_right,
                &self.catalog.transfer.speed_label(),
                &self.catalog.transfer.eta_label(done_mib, total_mib),
                step_idx,
                &["Resolve", "Download", "Verify", "Install"],
                smooth_frac,
                self.anim.shimmer_phase,
                &stage,
                self.catalog.is_paused(),
                Action::PauseCatalogDownload,
                Action::CancelCatalogDownload,
            );
        } else if page == Page::Play {
            use crate::ha_launcher::client::official_install::InstallStage;
            let installed = crate::ha_launcher::client::official_install::ready(&self.home);
            let installing = self.worker.is_some();
            let progress = *self
                .install
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if installing {
                let current = InstallStage::ALL
                    .iter()
                    .position(|s| *s == progress.stage)
                    .unwrap_or(0);
                let fraction = if progress.total > 0 {
                    progress.done as f32 / progress.total as f32
                } else {
                    0.0
                };
                let overall = ((current as f32 + fraction.clamp(0.0, 1.0)) / 6.0).clamp(0.02, 1.0);
                self.anim.progress_smooth += (overall - self.anim.progress_smooth) * 0.25;
                let smooth_overall = self.anim.progress_smooth.clamp(0.02, 1.0);
                let (done_mib, total_mib) =
                    if progress.stage == InstallStage::Download && progress.total > 0 {
                        (
                            progress.done as f64 / 1_048_576.0,
                            progress.total as f64 / 1_048_576.0,
                        )
                    } else {
                        (55.3 * f64::from(overall), 55.3)
                    };
                let paused = self.install_paused.load(Ordering::Relaxed);
                self.install_transfer.observe(done_mib, paused);
                let sub_left = format!(
                    "Minecraft 26.3 • Profile {}",
                    self.catalog.config.profile + 1
                );
                let sub_right = format!(
                    "{done_mib:.1} / {total_mib:.1} MiB ({:.0}%)",
                    overall * 100.0
                );
                let stage_text = match progress.stage {
                    InstallStage::Download => "Downloading Java Edition 26.3 client.jar",
                    other => other.label(),
                };
                draw_my3_progress_view(
                    &mut ui,
                    &mut self.targets,
                    content_x,
                    content_w,
                    h,
                    "Getting your game ready",
                    &sub_left,
                    &sub_right,
                    &self.install_transfer.speed_label(),
                    &self.install_transfer.eta_label(done_mib, total_mib),
                    current,
                    &[
                        "Manifest",
                        "Metadata",
                        "Client JAR",
                        "Verify",
                        "Extract",
                        "Ready",
                    ],
                    smooth_overall,
                    self.anim.shimmer_phase,
                    stage_text,
                    paused,
                    Action::PauseInstall,
                    Action::CancelInstall,
                );
            } else {
                let card_y = layout.card_y + slide_y;
                let card_h = layout.card_h;
                ui.rounded(content_x, card_y, content_w, card_h, 20.0, my3_surface());
                ui.border(content_x, card_y, content_w, card_h, 20.0, my3_border());

                // The card's picture: the cave, cropped around the Warden, filling the card edge to
                // edge and rounded to the card's own corners, darkened where the card's own words
                // sit on it. One key, so a world's picture can take its place later without touching
                // this code. A missing picture leaves the plain card.
                const CARD_PICTURE: &str = "card";
                paint_card(
                    &mut ui,
                    CARD_PICTURE,
                    content_x,
                    card_y,
                    content_w,
                    card_h,
                    0.62,
                    0.45,
                    20.0,
                    0.86,
                    0.12,
                );

                ui.text(
                    Face::SemiBold,
                    23.0,
                    content_x + 22.0,
                    card_y + 18.0,
                    my3_text(),
                    if installed {
                        "Ready to play"
                    } else if compact {
                        "Your Java worlds"
                    } else {
                        "Your Java worlds, on Android"
                    },
                );
                ui.text(
                    Face::Regular,
                    14.0,
                    content_x + 22.0,
                    card_y + 52.0,
                    my3_muted(),
                    &format!(
                        "Minecraft 26.3 • Profile {} • {}",
                        self.catalog.config.profile + 1,
                        self.catalog.config.renderer.label()
                    ),
                );

                let btn_y = layout.action_y + slide_y;
                let play_w = content_w.min(256.0);
                let is_launching = self.launching;
                if is_launching {
                    let radius = 19.0;
                    ui.rounded(content_x, btn_y, play_w, 46.0, radius, my3_accent_soft());
                    ui.stroke_rounded(content_x, btn_y, play_w, 46.0, radius, 1.6, my3_accent());
                    let bar_w = (play_w - 28.0).max(40.0);
                    let bar_x = content_x + 14.0;
                    let bar_y = btn_y + 34.0;
                    ui.rounded(bar_x, bar_y, bar_w, 5.0, 2.5, my3_track());
                    let sw = (bar_w * 0.36).clamp(24.0, bar_w);
                    let sx = bar_x + (bar_w - sw) * self.anim.shimmer_phase.clamp(0.0, 1.0);
                    ui.rounded(sx, bar_y, sw, 5.0, 2.5, my3_accent());
                    ui.centered_fit(
                        Face::SemiBold,
                        15.0,
                        [content_x + 12.0, btn_y + 4.0, play_w - 24.0, 26.0],
                        my3_text(),
                        if installed {
                            "Starting Rimefell…"
                        } else {
                            "Opening setup…"
                        },
                    );
                } else {
                    button(
                        &mut ui,
                        &mut self.targets,
                        [content_x, btn_y, play_w, 46.0],
                        if self.error.is_some() {
                            "Try again"
                        } else if installed {
                            "Play Minecraft 26.3"
                        } else {
                            "Set up Rimefell"
                        },
                        Action::Play,
                        true,
                    );
                }
                // The profile switch has its own line under the play button, so it stays reachable
                // on a phone instead of being dropped when the row cannot hold both.
                if !is_launching {
                    button(
                        &mut ui,
                        &mut self.targets,
                        [content_x, btn_y + 56.0, play_w.min(180.0), 40.0],
                        &format!("Profile {} v", self.catalog.config.profile + 1),
                        Action::Profile,
                        false,
                    );
                }
            }
        } else if page == Page::Skins {
            self.wardrobe.draw(
                &mut ui,
                &mut self.targets,
                self.catalog.scroll,
                content_x,
                content_w,
                62.0 + slide_y,
            );
            self.list_view = Some(self.wardrobe.view);
            self.catalog.scroll = self.catalog.scroll.min(self.wardrobe.view[2]);
        } else if page.is_catalog() {
            let header_y = 62.0 + slide_y;
            let header_title = if page == Page::Mods {
                "Mods"
            } else if page == Page::Shaders {
                "Shader Packs"
            } else {
                "Resource Packs"
            };
            // The source switch sits on the header's trailing edge, so it takes its width first and
            // the page title is fitted into what is left: the two segments shrink on a narrow content
            // box instead of sliding over the title.
            let mut seg_w = 100.0;
            if page == Page::Shaders {
                let title_natural = ui.measure(Face::SemiBold, 19.0, header_title);
                seg_w = ((content_w - title_natural - 18.0 - 6.0) / 2.0).clamp(56.0, 100.0);
            }
            let header_max = if page == Page::Shaders {
                (content_w - (seg_w * 2.0 + 6.0) - 12.0).max(60.0)
            } else {
                content_w
            };
            let fitted_header = ui.fit_text(Face::SemiBold, 19.0, header_title, header_max);
            ui.text(
                Face::SemiBold,
                19.0,
                content_x,
                header_y,
                my3_text(),
                &fitted_header,
            );
            // Starling: only shader packs have two sources; the Mods page lists the registry alone.
            if page == Page::Shaders {
                use crate::ha_launcher::shader_catalog::Origin;
                for (i, origin) in [Origin::Sunrise, Origin::Modrinth].into_iter().enumerate() {
                    let rx = content_x + content_w - (2 - i) as f32 * (seg_w + 6.0) + 6.0;
                    let rect = [rx, header_y - 2.0, seg_w, 30.0];
                    let active = (if page == Page::Mods {
                        self.catalog.config.mod_source
                    } else {
                        self.catalog.config.shader_source
                    }) == origin;
                    button(
                        &mut ui,
                        &mut self.targets,
                        rect,
                        origin.source().label(),
                        if page == Page::Mods {
                            Action::ModSource(origin)
                        } else {
                            Action::ShaderSource(origin)
                        },
                        active,
                    );
                }
            }

            // Search bar + Search button + Open folder / Import file pills
            let search_y = 98.0 + slide_y;
            let search_btn_w = 98.0;
            let field_w = (content_w - search_btn_w - 8.0).max(120.0);
            let search_hint = if page == Page::Mods {
                "Search mods or paste .smod HTTPS link..."
            } else {
                "Search catalog..."
            };
            let search_rect = ui.text_field(
                content_x,
                search_y,
                field_w,
                36.0,
                "",
                &self.catalog.query,
                search_hint,
                self.catalog.editing == Some("search"),
            );
            self.targets.push((search_rect, Action::Field("search")));

            button(
                &mut ui,
                &mut self.targets,
                [content_x + field_w + 8.0, search_y, search_btn_w, 36.0],
                if page == Page::Mods && self.catalog.query.trim().starts_with("https://") {
                    "Import .smod"
                } else {
                    "Search"
                },
                Action::Search,
                true,
            );

            let kind = match page {
                Page::Mods => crate::ha_launcher::client::content_files::Kind::Mods,
                Page::Shaders => crate::ha_launcher::client::content_files::Kind::Shaders,
                _ => crate::ha_launcher::client::content_files::Kind::Packs,
            };
            let sub_y = 140.0 + slide_y;
            button(
                &mut ui,
                &mut self.targets,
                [content_x, sub_y, 114.0, 29.0],
                "Open folder",
                Action::OpenFolder(kind),
                false,
            );
            button(
                &mut ui,
                &mut self.targets,
                [content_x + 122.0, sub_y, 114.0, 29.0],
                "Import file",
                Action::Import(kind),
                false,
            );
            if !compact {
                let status_line = self.error.as_deref().unwrap_or(&self.catalog.status);
                let fitted_status = ui.fit_text(
                    Face::Regular,
                    12.5,
                    status_line,
                    (content_w - 248.0).max(60.0),
                );
                ui.text(
                    Face::Regular,
                    12.5,
                    content_x + 246.0,
                    sub_y + 5.0,
                    my3_muted(),
                    &fitted_status,
                );
            }

            let bundled: Vec<_> = if page == Page::Mods {
                let query = self.catalog.query.to_lowercase();
                crate::ha_launcher::client::mod_list::ANDROID_BUNDLED
                    .into_iter()
                    .filter(|(id, title, _)| {
                        id.contains(&query) || title.to_lowercase().contains(&query)
                    })
                    .collect()
            } else {
                Vec::new()
            };
            let catalog_rows: Vec<_> = self
                .catalog
                .results
                .iter()
                .enumerate()
                .filter(|(_, p)| {
                    !(page == Page::Mods
                        && p.source == crate::ha_launcher::browser::SourceId::Sunrise
                        && crate::ha_launcher::client::mod_list::ANDROID_BUNDLED
                            .iter()
                            .any(|(id, _, _)| *id == p.id))
                })
                .collect();
            let row_h = 72.0;
            let row_count = bundled.len() + catalog_rows.len();
            let top = 176.0 + slide_y;
            let bottom = h - 46.0;
            self.catalog.scroll = self
                .catalog
                .scroll
                .clamp(0.0, (row_count as f32 * row_h - (bottom - top)).max(0.0));
            self.list_view = Some([
                top,
                bottom,
                (row_count as f32 * row_h - (bottom - top)).max(0.0),
            ]);

            let fallback_icon = page_icon(page);
            ui.set_clip(Some([
                content_x - 2.0,
                top,
                content_w + 4.0,
                (bottom - top).max(1.0),
            ]));

            for (row, (id, title, description)) in bundled.iter().enumerate() {
                let y = top + row as f32 * row_h - self.catalog.scroll;
                let enabled = self.catalog.bundled_enabled.contains(*id);
                let card_rect = [content_x, y, content_w - 118.0, 64.0];
                let btn_rect = [content_x + content_w - 112.0, y + 13.0, 100.0, 38.0];
                self.list_targets
                    .push((card_rect, Action::OpenBundledProject(id)));
                self.list_targets
                    .push((btn_rect, Action::ToggleBundled(id)));
                if y + 64.0 < top || y > bottom {
                    continue;
                }
                ui.rounded(content_x, y, content_w, 64.0, 14.0, my3_card_bg());
                ui.border(content_x, y, content_w, 64.0, 14.0, my3_card_border());

                // Project icon: fetched Modrinth PFP if available, else MY3 vector icon badge.
                let drawn_icon = if let Some((iw, ih, rgba)) = self.catalog.icons.get(*id) {
                    ui.image(id, *iw, *ih, rgba, content_x + 10.0, y + 10.0, 44.0, 44.0)
                } else {
                    false
                };
                if !drawn_icon {
                    ui.rounded(
                        content_x + 10.0,
                        y + 10.0,
                        44.0,
                        44.0,
                        12.0,
                        my3_accent_soft(),
                    );
                    ui.icon(
                        fallback_icon,
                        content_x + 21.0,
                        y + 21.0,
                        22.0,
                        my3_accent(),
                    );
                }

                // Badge chip ("Built-in • Tap for info")
                let text_max = (content_w - 190.0).max(80.0);
                let fitted_title = ui.fit_text(Face::SemiBold, 15.0, title, text_max);
                let rich_desc = self
                    .catalog
                    .enriched_summaries
                    .get(*id)
                    .map_or(*description, String::as_str);
                let summary = ui.fit_text(Face::Regular, 12.5, rich_desc, text_max);
                ui.text(
                    Face::SemiBold,
                    15.0,
                    content_x + 64.0,
                    y + 8.0,
                    my3_text(),
                    &fitted_title,
                );
                ui.text(
                    Face::Regular,
                    12.5,
                    content_x + 64.0,
                    y + 28.0,
                    my3_muted(),
                    &summary,
                );
                ui.text(
                    Face::Medium,
                    11.0,
                    content_x + 64.0,
                    y + 45.0,
                    my3_accent(),
                    "Sunrise Built-in • Tap for versions, Modrinth info & screenshots",
                );
                if let Some(c) = ui.clip_rect(card_rect) {
                    self.targets.push((c, Action::OpenBundledProject(id)));
                }
                button(
                    &mut ui,
                    &mut self.targets,
                    btn_rect,
                    if enabled { "Installed" } else { "Install" },
                    Action::ToggleBundled(id),
                    !enabled,
                );
            }

            for (row, (i, p)) in catalog_rows.into_iter().enumerate() {
                let y = top + (row + bundled.len()) as f32 * row_h - self.catalog.scroll;
                let download = self.catalog.download_label(p);
                let card_rect = [content_x, y, content_w - 118.0, 64.0];
                let btn_rect = [content_x + content_w - 112.0, y + 13.0, 100.0, 38.0];
                self.list_targets.push((card_rect, Action::OpenProject(i)));
                if download.is_none() {
                    self.list_targets.push((btn_rect, Action::Install(i)));
                }
                if y + 64.0 < top || y > bottom {
                    continue;
                }
                ui.rounded(content_x, y, content_w, 64.0, 14.0, my3_card_bg());
                ui.border(content_x, y, content_w, 64.0, 14.0, my3_card_border());

                // Project icon: fetched RGBA icon if ready, else MY3 vector icon badge.
                let drawn_icon = if let Some((iw, ih, rgba)) = self.catalog.icons.get(&p.id) {
                    ui.image(
                        &p.id,
                        *iw,
                        *ih,
                        rgba,
                        content_x + 10.0,
                        y + 10.0,
                        44.0,
                        44.0,
                    )
                } else {
                    false
                };
                if !drawn_icon {
                    ui.rounded(
                        content_x + 10.0,
                        y + 10.0,
                        44.0,
                        44.0,
                        12.0,
                        my3_accent_soft(),
                    );
                    ui.icon(
                        fallback_icon,
                        content_x + 21.0,
                        y + 21.0,
                        22.0,
                        my3_accent(),
                    );
                }

                let text_max = (content_w - 190.0).max(80.0);
                let title = ui.fit_text(Face::SemiBold, 15.0, &p.title, text_max);
                let rich_summary = if crate::ha_launcher::catalog::native_unsupported(p) {
                    "Native .hnmod temporarily unsupported on Android; built-in mods are available."
                } else {
                    self.catalog
                        .enriched_summaries
                        .get(&p.id)
                        .map_or(p.summary.as_str(), String::as_str)
                };
                let summary = ui.fit_text(Face::Regular, 12.5, rich_summary, text_max);
                ui.text(
                    Face::SemiBold,
                    15.0,
                    content_x + 64.0,
                    y + 8.0,
                    my3_text(),
                    &title,
                );
                ui.text(
                    Face::Regular,
                    12.5,
                    content_x + 64.0,
                    y + 28.0,
                    my3_muted(),
                    &summary,
                );
                let meta_tag = if p.downloads > 0 {
                    format!(
                        "{} • {} downloads • Tap for versions & screenshots",
                        p.source.label(),
                        format_downloads(p.downloads)
                    )
                } else {
                    format!(
                        "{} • Tap for versions, description & screenshots",
                        p.source.label()
                    )
                };
                let fitted_meta = ui.fit_text(Face::Medium, 11.0, &meta_tag, text_max);
                ui.text(
                    Face::Medium,
                    11.0,
                    content_x + 64.0,
                    y + 45.0,
                    my3_accent(),
                    &fitted_meta,
                );
                if let Some(c) = ui.clip_rect(card_rect) {
                    self.targets.push((c, Action::OpenProject(i)));
                }

                if let Some(state) = download {
                    ui.rounded(
                        btn_rect[0],
                        btn_rect[1],
                        btn_rect[2],
                        btn_rect[3],
                        19.0,
                        my3_surface_high(),
                    );
                    ui.icon(
                        Icon::Check,
                        btn_rect[0] + 10.0,
                        btn_rect[1] + 11.0,
                        15.0,
                        my3_accent(),
                    );
                    ui.text(
                        Face::Medium,
                        13.0,
                        btn_rect[0] + 28.0,
                        btn_rect[1] + 9.0,
                        my3_text(),
                        &state,
                    );
                    if let Some(c) = ui.clip_rect(btn_rect) {
                        self.targets.push((c, Action::OpenProject(i)));
                    }
                } else {
                    button(
                        &mut ui,
                        &mut self.targets,
                        btn_rect,
                        self.catalog.install_button(p),
                        Action::Install(i),
                        true,
                    );
                }
            }

            ui.set_clip(None);
            let pager_y = h - 42.0;
            button(
                &mut ui,
                &mut self.targets,
                [content_x, pager_y, 102.0, 32.0],
                "Previous",
                Action::Previous,
                false,
            );
            button(
                &mut ui,
                &mut self.targets,
                [content_x + 110.0, pager_y, 102.0, 32.0],
                "Next",
                Action::Next,
                false,
            );
        } else if page == Page::Installed {
            self.draw_installed(&mut ui, content_x, content_w, h, compact, slide_y);
        } else {
            self.draw_settings_page(
                &mut ui, content_x, content_w, h, compact, slide_y, ime_top_dp,
            );
        }

        // Bottom status strip when not in a full-screen progress dialog.
        let in_progress_dialog = (page == Page::Play && self.worker.is_some())
            || (self.catalog.downloading.is_some() && self.catalog.busy());
        if !in_progress_dialog {
            // The project's links (Discord, GitHub) at the bottom right of Play and Settings.
            let links = page == Page::Play
                || (page == Page::Settings
                    && self.catalog.settings_category == SettingsCategory::Overview);
            let status = self.error.as_deref().unwrap_or(&self.catalog.status);
            if !status.is_empty() && !page.is_catalog() {
                let reserved = if links { 316.0 } else { 116.0 };
                let fitted = ui.fit_text(
                    Face::Regular,
                    12.5,
                    status,
                    (content_w - reserved).max(60.0),
                );
                ui.text(
                    Face::Regular,
                    12.5,
                    content_x,
                    h - 32.0,
                    my3_muted(),
                    &fitted,
                );
            }
            if links {
                button(
                    &mut ui,
                    &mut self.targets,
                    [w - 318.0, h - 38.0, 92.0, 28.0],
                    "News",
                    Action::News,
                    false,
                );
                button(
                    &mut ui,
                    &mut self.targets,
                    [w - 218.0, h - 38.0, 92.0, 28.0],
                    "Discord",
                    Action::Discord,
                    false,
                );
                button(
                    &mut ui,
                    &mut self.targets,
                    [w - 118.0, h - 38.0, 92.0, 28.0],
                    "GitHub",
                    Action::Repository,
                    false,
                );
            }
        }

        }

        self.draw_overlays(&mut ui, w, h, ime_top_dp);
        if let Some(action) = self.pending_focus.take() {
            self.focus = self.targets.iter().position(|(_, a)| *a == action);
        }
        if let Some(index) = self.focus
            && let Some(([x, y, w, h], _)) = self.targets.get(index)
        {
            ui.border(*x - 2.0, *y - 2.0, *w + 4.0, *h + 4.0, 12.0, my3_accent());
            self.cursor = (
                f64::from((x + w / 2.0) * ui.density),
                f64::from((y + h / 2.0) * ui.density),
            );
        }
        self.draw_press_feedback(&mut ui);
        crate::ha_launcher::documents::draw_ui(&mut ui);
        if !self.anim.intro_done {
            if self.anim.intro_elapsed >= 1.55 {
                self.anim.intro_done = true;
            } else {
                ui.draw_sunrise_intro(self.anim.intro_elapsed, 1.0, "");
                self.targets.clear();
                self.list_targets.clear();
                self.targets.push(([0.0, 0.0, w, h], Action::SkipIntro));
            }
        }
        // A shell that failed says so on the screen. Drawing the old launcher and saying nothing
        // looked like the new interface had simply vanished.
        if let Some(message) = SHELL_ERROR.with(|e| e.borrow().clone()) {
            let bar = 30.0;
            ui.fill(0.0, 0.0, w, bar, crate::ha_launcher::client::hud::rgba(120, 24, 24, 235));
            ui.text(Face::Medium, 12.0, 10.0, bar * 0.68, 0xFFFFFFFF, &message);
        }
        ui.finish();

        if !r.render(&game::loading_frame(&b))? && !b.patches.is_empty() {
            // A suspended/lost surface skips the frame, including its glyph
            // uploads. Rebuild them next time instead of caching invisible text.
            crate::ha_launcher::client::ui_theme::reset_atlas();
        }
        Ok(())
    }

    /// The client's own modals, drawn over whatever page drew: the setup question, the chooser, the
    /// login, the file manager, diagnostics, news, notices and the exit question. With the shell on
    /// this is the only part of the client's own drawing that still runs, so the old pages cannot
    /// show through underneath the new screen.
    fn draw_overlays(&mut self, ui: &mut Ui, w: f32, h: f32, ime_top_dp: Option<f32>) {
        // Material You 3 Project Detail Modal (Versions, Modrinth Description, Gallery Screenshots)
        if self.catalog.project_modal.is_some() {
            self.draw_project_modal(ui, w, h);
        }

        if self.login.visible {
            self.list_targets.clear();
            self.list_view = None;
            self.login.draw(
                ui,
                &mut self.targets,
                &self.catalog.config.name,
                self.catalog.editing,
                self.anim.modal_anim,
            );
        }
        if let Some(chooser) = &mut self.chooser {
            chooser.draw(ui, &mut self.targets, self.anim.modal_anim);
            self.list_targets = chooser.navigation(ui.w);
            self.list_view = Some(chooser.viewport(ui.h));
        }
        if let Some([top, bottom, maximum]) = self.list_view
            && maximum > 0.0
            && bottom > top
            && self.catalog.project_modal.is_none()
        {
            let scroll = self
                .chooser
                .as_ref()
                .map_or(self.catalog.scroll, |c| c.scroll);
            let height = bottom - top;
            let thumb = (height * height / (height + maximum)).max(20.0).min(height);
            let y = top + (height - thumb) * (scroll / maximum).clamp(0.0, 1.0);
            // The list's scrollbar, in the shell's greys: it sits on top of the new screen and the
            // old theme's border colour showed as a lighter line against it.
            let track = crate::ha_launcher::client::hud::rgba(255, 255, 255, 18);
            let grip = crate::ha_launcher::client::hud::rgba(255, 255, 255, 90);
            ui.rounded(w - 10.0, top, 4.0, height, 2.0, track);
            ui.rounded(w - 10.0, y, 4.0, thumb, 2.0, grip);
        }
        if self.catalog.fm_modal.is_some() {
            self.draw_fm_modal(ui, w, h, ime_top_dp);
        }
        if self.diagnostics_modal_open {
            self.draw_diagnostics_summary_modal(ui, w, h);
        }
        if self.setup_destination_open {
            // Drawn in the shell's own palette rather than the client's old theme: this dialog is
            // the first thing a new player sees on top of the new screen, and the old one's surface
            // colour and outlined buttons read as a different app sitting on top.
            use crate::ha_launcher::rimefell_design as shell;
            let dim = crate::ha_launcher::client::hud::rgba(255, 255, 255, 150);
            let faint = crate::ha_launcher::client::hud::rgba(255, 255, 255, 110);
            self.targets.clear();
            self.list_targets.clear();
            self.list_view = None;
            // Laid out inside the shell's own frame: the same safe area, letterbox and UI scale the
            // screen behind it uses, so a dialog cannot sit off the frame or ignore the UI scale.
            let [fx, fy, fw, fh] = crate::ha_launcher::rimefell_ui::frame_bounds(
                w,
                h,
                Self::rimefell_safe_area(ui.density),
                ui.density,
            );
            let k = (fh / h).clamp(0.6, 1.6);
            ui.fill(0.0, 0.0, w, h, crate::ha_launcher::client::hud::rgba(0, 0, 0, 190));
            let width = (fw - 32.0 * k).min(460.0 * k);
            let height = 200.0 * k;
            let x = fx + (fw - width) * 0.5;
            let y = fy + (fh - height) * 0.5;
            ui.rounded(x, y, width, height, 18.0 * k, shell::H2_PANEL);
            ui.text(Face::SemiBold, 19.0 * k, x + 22.0 * k, y + 34.0 * k, shell::TEXT, "Set up Rimefell");
            ui.text(
                Face::Regular,
                14.0 * k,
                x + 22.0 * k,
                y + 62.0 * k,
                dim,
                "What should open after setup?",
            );
            ui.text(
                Face::Regular,
                13.0 * k,
                x + 22.0 * k,
                y + 86.0 * k,
                faint,
                "Change this later in Settings > Launcher.",
            );
            let bw = (width - 64.0 * k) / 3.0;
            for (index, (label, action, primary)) in [
                ("Cancel", Action::Dismiss, false),
                (
                    "Launcher",
                    Action::ChooseSetupDestination(false),
                    !self.catalog.config.open_directly,
                ),
                (
                    "Game",
                    Action::ChooseSetupDestination(true),
                    self.catalog.config.open_directly,
                ),
            ]
            .into_iter()
            .enumerate()
            {
                let bx = x + 22.0 * k + index as f32 * (bw + 10.0 * k);
                let by = y + 122.0 * k;
                let bh = 44.0 * k;
                let (face, ink) = if primary {
                    (shell::H2_VIOLET, shell::TEXT)
                } else {
                    (shell::H2_FIELD, dim)
                };
                ui.rounded(bx, by, bw, bh, 12.0 * k, face);
                let tw = ui.measure(Face::SemiBold, 15.0 * k, label);
                ui.text(
                    Face::SemiBold,
                    15.0 * k,
                    bx + (bw - tw) * 0.5,
                    by + bh * 0.5 + 5.0 * k,
                    ink,
                    label,
                );
                self.targets.push(([bx, by, bw, bh], action));
            }
        }
        if self.news.is_some() {
            self.draw_news(ui, w, h);
        }
        if !self.notices.is_empty() {
            self.draw_notice(ui, w, h);
        }
        if self.exit_confirmation {
            // Same palette as the setup question: the shell's panel, flat fills, no outlines.
            use crate::ha_launcher::rimefell_design as shell;
            let dim = crate::ha_launcher::client::hud::rgba(255, 255, 255, 150);
            self.targets.clear();
            self.list_targets.clear();
            self.list_view = None;
            let modal_t = self.anim.modal_anim.clamp(0.2, 1.0);
            // Laid out inside the shell's own frame: the same safe area, letterbox and UI scale the
            // screen behind it uses, so a dialog cannot sit off the frame or ignore the UI scale.
            let [fx, fy, fw, fh] = crate::ha_launcher::rimefell_ui::frame_bounds(
                w,
                h,
                Self::rimefell_safe_area(ui.density),
                ui.density,
            );
            let k = (fh / h).clamp(0.6, 1.6);
            ui.fill(
                0.0,
                0.0,
                w,
                h,
                crate::ha_launcher::client::hud::rgba(0, 0, 0, (190.0 * modal_t) as u8),
            );
            let scale_in = 0.94 + 0.06 * modal_t;
            let width = (fw - 32.0 * k).min(380.0 * k) * scale_in;
            let height = 172.0 * k;
            let x = fx + (fw - width) * 0.5;
            let y = fy + (fh - height) * 0.5 + (1.0 - modal_t) * 8.0 * k;
            ui.rounded(x, y, width, height, 18.0 * k, shell::H2_PANEL);
            ui.text(
                Face::SemiBold,
                19.0 * k,
                x + 22.0 * k,
                y + 34.0 * k,
                shell::TEXT,
                "Exit Rimefell?",
            );
            let bw = (width - 52.0 * k) * 0.5;
            for (index, (label, action, primary)) in [
                ("Cancel", Action::Dismiss, false),
                ("Exit", Action::ConfirmExit, true),
            ]
            .into_iter()
            .enumerate()
            {
                let bx = x + 20.0 * k + index as f32 * (bw + 12.0 * k);
                let by = y + 96.0 * k;
                let bh = 44.0 * k;
                let (face, ink) = if primary {
                    (shell::H2_VIOLET, shell::TEXT)
                } else {
                    (shell::H2_FIELD, dim)
                };
                ui.rounded(bx, by, bw, bh, 12.0 * k, face);
                let tw = ui.measure(Face::SemiBold, 15.0 * k, label);
                ui.text(Face::SemiBold, 15.0 * k, bx + (bw - tw) * 0.5, by + bh * 0.5 + 5.0 * k, ink, label);
                self.targets.push(([bx, by, bw, bh], action));
            }
        }
    }

    /// Material Design 3 Library & Content Manager with two top sub-views:
    /// View 1: `InstalledSubTab::Library` (Search, Category Filter Pills, Sort, Rich M3 Cards)
    /// View 2: `InstalledSubTab::FileManager` (Real filesystem manager with Back/Forward history,
    /// Breadcrumbs, Multi-select, Copy/Cut/Paste, Import, Export, Rename, New Folder, Delete, Details)
    fn draw_installed(
        &mut self,
        ui: &mut Ui,
        content_x: f32,
        content_w: f32,
        h: f32,
        compact: bool,
        slide_y: f32,
    ) {
        use crate::ha_launcher::catalog::{InstalledFilter, InstalledSubTab};
        use crate::ha_launcher::client::content_files::Kind;

        let header_y = 60.0 + slide_y;
        ui.text(
            Face::SemiBold,
            19.0,
            content_x,
            header_y + 2.0,
            my3_text(),
            if self.catalog.installed_sub_tab == InstalledSubTab::Library {
                "Content Library"
            } else {
                "Profile File Manager"
            },
        );

        // Top right segmented sub-tab switcher (Library vs File Manager)
        let tab_w = if compact { 104.0 } else { 126.0 };
        let lib_rect = [
            content_x + content_w - tab_w * 2.0 - 6.0,
            header_y - 1.0,
            tab_w,
            32.0,
        ];
        let fm_rect = [content_x + content_w - tab_w, header_y - 1.0, tab_w, 32.0];
        button(
            ui,
            &mut self.targets,
            lib_rect,
            "Library",
            Action::SetInstalledSubTab(InstalledSubTab::Library),
            self.catalog.installed_sub_tab == InstalledSubTab::Library,
        );
        button(
            ui,
            &mut self.targets,
            fm_rect,
            "File Manager",
            Action::SetInstalledSubTab(InstalledSubTab::FileManager),
            self.catalog.installed_sub_tab == InstalledSubTab::FileManager,
        );

        if self.catalog.installed_sub_tab == InstalledSubTab::Library {
            // Row 1: Search filter input + Sort selector + Quick Import CTA.
            //
            // The trailing controls take their widths first and the field gets what is left, which
            // is the rule this file is moving to. The old code floored the field at 100 dp and let
            // the three of them overflow the content box on a narrow surface, so the import button
            // was pushed past the edge. When the field would end up too narrow to type in, the
            // import button drops to its own row and the rows below it move down with it.
            let row1_y = 96.0 + slide_y;
            let sort_w = if compact { 96.0 } else { 114.0 };
            let imp_w = if compact { 78.0 } else { 94.0 };
            let gap = 7.0_f32;
            let two_rows = content_w - sort_w - imp_w - gap * 2.0 < 140.0;
            let search_w = if two_rows {
                (content_w - sort_w - gap).max(80.0)
            } else {
                (content_w - sort_w - imp_w - gap * 2.0).max(80.0)
            };
            let extra = if two_rows { 42.0 } else { 0.0 };
            let search_r = ui.text_field(
                content_x,
                row1_y,
                search_w,
                34.0,
                "",
                &self.catalog.installed_query,
                "Search installed mods, packs & shaders...",
                self.catalog.editing == Some("installed_search"),
            );
            self.targets
                .push((search_r, Action::Field("installed_search")));

            let sort_r = [content_x + search_w + gap, row1_y, sort_w, 34.0];
            button(
                ui,
                &mut self.targets,
                sort_r,
                self.catalog.installed_sort.label(),
                Action::CycleInstalledSort,
                false,
            );

            let import_kind = match self.catalog.installed_filter {
                InstalledFilter::Mods | InstalledFilter::All => Kind::Mods,
                InstalledFilter::Packs => Kind::Packs,
                InstalledFilter::Shaders => Kind::Shaders,
            };
            let imp_r = if two_rows {
                [content_x, row1_y + 40.0, imp_w.max(94.0), 34.0]
            } else {
                [content_x + search_w + sort_w + gap * 2.0, row1_y, imp_w, 34.0]
            };
            button(
                ui,
                &mut self.targets,
                imp_r,
                "+ Import",
                Action::Import(import_kind),
                true,
            );

            // Row 2: Category filter pills (All, Mods, Resource Packs, Shaders)
            let row2_y = 136.0 + extra + slide_y;
            let pill_gap = 6.0;
            let pill_w = ((content_w - pill_gap * 3.0) / 4.0).max(64.0);
            for (i, filter) in InstalledFilter::ALL.into_iter().enumerate() {
                let count = self
                    .catalog
                    .local
                    .iter()
                    .filter(|item| filter.matches(item.kind))
                    .count();
                let lbl = if compact && filter == InstalledFilter::Packs {
                    format!("Packs ({count})")
                } else {
                    format!("{} ({count})", filter.label())
                };
                let pr = [
                    content_x + i as f32 * (pill_w + pill_gap),
                    row2_y,
                    pill_w,
                    28.0,
                ];
                button(
                    ui,
                    &mut self.targets,
                    pr,
                    &lbl,
                    Action::SetInstalledFilter(filter),
                    self.catalog.installed_filter == filter,
                );
            }

            // Filtered items list
            let q = self.catalog.installed_query.trim().to_lowercase();
            let filtered: Vec<(usize, crate::ha_launcher::catalog::LocalItem)> = self
                .catalog
                .local
                .iter()
                .cloned()
                .enumerate()
                .filter(|(_, item)| {
                    self.catalog.installed_filter.matches(item.kind)
                        && (q.is_empty()
                            || item.title.to_lowercase().contains(&q)
                            || item.file.to_lowercase().contains(&q)
                            || item.subtitle.to_lowercase().contains(&q))
                })
                .collect();

            let top = 172.0 + extra + slide_y;
            let bottom = h - 42.0;
            if filtered.is_empty() {
                self.list_view = None;
                let card_h = (bottom - top - 8.0).clamp(110.0, 176.0);
                ui.rounded(content_x, top, content_w, card_h, 18.0, my3_surface());
                ui.border(content_x, top, content_w, card_h, 18.0, my3_border());
                ui.rounded(
                    content_x + 20.0,
                    top + 18.0,
                    42.0,
                    42.0,
                    12.0,
                    my3_accent_soft(),
                );
                ui.icon(
                    Icon::Installed,
                    content_x + 30.0,
                    top + 28.0,
                    22.0,
                    my3_accent(),
                );
                ui.text(
                    Face::SemiBold,
                    16.0,
                    content_x + 74.0,
                    top + 18.0,
                    my3_text(),
                    if self.catalog.local.is_empty() {
                        "No local add-ons installed yet"
                    } else {
                        "No installed add-ons match your filter"
                    },
                );
                ui.hint_line(
                    content_x + 74.0,
                    top + 42.0,
                    (content_w - 92.0).max(80.0),
                    "Import .smod/.jar mods, .zip resource packs, or shader packs — or browse files in File Manager.",
                    my3_muted(),
                );
                let cta_y = top + card_h - 46.0;
                let cta_w = ((content_w - 56.0) / 3.0).clamp(88.0, 168.0);
                button(
                    ui,
                    &mut self.targets,
                    [content_x + 20.0, cta_y, cta_w, 34.0],
                    "Import Mod",
                    Action::Import(Kind::Mods),
                    true,
                );
                button(
                    ui,
                    &mut self.targets,
                    [content_x + 28.0 + cta_w, cta_y, cta_w, 34.0],
                    "Import Pack",
                    Action::Import(Kind::Packs),
                    false,
                );
                button(
                    ui,
                    &mut self.targets,
                    [content_x + 36.0 + cta_w * 2.0, cta_y, cta_w, 34.0],
                    "File Manager",
                    Action::SetInstalledSubTab(InstalledSubTab::FileManager),
                    false,
                );
                return;
            }

            let row_h = 68.0;
            let total_h = filtered.len() as f32 * row_h;
            let max_scroll = (total_h - (bottom - top)).max(0.0);
            self.catalog.scroll = self.catalog.scroll.clamp(0.0, max_scroll);
            self.list_view = Some([top, bottom, max_scroll]);

            ui.set_clip(Some([
                content_x - 2.0,
                top,
                content_w + 4.0,
                (bottom - top).max(1.0),
            ]));
            for (row_idx, (orig_idx, item)) in filtered.into_iter().enumerate() {
                let y = top + row_idx as f32 * row_h - self.catalog.scroll;
                let card_h = 62.0;
                // Trailing controls take their width first and the title, badge and caption get what
                // is left. On a narrow content box the switch and the two buttons tighten so the
                // text keeps a readable width instead of running underneath them.
                let text_x = content_x + 64.0;
                let tight = content_w < 430.0;
                let (sw_w, btn_w, ctrl_gap, edge) = if tight {
                    (46.0, 48.0, 5.0, 8.0)
                } else {
                    (56.0, 58.0, 6.0, 8.0)
                };
                let delete_x = content_x + content_w - edge - btn_w;
                let export_x = delete_x - ctrl_gap - btn_w;
                let toggle_x = export_x - ctrl_gap - sw_w;
                let toggle_r = [toggle_x, y + 12.0, sw_w, 38.0];
                let export_r = [export_x, y + 14.0, btn_w, 34.0];
                let delete_r = [delete_x, y + 14.0, btn_w, 34.0];
                let text_w = (toggle_x - text_x - 10.0).max(80.0);
                self.list_targets
                    .push((toggle_r, Action::ToggleLocal(orig_idx)));
                self.list_targets
                    .push((export_r, Action::ExportLocal(orig_idx)));
                self.list_targets
                    .push((delete_r, Action::DeleteLocal(orig_idx)));

                if y + card_h < top || y > bottom {
                    continue;
                }
                ui.rounded(content_x, y, content_w, card_h, 14.0, my3_card_bg());
                ui.border(
                    content_x,
                    y,
                    content_w,
                    card_h,
                    14.0,
                    if item.enabled {
                        my3_accent()
                    } else {
                        my3_card_border()
                    },
                );

                // Left file-type icon + badge pill (MOD / PACK / SHADER)
                let kind_icon = match item.kind {
                    Kind::Mods => Icon::Mods,
                    Kind::Packs => Icon::Packs,
                    Kind::Shaders => Icon::Shaders,
                };
                ui.rounded(
                    content_x + 10.0,
                    y + 9.0,
                    44.0,
                    44.0,
                    12.0,
                    if item.enabled {
                        my3_accent_soft()
                    } else {
                        my3_surface_high()
                    },
                );
                ui.icon(
                    kind_icon,
                    content_x + 22.0,
                    y + 15.0,
                    20.0,
                    if item.enabled {
                        my3_accent()
                    } else {
                        my3_muted()
                    },
                );
                ui.centered_fit(
                    Face::SemiBold,
                    8.0,
                    [content_x + 11.0, y + 36.0, 42.0, 14.0],
                    if item.enabled {
                        my3_accent()
                    } else {
                        my3_muted()
                    },
                    item.badge,
                );

                // Status badge pill ("ACTIVE" vs "OFF")
                let status_str = if item.enabled { "ACTIVE" } else { "OFF" };
                let status_w = if item.enabled { 48.0 } else { 34.0 };
                let max_title_w = (text_w - status_w - 8.0).max(40.0);
                let fitted_title = ui.fit_text(Face::SemiBold, 14.5, &item.title, max_title_w);
                let title_w = ui.text(
                    Face::SemiBold,
                    14.5,
                    text_x,
                    y + 9.0,
                    my3_text(),
                    &fitted_title,
                );
                let badge_x = text_x + title_w + 8.0;
                ui.rounded(
                    badge_x,
                    y + 11.0,
                    status_w,
                    18.0,
                    9.0,
                    if item.enabled {
                        my3_accent_soft()
                    } else {
                        my3_surface_high()
                    },
                );
                ui.centered_fit(
                    Face::SemiBold,
                    8.5,
                    [badge_x, y + 11.0, status_w, 18.0],
                    if item.enabled {
                        my3_accent()
                    } else {
                        my3_muted()
                    },
                    status_str,
                );

                let fitted_cap = ui.fit_text(Face::Regular, 11.5, &item.subtitle, text_w);
                ui.text_clipped(
                    Face::Regular,
                    11.5,
                    text_x,
                    y + 34.0,
                    text_w,
                    my3_muted(),
                    &fitted_cap,
                );

                // Enable/Disable M3 switch + Export & Delete buttons
                ui.m3_switch(toggle_r[0] + 2.0, y + 17.0, item.enabled);
                if let Some(c) = ui.clip_rect(toggle_r) {
                    self.targets.push((c, Action::ToggleLocal(orig_idx)));
                }
                button(
                    ui,
                    &mut self.targets,
                    export_r,
                    "Export",
                    Action::ExportLocal(orig_idx),
                    false,
                );
                button(
                    ui,
                    &mut self.targets,
                    delete_r,
                    "Delete",
                    Action::DeleteLocal(orig_idx),
                    false,
                );
            }
            ui.set_clip(None);
            return;
        }

        // ---- Sub-View 2: Integrated Mini File Manager (`InstalledSubTab::FileManager`) ----
        // Row 1: Back, Forward, Up + Clickable Breadcrumb Trail + Import & New Folder CTAs
        let nav_y = 94.0 + slide_y;
        let nav_btn_w = 32.0;
        let has_back = !self.catalog.fm_back_stack.is_empty();
        let has_fwd = !self.catalog.fm_forward_stack.is_empty();
        let has_up = !self.catalog.fm_current_dir.is_empty();
        button(
            ui,
            &mut self.targets,
            [content_x, nav_y, nav_btn_w, 30.0],
            "←",
            Action::FmBack,
            has_back,
        );
        button(
            ui,
            &mut self.targets,
            [content_x + 36.0, nav_y, nav_btn_w, 30.0],
            "→",
            Action::FmForward,
            has_fwd,
        );
        button(
            ui,
            &mut self.targets,
            [content_x + 72.0, nav_y, nav_btn_w, 30.0],
            "↑",
            Action::FmUp,
            has_up,
        );

        // The trailing controls are sized from what the content box can spare, not from a fixed
        // width: the breadcrumb keeps at least 90 dp and the two buttons take the rest, so on a
        // narrow surface the buttons shrink instead of the breadcrumb sliding under them.
        let right_cta_w = (content_w - 110.0 - 8.0 - 90.0)
            .clamp(96.0, if compact { 148.0 } else { 172.0 });
        let imp_btn_w = (right_cta_w - 6.0) * 0.48;
        let new_folder_w = right_cta_w - 6.0 - imp_btn_w;
        button(
            ui,
            &mut self.targets,
            [content_x + content_w - right_cta_w, nav_y, imp_btn_w, 30.0],
            "Import",
            Action::FmImportHere,
            true,
        );
        button(
            ui,
            &mut self.targets,
            [
                content_x + content_w - new_folder_w,
                nav_y,
                new_folder_w,
                30.0,
            ],
            "+ Folder",
            Action::FmOpenNewFolder,
            false,
        );

        // Clickable Breadcrumb Bar between Up button and Right CTAs
        let bc_x = content_x + 110.0;
        let bc_w = (content_x + content_w - right_cta_w - 8.0 - bc_x).max(60.0);
        ui.rounded(bc_x, nav_y, bc_w, 30.0, 10.0, my3_surface());
        ui.border(bc_x, nav_y, bc_w, 30.0, 10.0, my3_border());
        let mut cur_bx = bc_x + 6.0;
        let root_lbl = format!("P{}", self.catalog.config.profile + 1);
        let root_bw = (ui.measure(Face::SemiBold, 11.5, &root_lbl) + 12.0).min(bc_w - 10.0);
        let root_br = [cur_bx, nav_y + 4.0, root_bw, 22.0];
        ui.rounded(
            root_br[0],
            root_br[1],
            root_br[2],
            root_br[3],
            6.0,
            if self.catalog.fm_current_dir.is_empty() {
                my3_accent_soft()
            } else {
                my3_surface_high()
            },
        );
        ui.centered_fit(Face::SemiBold, 11.0, root_br, my3_accent(), &root_lbl);
        self.targets.push((root_br, Action::FmBreadcrumb(0)));
        cur_bx += root_bw + 4.0;

        if !self.catalog.fm_current_dir.is_empty() {
            let parts: Vec<&str> = self
                .catalog
                .fm_current_dir
                .split('/')
                .filter(|s| !s.is_empty())
                .collect();
            for (idx, seg) in parts.iter().enumerate() {
                if cur_bx + 28.0 > bc_x + bc_w {
                    break;
                }
                ui.text(Face::Regular, 11.0, cur_bx, nav_y + 7.0, my3_muted(), "/");
                cur_bx += 8.0;
                let avail = (bc_x + bc_w - 6.0 - cur_bx).max(24.0);
                let fit_seg = ui.fit_text(Face::Medium, 11.0, seg, (avail - 10.0).max(16.0));
                let seg_w = (ui.measure(Face::Medium, 11.0, &fit_seg) + 10.0).min(avail);
                let seg_r = [cur_bx, nav_y + 4.0, seg_w, 22.0];
                let is_last = idx + 1 == parts.len();
                ui.rounded(
                    seg_r[0],
                    seg_r[1],
                    seg_r[2],
                    seg_r[3],
                    6.0,
                    if is_last {
                        my3_accent_soft()
                    } else {
                        my3_surface_high()
                    },
                );
                ui.centered_fit(
                    Face::Medium,
                    11.0,
                    seg_r,
                    if is_last { my3_text() } else { my3_muted() },
                    &fit_seg,
                );
                self.targets.push((seg_r, Action::FmBreadcrumb(idx + 1)));
                cur_bx += seg_w + 4.0;
            }
        }

        // Row 2: Quick Root Folder Pills (Root, Worlds, Mods, Packs, Shaders, Controls, Shots, Reports)
        let root_y = 128.0 + slide_y;
        let root_dirs = crate::ha_launcher::document_store::FM_ROOT_DIRS;
        let r_gap = 4.0;
        let r_w = ((content_w - r_gap * (root_dirs.len() as f32 - 1.0)) / root_dirs.len() as f32)
            .max(38.0);
        for (i, (rel, label)) in root_dirs.iter().enumerate() {
            let rx = content_x + i as f32 * (r_w + r_gap);
            let active = self.catalog.fm_current_dir == *rel
                || (!rel.is_empty()
                    && self
                        .catalog
                        .fm_current_dir
                        .strip_prefix(*rel)
                        .is_some_and(|rest| rest.starts_with('/')));
            button(
                ui,
                &mut self.targets,
                [rx, root_y, r_w, 26.0],
                label,
                Action::FmNavigateRoot(rel),
                active,
            );
        }

        // Row 3: Multi-Select & Clipboard Action Toolbar
        let tool_y = 158.0 + slide_y;
        let sel_count = self.catalog.fm_selected.len();
        let clip_count = self
            .catalog
            .fm_clipboard
            .as_ref()
            .map_or(0, |(v, _)| v.len());
        let paste_label = if clip_count > 0 {
            format!("Paste ({clip_count})")
        } else {
            "Paste".into()
        };
        let del_label = if sel_count > 0 {
            format!("Delete ({sel_count})")
        } else {
            "Delete".into()
        };
        let tools: [(&str, Action, bool); 8] = [
            ("All", Action::FmSelectAll, false),
            ("Clear", Action::FmClearSelection, false),
            ("Copy", Action::FmCopy, sel_count > 0),
            ("Cut", Action::FmCut, sel_count > 0),
            (&paste_label, Action::FmPaste, clip_count > 0),
            ("Rename", Action::FmOpenRenameSelected, sel_count == 1),
            ("Export", Action::FmExportSelected, sel_count > 0),
            (&del_label, Action::FmRequestDeleteSelected, sel_count > 0),
        ];
        // Eight controls on one row only while they fit: the width each one gets is what the content
        // box can give, and when that falls under 44 dp they wrap to two rows of four and the list
        // moves down, rather than the last of them being pushed past the edge.
        let t_gap = 4.0;
        let per_row = tools.len();
        let one_row_w = (content_w - t_gap * (per_row as f32 - 1.0)) / per_row as f32;
        let per_row = if one_row_w < 44.0 { 4 } else { per_row };
        let t_w = ((content_w - t_gap * (per_row as f32 - 1.0)) / per_row as f32).max(38.0);
        for (i, (lbl, act, hi)) in tools.into_iter().enumerate() {
            let (col, row) = (i % per_row, i / per_row);
            let tx = content_x + col as f32 * (t_w + t_gap);
            let ty = tool_y + row as f32 * 30.0;
            button(ui, &mut self.targets, [tx, ty, t_w, 26.0], lbl, act, hi);
        }
        let tools_extra = if tools.len() > per_row { 30.0 } else { 0.0 };

        // Scrollable File & Directory Rows
        let top = 190.0 + tools_extra + slide_y;
        let bottom = h - 42.0;
        if self.catalog.fm_entries.is_empty() {
            self.list_view = None;
            let empty_h = (bottom - top - 8.0).clamp(96.0, 152.0);
            ui.rounded(content_x, top, content_w, empty_h, 16.0, my3_surface());
            ui.border(content_x, top, content_w, empty_h, 16.0, my3_border());
            ui.icon(
                Icon::Folder,
                content_x + 20.0,
                top + 20.0,
                24.0,
                my3_accent(),
            );
            ui.text(
                Face::SemiBold,
                15.0,
                content_x + 54.0,
                top + 18.0,
                my3_text(),
                "This folder is empty",
            );
            ui.hint_line(
                content_x + 54.0,
                top + 40.0,
                (content_w - 72.0).max(80.0),
                "Use Import to copy files from Android storage, + Folder to create a directory, or Paste from clipboard.",
                my3_muted(),
            );
            return;
        }

        let row_h = 52.0;
        let total_h = self.catalog.fm_entries.len() as f32 * row_h;
        let max_scroll = (total_h - (bottom - top)).max(0.0);
        self.catalog.scroll = self.catalog.scroll.clamp(0.0, max_scroll);
        self.list_view = Some([top, bottom, max_scroll]);

        ui.set_clip(Some([
            content_x - 2.0,
            top,
            content_w + 4.0,
            (bottom - top).max(1.0),
        ]));
        let entries_snapshot = self.catalog.fm_entries.clone();
        for (idx, entry) in entries_snapshot.iter().enumerate() {
            let y = top + idx as f32 * row_h - self.catalog.scroll;
            let card_h = 46.0;
            let selected = self.catalog.fm_selected.contains(&entry.rel_path);
            let check_r = [content_x + 6.0, y + 7.0, 32.0, 32.0];
            let actions_w = if compact { 164.0 } else { 204.0 };
            let open_r = [
                content_x + 40.0,
                y,
                (content_w - 44.0 - actions_w).max(60.0),
                card_h,
            ];
            let btn_w = (actions_w - 14.0) / 3.0;
            let info_r = [content_x + content_w - actions_w, y + 8.0, btn_w, 30.0];
            let ren_r = [info_r[0] + btn_w + 4.0, y + 8.0, btn_w, 30.0];
            let del_r = [ren_r[0] + btn_w + 4.0, y + 8.0, btn_w, 30.0];

            self.list_targets.push((open_r, Action::FmOpenEntry(idx)));
            self.list_targets
                .push((check_r, Action::FmToggleSelect(idx)));
            self.list_targets.push((info_r, Action::FmOpenDetails(idx)));
            self.list_targets.push((ren_r, Action::FmOpenRename(idx)));
            self.list_targets
                .push((del_r, Action::FmRequestDeleteSingle(idx)));

            if y + card_h < top || y > bottom {
                continue;
            }
            ui.rounded(
                content_x,
                y,
                content_w,
                card_h,
                12.0,
                if selected {
                    my3_nav_active()
                } else {
                    my3_card_bg()
                },
            );
            ui.border(
                content_x,
                y,
                content_w,
                card_h,
                12.0,
                if selected {
                    my3_accent()
                } else {
                    my3_card_border()
                },
            );

            ui.m3_checkbox(content_x + 11.0, y + 13.0, 20.0, selected, "");
            if let Some(c) = ui.clip_rect(check_r) {
                self.targets.push((c, Action::FmToggleSelect(idx)));
            }

            let entry_icon = if entry.is_dir {
                Icon::Folder
            } else if entry.name.ends_with(".smod") || entry.name.ends_with(".jar") {
                Icon::Mods
            } else if entry.name.ends_with(".sshader") {
                Icon::Shaders
            } else if entry.name.ends_with(".zip") {
                Icon::Packs
            } else {
                Icon::FileText
            };
            ui.rounded(
                content_x + 38.0,
                y + 7.0,
                32.0,
                32.0,
                9.0,
                if entry.is_dir {
                    my3_accent_soft()
                } else {
                    my3_surface_high()
                },
            );
            ui.icon(
                entry_icon,
                content_x + 46.0,
                y + 15.0,
                16.0,
                if entry.is_dir {
                    my3_accent()
                } else {
                    my3_text()
                },
            );

            let tx = content_x + 78.0;
            let max_tw = (content_w - 86.0 - actions_w).max(50.0);
            ui.text_clipped(
                Face::SemiBold,
                13.5,
                tx,
                y + 5.0,
                max_tw,
                my3_text(),
                &entry.name,
            );
            let meta_line = if entry.is_dir {
                format!("Folder  •  {} item(s)  •  Tap to open", entry.size_bytes)
            } else {
                format!(
                    "{}  •  {}  •  {}",
                    entry.kind_label,
                    crate::ha_launcher::catalog::format_file_size(entry.size_bytes),
                    crate::ha_launcher::document_store::format_timestamp_utc(entry.modified_secs)
                )
            };
            ui.text_clipped(
                Face::Regular,
                10.5,
                tx,
                y + 24.0,
                max_tw,
                my3_muted(),
                &meta_line,
            );
            if let Some(c) = ui.clip_rect(open_r) {
                self.targets.push((c, Action::FmOpenEntry(idx)));
            }

            button(
                ui,
                &mut self.targets,
                info_r,
                "Details",
                Action::FmOpenDetails(idx),
                false,
            );
            button(
                ui,
                &mut self.targets,
                ren_r,
                "Rename",
                Action::FmOpenRename(idx),
                false,
            );
            button(
                ui,
                &mut self.targets,
                del_r,
                "Delete",
                Action::FmRequestDeleteSingle(idx),
                false,
            );
        }
        ui.set_clip(None);
    }

    /// Modal dialogs for the Integrated Mini File Manager:
    /// - Mandatory Delete Confirmation (`FmModal::ConfirmDelete`)
    /// - Rename with `Ui::text_field` & path-traversal validation (`FmModal::Rename`)
    /// - Create New Folder with `Ui::text_field` (`FmModal::NewFolder`)
    /// - View File Details with metadata & read-only text preview (`FmModal::Details`)
    fn draw_fm_modal(&mut self, ui: &mut Ui, w: f32, h: f32, ime_top_dp: Option<f32>) {
        // Drawn on top of the shell, so it uses the shell's palette. Sizes and positions are the
        // ones the panel was laid out with; only the colours change.
        use crate::ha_launcher::rimefell_design as shell;
        let line = crate::ha_launcher::client::hud::rgba(255, 255, 255, 22);
        let dim = crate::ha_launcher::client::hud::rgba(255, 255, 255, 140);
        let Some(modal) = self.catalog.fm_modal.clone() else {
            return;
        };
        self.targets.clear();
        self.list_targets.clear();
        self.list_view = None;

        let modal_t = self.anim.modal_anim.clamp(0.2, 1.0);
        ui.rounded(
            0.0,
            0.0,
            w,
            h,
            0.0,
            crate::ha_launcher::client::hud::rgba(6, 5, 12, (185.0 * modal_t) as u8),
        );

        match modal {
            crate::ha_launcher::catalog::FmModal::ConfirmDelete { paths } => {
                let mw = (w - 32.0).min(420.0);
                let mh = 190.0;
                let mx = (w - mw) * 0.5;
                let my = (h - mh) * 0.5;
                ui.rounded(mx, my, mw, mh, 20.0, shell::H2_PANEL);
                ui.border(mx, my, mw, mh, 20.0, line);
                ui.icon(Icon::Trash, mx + 20.0, my + 20.0, 22.0, shell::H2_VIOLET);
                let title = if paths.len() == 1 {
                    "Delete selected item?".to_owned()
                } else {
                    format!("Delete {} selected items?", paths.len())
                };
                ui.text(
                    Face::SemiBold,
                    18.0,
                    mx + 50.0,
                    my + 18.0,
                    shell::TEXT,
                    &title,
                );
                let preview_names = paths.iter().take(3).cloned().collect::<Vec<_>>().join(", ");
                ui.text_clipped(
                    Face::Medium,
                    12.5,
                    mx + 20.0,
                    my + 54.0,
                    mw - 40.0,
                    shell::H2_VIOLET,
                    &preview_names,
                );
                ui.hint_line(
                    mx + 20.0,
                    my + 80.0,
                    mw - 40.0,
                    "This permanently deletes the selected file(s) from this profile and cannot be undone.",
                    dim,
                );
                let bw = (mw - 52.0) * 0.5;
                button(
                    ui,
                    &mut self.targets,
                    [mx + 20.0, my + mh - 54.0, bw, 38.0],
                    "Cancel",
                    Action::FmCloseModal,
                    false,
                );
                button(
                    ui,
                    &mut self.targets,
                    [mx + 32.0 + bw, my + mh - 54.0, bw, 38.0],
                    "Confirm Delete",
                    Action::FmConfirmDelete,
                    true,
                );
            }
            crate::ha_launcher::catalog::FmModal::Rename { target_rel } => {
                let mw = (w - 32.0).min(430.0);
                let mh = 196.0;
                let mx = (w - mw) * 0.5;
                let mut my = (h - mh) * 0.5;
                if let Some(ime_y) = ime_top_dp {
                    my = my.min((ime_y - mh - 8.0).max(6.0));
                }
                ui.rounded(mx, my, mw, mh, 20.0, shell::H2_PANEL);
                ui.border(mx, my, mw, mh, 20.0, line);
                ui.text(
                    Face::SemiBold,
                    18.0,
                    mx + 20.0,
                    my + 16.0,
                    shell::TEXT,
                    "Rename File or Folder",
                );
                ui.hint_line(
                    mx + 20.0,
                    my + 42.0,
                    mw - 40.0,
                    &format!("Target: /{target_rel} (Slashes and '..' are rejected)"),
                    dim,
                );
                let field_r = ui.text_field(
                    mx + 20.0,
                    my + 68.0,
                    mw - 40.0,
                    48.0,
                    "NEW NAME",
                    &self.catalog.fm_input_text,
                    "Enter new filename",
                    self.catalog.editing == Some("fm_rename"),
                );
                self.targets.push((field_r, Action::Field("fm_rename")));
                let bw = (mw - 52.0) * 0.5;
                button(
                    ui,
                    &mut self.targets,
                    [mx + 20.0, my + mh - 52.0, bw, 38.0],
                    "Cancel",
                    Action::FmCloseModal,
                    false,
                );
                button(
                    ui,
                    &mut self.targets,
                    [mx + 32.0 + bw, my + mh - 52.0, bw, 38.0],
                    "Save Name",
                    Action::FmSubmitRename,
                    true,
                );
            }
            crate::ha_launcher::catalog::FmModal::NewFolder => {
                let mw = (w - 32.0).min(430.0);
                let mh = 196.0;
                let mx = (w - mw) * 0.5;
                let mut my = (h - mh) * 0.5;
                if let Some(ime_y) = ime_top_dp {
                    my = my.min((ime_y - mh - 8.0).max(6.0));
                }
                ui.rounded(mx, my, mw, mh, 20.0, shell::H2_PANEL);
                ui.border(mx, my, mw, mh, 20.0, line);
                ui.text(
                    Face::SemiBold,
                    18.0,
                    mx + 20.0,
                    my + 16.0,
                    shell::TEXT,
                    "Create New Folder",
                );
                let loc = if self.catalog.fm_current_dir.is_empty() {
                    "/".to_owned()
                } else {
                    format!("/{}", self.catalog.fm_current_dir)
                };
                ui.hint_line(
                    mx + 20.0,
                    my + 42.0,
                    mw - 40.0,
                    &format!("Location: {loc}"),
                    dim,
                );
                let field_r = ui.text_field(
                    mx + 20.0,
                    my + 68.0,
                    mw - 40.0,
                    48.0,
                    "FOLDER NAME",
                    &self.catalog.fm_input_text,
                    "Enter folder name",
                    self.catalog.editing == Some("fm_new_folder"),
                );
                self.targets.push((field_r, Action::Field("fm_new_folder")));
                let bw = (mw - 52.0) * 0.5;
                button(
                    ui,
                    &mut self.targets,
                    [mx + 20.0, my + mh - 52.0, bw, 38.0],
                    "Cancel",
                    Action::FmCloseModal,
                    false,
                );
                button(
                    ui,
                    &mut self.targets,
                    [mx + 32.0 + bw, my + mh - 52.0, bw, 38.0],
                    "Create Folder",
                    Action::FmSubmitNewFolder,
                    true,
                );
            }
            crate::ha_launcher::catalog::FmModal::Details(details) => {
                let mw = (w - 36.0).min(560.0);
                let mh = (h - 32.0).min(340.0);
                let mx = (w - mw) * 0.5;
                let my = (h - mh) * 0.5;
                ui.rounded(mx, my, mw, mh, 20.0, shell::H2_PANEL);
                ui.border(mx, my, mw, mh, 20.0, line);
                ui.text_clipped(
                    Face::SemiBold,
                    17.5,
                    mx + 20.0,
                    my + 14.0,
                    mw - 80.0,
                    shell::TEXT,
                    &details.name,
                );
                let close_r = [mx + mw - 50.0, my + 12.0, 34.0, 34.0];
                icon_action_button(
                    ui,
                    &mut self.targets,
                    close_r,
                    shell::H2_FIELD,
                    Icon::Close,
                    Action::FmCloseModal,
                );

                let meta_summary = format!(
                    "Path: /{}  •  Kind: {}  •  Size: {} ({} bytes)  •  Modified: {}",
                    details.rel_path,
                    details.kind_label,
                    crate::ha_launcher::catalog::format_file_size(details.size_bytes),
                    details.size_bytes,
                    details.modified_label
                );
                ui.hint_line(mx + 20.0, my + 40.0, mw - 40.0, &meta_summary, shell::H2_VIOLET);
                ui.rounded(mx + 18.0, my + 62.0, mw - 36.0, 1.0, 0.0, line);

                let box_y = my + 70.0;
                let box_h = (mh - 126.0).max(60.0);
                ui.rounded(mx + 18.0, box_y, mw - 36.0, box_h, 12.0, shell::H2_PANEL);
                ui.border(mx + 18.0, box_y, mw - 36.0, box_h, 12.0, line);
                ui.set_clip(Some([mx + 22.0, box_y + 4.0, mw - 44.0, box_h - 8.0]));
                for (i, line) in details.preview_lines.iter().enumerate() {
                    let ly = box_y + 8.0 + i as f32 * 16.0;
                    if ly + 14.0 > box_y + box_h {
                        break;
                    }
                    ui.text_clipped(Face::Mono, 10.5, mx + 26.0, ly, mw - 52.0, shell::TEXT, line);
                }
                ui.set_clip(None);

                let btn_y = my + mh - 46.0;
                if let Some(entry_idx) = self
                    .catalog
                    .fm_entries
                    .iter()
                    .position(|e| e.rel_path == details.rel_path)
                {
                    let bw = (mw - 56.0) / 4.0;
                    button(
                        ui,
                        &mut self.targets,
                        [mx + 18.0, btn_y, bw, 34.0],
                        "Rename",
                        Action::FmOpenRename(entry_idx),
                        false,
                    );
                    button(
                        ui,
                        &mut self.targets,
                        [mx + 24.0 + bw, btn_y, bw, 34.0],
                        "Export",
                        Action::FmExportSingle(entry_idx),
                        false,
                    );
                    button(
                        ui,
                        &mut self.targets,
                        [mx + 30.0 + bw * 2.0, btn_y, bw, 34.0],
                        "Delete",
                        Action::FmRequestDeleteSingle(entry_idx),
                        false,
                    );
                    button(
                        ui,
                        &mut self.targets,
                        [mx + 36.0 + bw * 3.0, btn_y, bw, 34.0],
                        "Done",
                        Action::FmCloseModal,
                        true,
                    );
                } else {
                    button(
                        ui,
                        &mut self.targets,
                        [mx + mw - 128.0, btn_y, 110.0, 34.0],
                        "Close",
                        Action::FmCloseModal,
                        true,
                    );
                }
            }
        }
    }

    /// Material You 3 Project Detail Dialog showing Modrinth PFP, Description,
    /// Gallery Screenshots, and selectable Versions to Download.
    fn draw_project_modal(&mut self, ui: &mut Ui, w: f32, h: f32) {
        // Drawn on top of the shell, in the shell's palette. Layout untouched.
        use crate::ha_launcher::rimefell_design as shell;
        let line = crate::ha_launcher::client::hud::rgba(255, 255, 255, 22);
        let dim = crate::ha_launcher::client::hud::rgba(255, 255, 255, 140);
        // The install label asks the catalog about the project the modal is showing, so work it out
        // before the modal is borrowed mutably for drawing.
        let Some(install_label) = self.catalog.project_modal.as_ref().map(|modal| {
            let version = modal
                .versions
                .get(modal.selected_version)
                .map_or_else(|| "Latest".to_owned(), |v| v.number.clone());
            if let Some(bundled) = modal.bundled_id {
                if self.catalog.bundled_enabled.contains(bundled) {
                    "Installed (Tap to Disable)".to_owned()
                } else {
                    format!("Enable Built-in ({version})")
                }
            } else if crate::ha_launcher::catalog::native_unsupported(&modal.project) {
                "Native .hnmod temporarily unsupported on Android".to_owned()
            } else if let Some(state) = self.catalog.download_label(&modal.project) {
                state
            } else {
                format!("Download {} ({version})", modal.project.kind.label())
            }
        }) else {
            return;
        };
        let Some(modal) = &mut self.catalog.project_modal else {
            return;
        };
        self.targets.clear();
        self.list_targets.clear();

        // Scrim backdrop
        let alpha = (185.0 * self.anim.modal_anim.clamp(0.2, 1.0)) as u8;
        ui.rounded(
            0.0,
            0.0,
            w,
            h,
            0.0,
            crate::ha_launcher::client::hud::rgba(6, 5, 12, alpha),
        );

        let scale_in = 0.94 + 0.06 * self.anim.modal_anim.clamp(0.0, 1.0);
        // scale_in opens the panel; a floor on the size kept it larger than a short surface.
        let mw = (w - 44.0).min(640.0) * scale_in;
        let mh = (h - 36.0).min(385.0) * scale_in;
        let mx = (w - mw) * 0.5;
        let my = (h - mh) * 0.5;

        ui.rounded(mx, my, mw, mh, 22.0, shell::H2_PANEL);
        ui.border(mx, my, mw, mh, 22.0, line);

        // Modal Top Header (PFP + Title + Author/Downloads + Close Button)
        let icon_drawn = if let Some((iw, ih, rgba)) = self.catalog.icons.get(&modal.project.id) {
            ui.image(
                &modal.project.id,
                *iw,
                *ih,
                rgba,
                mx + 18.0,
                my + 16.0,
                50.0,
                50.0,
            )
        } else {
            false
        };
        if !icon_drawn {
            ui.rounded(mx + 18.0, my + 16.0, 50.0, 50.0, 14.0, crate::ha_launcher::client::hud::rgba(124, 77, 255, 40));
            ui.icon(
                page_icon(self.catalog.page),
                mx + 31.0,
                my + 29.0,
                24.0,
                shell::H2_VIOLET,
            );
        }

        let close_rect = [mx + mw - 54.0, my + 16.0, 38.0, 38.0];
        icon_action_button(
            ui,
            &mut self.targets,
            close_rect,
            shell::H2_FIELD,
            Icon::Close,
            Action::CloseProjectModal,
        );

        let title_max = (mw - 146.0).max(100.0);
        let fitted_title = ui.fit_text(Face::SemiBold, 18.5, &modal.project.title, title_max);
        ui.text(
            Face::SemiBold,
            18.5,
            mx + 78.0,
            my + 16.0,
            shell::TEXT,
            &fitted_title,
        );

        let mut meta_parts = vec![format!("by {}", modal.author)];
        if modal.downloads > 0 {
            meta_parts.push(format!("{} downloads", format_downloads(modal.downloads)));
        }
        if !modal.license.is_empty() {
            meta_parts.push(modal.license.clone());
        }
        if modal.loading {
            meta_parts.push("Syncing Modrinth details...".into());
        }
        let meta_line = meta_parts.join("  •  ");
        let fitted_meta = ui.fit_text(Face::Regular, 12.5, &meta_line, title_max);
        ui.text(
            Face::Regular,
            12.5,
            mx + 78.0,
            my + 41.0,
            dim,
            &fitted_meta,
        );

        // Divider under modal header
        ui.rounded(mx + 16.0, my + 74.0, mw - 32.0, 1.0, 0.0, line);

        // Scrollable Body Area (Description + Gallery Screenshots + Versions List)
        let body_top = my + 82.0;
        let body_bottom = my + mh - 62.0;
        let inner_x = mx + 18.0;
        let inner_w = mw - 36.0;

        let desc_lines =
            wrap_text_lines(ui, Face::Regular, 13.0, &modal.description, inner_w - 8.0);
        let desc_h = (desc_lines.len() as f32 * 18.5).max(24.0);
        let gallery_h = if modal.screenshots.is_empty() {
            0.0
        } else {
            118.0
        };
        let versions_h = 28.0 + (modal.versions.len().min(6) as f32) * 38.0;
        let total_content_h = 24.0 + desc_h + gallery_h + versions_h + 16.0;
        let max_scroll = (total_content_h - (body_bottom - body_top)).max(0.0);
        modal.scroll = modal.scroll.clamp(0.0, max_scroll);
        self.list_view = Some([body_top, body_bottom, max_scroll]);

        ui.set_clip(Some([
            mx + 4.0,
            body_top,
            mw - 8.0,
            (body_bottom - body_top).max(1.0),
        ]));
        let mut cy = body_top - modal.scroll;

        // Section 1: About / Description
        if cy + 20.0 >= body_top && cy <= body_bottom {
            ui.text(
                Face::SemiBold,
                14.0,
                inner_x,
                cy,
                shell::H2_VIOLET,
                "About Project",
            );
        }
        cy += 22.0;
        for line in &desc_lines {
            if cy + 18.0 >= body_top && cy <= body_bottom {
                ui.text(Face::Regular, 13.0, inner_x, cy, shell::TEXT, line);
            }
            cy += 18.5;
        }
        cy += 8.0;

        // Section 2: Screenshots (from Modrinth gallery)
        if !modal.screenshots.is_empty() {
            if cy + 20.0 >= body_top && cy <= body_bottom {
                ui.text(
                    Face::SemiBold,
                    14.0,
                    inner_x,
                    cy,
                    shell::H2_VIOLET,
                    "Screenshots",
                );
            }
            cy += 22.0;
            let count = modal.screenshots.len().min(3) as f32;
            let gap = 10.0;
            let card_w = ((inner_w - gap * (count - 1.0)) / count).clamp(110.0, 200.0);
            let card_h = 84.0;
            if cy + card_h >= body_top && cy <= body_bottom {
                for (idx, (caption, sw, sh, rgba)) in modal.screenshots.iter().take(3).enumerate() {
                    let sx = inner_x + idx as f32 * (card_w + gap);
                    ui.rounded(sx, cy, card_w, card_h, 12.0, shell::H2_PANEL);
                    ui.border(sx, cy, card_w, card_h, 12.0, line);
                    let key = format!("shot:{}:{idx}", modal.project.id);
                    let _ = ui.image(
                        &key,
                        *sw,
                        *sh,
                        rgba,
                        sx + 3.0,
                        cy + 3.0,
                        card_w - 6.0,
                        card_h - 22.0,
                    );
                    let cap_fit = ui.fit_text(Face::Regular, 11.0, caption, card_w - 12.0);
                    ui.text(
                        Face::Regular,
                        11.0,
                        sx + 6.0,
                        cy + card_h - 17.0,
                        dim,
                        &cap_fit,
                    );
                }
            }
            cy += card_h + 12.0;
        }

        // Section 3: Selectable Versions to Download
        if cy + 20.0 >= body_top && cy <= body_bottom {
            ui.text(
                Face::SemiBold,
                14.0,
                inner_x,
                cy,
                shell::H2_VIOLET,
                "Available Versions",
            );
        }
        cy += 24.0;
        for (v_idx, ver) in modal.versions.iter().take(6).enumerate() {
            let selected = modal.selected_version == v_idx;
            let row_rect = [inner_x, cy, inner_w, 34.0];
            self.list_targets
                .push((row_rect, Action::SelectModalVersion(v_idx)));
            if cy + 34.0 >= body_top && cy <= body_bottom {
                ui.rounded(
                    inner_x,
                    cy,
                    inner_w,
                    34.0,
                    10.0,
                    if selected {
                        crate::ha_launcher::client::hud::rgba(124, 77, 255, 40)
                    } else {
                        shell::H2_PANEL
                    },
                );
                ui.border(
                    inner_x,
                    cy,
                    inner_w,
                    34.0,
                    10.0,
                    if selected {
                        shell::H2_VIOLET
                    } else {
                        line
                    },
                );
                let ver_title = format!(
                    "{}v{}  •  MC {}  ({})",
                    if selected { "● " } else { "○ " },
                    ver.number,
                    ver.game_versions.first().map_or("26.3", String::as_str),
                    if ver.loaders.is_empty() {
                        modal.project.source.label().to_owned()
                    } else {
                        ver.loaders.join(", ")
                    }
                );
                let fitted_v = ui.fit_text(Face::Medium, 13.0, &ver_title, inner_w - 24.0);
                ui.text(
                    Face::Medium,
                    13.0,
                    inner_x + 12.0,
                    cy + 7.0,
                    if selected { shell::TEXT } else { dim },
                    &fitted_v,
                );
                if let Some(c) = ui.clip_rect(row_rect) {
                    self.targets.push((c, Action::SelectModalVersion(v_idx)));
                }
            }
            cy += 38.0;
        }

        ui.set_clip(None);
        // Modal Bottom Action Bar
        ui.rounded(mx + 16.0, my + mh - 56.0, mw - 32.0, 1.0, 0.0, line);

        button(
            ui,
            &mut self.targets,
            [mx + 18.0, my + mh - 48.0, 108.0, 38.0],
            "Close",
            Action::CloseProjectModal,
            false,
        );
        button(
            ui,
            &mut self.targets,
            [mx + 136.0, my + mh - 48.0, mw - 154.0, 38.0],
            &install_label,
            Action::InstallModalProject,
            true,
        );
    }

    /// News: every message of the team, with its longer text.
    fn draw_news(&mut self, ui: &mut Ui, w: f32, h: f32) {
        // A sheet over the shell, inside the shell's own frame. This used to repaint the whole
        // background as a page of its own, which read as a different screen and ignored the frame's
        // letterbox; the dim keeps the launcher visible behind it.
        use crate::ha_launcher::rimefell_design as shell;
        let line = crate::ha_launcher::client::hud::rgba(255, 255, 255, 22);
        let dim = crate::ha_launcher::client::hud::rgba(255, 255, 255, 140);
        let Some(news) = &mut self.news else {
            return;
        };
        self.targets.clear();
        self.list_targets.clear();
        self.list_view = None;
        let [fx, fy, fw, fh] = crate::ha_launcher::rimefell_ui::frame_bounds(
            w,
            h,
            Self::rimefell_safe_area(ui.density),
            ui.density,
        );
        // Overlay type and spacing follow the frame's scale, so the sheet grows with the screen
        // behind it when the launcher's UI scale changes.
        let k = (fh / h).clamp(0.6, 1.6);
        ui.fill(0.0, 0.0, w, h, crate::ha_launcher::client::hud::rgba(0, 0, 0, 190));
        let margin = 10.0 * k;
        let sheet = [fx + margin, fy + margin, fw - margin * 2.0, fh - margin * 2.0];
        ui.rounded(sheet[0], sheet[1], sheet[2], sheet[3], 18.0 * k, shell::H2_PANEL);
        ui.border(sheet[0], sheet[1], sheet[2], sheet[3], 18.0 * k, line);
        let width = sheet[2] - 40.0 * k;
        let x = sheet[0] + 20.0 * k;
        ui.text(Face::SemiBold, 24.0 * k, x, sheet[1] + 34.0 * k, shell::TEXT, "News");
        let line_h = 21.0 * k;
        let top = sheet[1] + 52.0 * k;
        let bottom = sheet[1] + sheet[3] - 14.0 * k;
        ui.set_clip(Some([sheet[0], top, sheet[2], (bottom - top).max(1.0)]));
        let mut y = top - news.scroll;
        if news.items.is_empty() {
            let none = "No news yet. New messages show here after the next start.";
            ui.text(Face::Regular, 14.0 * k, x, y + 6.0 * k, dim, none);
        }
        for (index, item) in news.items.iter().enumerate() {
            let title = wrap_text_lines(ui, Face::SemiBold, 18.0 * k, &item.title, width);
            // Paragraph by paragraph: `wrap_text_lines` stops at a card's worth of lines.
            let mut lines = Vec::new();
            for paragraph in item.more.lines() {
                if paragraph.trim().is_empty() {
                    lines.push(String::new());
                } else {
                    lines.extend(wrap_text_lines(ui, Face::Regular, 14.5 * k, paragraph, width));
                }
            }
            let dated = if item.date.is_some() { 20.0 * k } else { 0.0 };
            let linked = if item.link.is_some() { 56.0 * k } else { 0.0 };
            let text = lines.len() as f32 * line_h;
            let height = 18.0 * k + title.len() as f32 * 24.0 * k + dated + 8.0 * k + text + linked
                + 18.0 * k;
            if y + height > top && y < bottom {
                ui.rounded(x, y, width, height, 14.0 * k, shell::H2_FIELD);
                let mut at = y + 18.0 * k;
                for line in &title {
                    ui.text(Face::SemiBold, 18.0 * k, x + 20.0 * k, at, shell::TEXT, line);
                    at += 24.0 * k;
                }
                if let Some(date) = &item.date {
                    ui.text(Face::Regular, 12.0 * k, x + 20.0 * k, at, shell::H2_VIOLET, date);
                    at += dated;
                }
                at += 8.0 * k;
                for line in &lines {
                    if at + line_h > top && at < bottom {
                        ui.text(Face::Regular, 14.5 * k, x + 20.0 * k, at, dim, line);
                    }
                    at += line_h;
                }
                if let Some((label, _, host)) = &item.link {
                    let wide = (ui.measure(Face::SemiBold, 15.0 * k, label) + 44.0 * k).min(width);
                    let rect = [x + 20.0 * k, at + 12.0 * k, wide, 44.0 * k];
                    // The button shows cut at the sheet's edge; only what shows takes a tap.
                    let mut hit = Vec::new();
                    button(ui, &mut hit, rect, label, Action::OpenNews(index), true);
                    if let Some(shown) = ui.clip_rect(rect) {
                        self.targets.push((shown, Action::OpenNews(index)));
                    }
                    if ui.measure(Face::Regular, 11.5 * k, host) + wide + 10.0 * k <= width {
                        let left = rect[0] + wide + 10.0 * k;
                        ui.text(Face::Regular, 11.5 * k, left, at + 27.0 * k, dim, host);
                    }
                }
            }
            y += height + 12.0 * k;
        }
        ui.set_clip(None);
        let content = y + news.scroll - top;
        let maximum = (content - (bottom - top)).max(0.0);
        if news.scroll > maximum {
            news.scroll = maximum;
            if let Some(window) = &self.window {
                window.request_redraw();
            }
        }
        if maximum > 0.0 {
            let view = bottom - top;
            let thumb = (view * view / content).max(20.0 * k).min(view);
            let at = top + (view - thumb) * (news.scroll / maximum).clamp(0.0, 1.0);
            ui.rounded(sheet[0] + sheet[2] - 6.0 * k, at, 4.0 * k, thumb, 2.0 * k, dim);
        }
        let close = [
            sheet[0] + sheet[2] - 100.0 * k,
            sheet[1] + 10.0 * k,
            92.0 * k,
            38.0 * k,
        ];
        button(ui, &mut self.targets, close, "Close", Action::Dismiss, false);
    }

    /// The team's message (`notices`): what doesn't fit is cut with an ellipsis, the link has the
    /// rest.
    fn draw_notice(&mut self, ui: &mut Ui, w: f32, h: f32) {
        // Drawn on top of the shell, in the shell's palette. Layout untouched.
        use crate::ha_launcher::rimefell_design as shell;
        let line = crate::ha_launcher::client::hud::rgba(255, 255, 255, 22);
        let dim = crate::ha_launcher::client::hud::rgba(255, 255, 255, 140);
        let Some(notice) = self.notices.front() else {
            return;
        };
        self.targets.clear();
        self.list_targets.clear();
        self.list_view = None;
        let modal_t = self.anim.modal_anim.clamp(0.2, 1.0);
        // Inside the shell's own frame, like the news sheet: the dim covers the whole surface, the
        // card sits where the screen behind it is and follows the launcher's UI scale.
        let [fx, fy, fw, fh] = crate::ha_launcher::rimefell_ui::frame_bounds(
            w,
            h,
            Self::rimefell_safe_area(ui.density),
            ui.density,
        );
        let k = (fh / h).clamp(0.6, 1.6);
        ui.fill(
            0.0,
            0.0,
            w,
            h,
            crate::ha_launcher::client::hud::rgba(0, 0, 0, (190.0 * modal_t) as u8),
        );
        let line_h = 20.0 * k;
        let width = (fw - 32.0 * k).min(520.0 * k);
        let inner = width - 44.0 * k;
        let mut title = wrap_text_lines(ui, Face::SemiBold, 20.0 * k, &notice.title, inner);
        title.truncate(2);
        let mut lines = wrap_text_lines(ui, Face::Regular, 14.0 * k, &notice.text, inner);
        // The title, the buttons and the margins around the text.
        let around = 22.0 * k + title.len() as f32 * 26.0 * k + 10.0 * k + 20.0 * k + 44.0 * k
            + 20.0 * k;
        let room = (((fh - 24.0 * k - around) / line_h) as usize).max(1);
        if lines.len() > room {
            lines.truncate(room);
            if let Some(last) = lines.last_mut() {
                last.push('…');
            }
        }
        let height = around + lines.len() as f32 * line_h;
        let x = fx + (fw - width) * 0.5;
        let y = fy + (fh - height) * 0.5 + (1.0 - modal_t) * 8.0 * k;
        ui.rounded(x, y, width, height, 20.0 * k, shell::H2_PANEL);
        ui.border(x, y, width, height, 20.0 * k, line);
        let mut at = y + 22.0 * k;
        for line in &title {
            ui.text(Face::SemiBold, 20.0 * k, x + 22.0 * k, at, shell::TEXT, line);
            at += 26.0 * k;
        }
        at += 10.0 * k;
        for line in &lines {
            ui.text(Face::Regular, 14.0 * k, x + 22.0 * k, at, dim, line);
            at += line_h;
        }
        let row = y + height - 64.0 * k;
        let Some((label, _, host)) = &notice.link else {
            let ok = [x + 22.0 * k, row, inner, 44.0 * k];
            button(ui, &mut self.targets, ok, "OK", Action::Dismiss, true);
            return;
        };
        let ok = [x + 22.0 * k, row, 84.0 * k, 44.0 * k];
        button(ui, &mut self.targets, ok, "OK", Action::Dismiss, false);
        let wide = (ui.measure(Face::SemiBold, 15.0 * k, label) + 44.0 * k).min(inner - 94.0 * k);
        let open = [x + 22.0 * k + inner - wide, row, wide, 44.0 * k];
        button(ui, &mut self.targets, open, label, Action::OpenNotice, true);
        // Where the button goes, when there is room for it between the two.
        let left = x + 22.0 * k + 84.0 * k;
        let gap = open[0] - left;
        let measured = ui.measure(Face::Regular, 11.5 * k, host);
        if measured + 16.0 * k <= gap {
            ui.text(
                Face::Regular,
                11.5 * k,
                open[0] - 8.0 * k - measured,
                row + 15.0 * k,
                dim,
                host,
            );
        }
    }

    fn draw_diagnostics_summary_modal(&mut self, ui: &mut Ui, w: f32, h: f32) {
        // Drawn on top of the shell, in the shell's palette. Layout untouched.
        use crate::ha_launcher::rimefell_design as shell;
        let line = crate::ha_launcher::client::hud::rgba(255, 255, 255, 22);
        let dim = crate::ha_launcher::client::hud::rgba(255, 255, 255, 140);
        self.targets.clear();
        self.list_targets.clear();
        self.list_view = None;

        let modal_t = self.anim.modal_anim.clamp(0.25, 1.0);
        ui.rounded(
            0.0,
            0.0,
            w,
            h,
            0.0,
            crate::ha_launcher::client::hud::rgba(4, 6, 14, (198.0 * modal_t) as u8),
        );

        // The panel never exceeds the surface: a floor of 320x248 pushed it past both edges on a
        // narrow or short surface.
        let mw = (w - 28.0).min(560.0);
        let mh = (h - 24.0).min(356.0);
        let mx = (w - mw) * 0.5;
        let my = (h - mh) * 0.5 + (1.0 - modal_t) * 10.0;

        ui.rounded(
            mx + 2.0,
            my + 6.0,
            mw,
            mh,
            22.0,
            crate::ha_launcher::client::hud::rgba(0, 0, 0, 175),
        );
        ui.rounded(mx, my, mw, mh, 22.0, shell::H2_PANEL);
        ui.border(mx, my, mw, mh, 22.0, shell::H2_VIOLET);

        // Header icon & title
        ui.rounded(mx + 18.0, my + 14.0, 36.0, 36.0, 11.0, crate::ha_launcher::client::hud::rgba(124, 77, 255, 40));
        ui.icon(Icon::Terminal, mx + 27.0, my + 23.0, 18.0, shell::H2_VIOLET);
        let head_max = (mw - 64.0 - 18.0).max(60.0);
        let fitted_head = ui.fit_text(
            Face::SemiBold,
            17.0,
            "Diagnostics & Runtime Health Summary",
            head_max,
        );
        ui.text(
            Face::SemiBold,
            17.0,
            mx + 64.0,
            my + 13.0,
            shell::TEXT,
            &fitted_head,
        );
        let fitted_head_sub = ui.fit_text(
            Face::Regular,
            11.5,
            "Live renderer pipeline, profile state, error log & telemetry status",
            head_max,
        );
        ui.text(
            Face::Regular,
            11.5,
            mx + 64.0,
            my + 33.0,
            dim,
            &fitted_head_sub,
        );

        ui.rounded(mx + 16.0, my + 58.0, mw - 32.0, 1.0, 0.0, line);

        // 2x2 Metric Grid Cards
        let c = &self.catalog.config;
        let gx = mx + 18.0;
        let gw = mw - 36.0;
        let half_w = (gw - 10.0) * 0.5;
        let card1_y = my + 68.0;
        let card2_y = card1_y + 52.0;

        let gpu_txt = format!(
            "{}  •  {}% Scale",
            c.renderer.label(),
            c.game_render_scale(&self.home).percent()
        );
        let prof_txt = format!(
            "Profile {}  •  UI {}  •  {}",
            c.profile + 1,
            c.ui_scale_label(),
            c.input_host.label()
        );
        let anim_txt = format!(
            "Launcher Anim: {}  •  Game Anim: {}",
            if c.disable_launcher_animations {
                "OFF"
            } else {
                "ON"
            },
            if c.disable_game_animations {
                "OFF"
            } else {
                "ON"
            }
        );
        let perf_txt = format!(
            "SuperPerf: {}  •  FastUpload: {}  •  GPU Profile: {}",
            if c.super_perf_mode { "ON" } else { "OFF" },
            if c.fast_chunk_upload { "ON" } else { "OFF" },
            if c.device.gpu_profile { "ON" } else { "OFF" }
        );

        for (r_idx, (title, val, x_off, y_pos)) in [
            ("GRAPHICS & DISPLAY PIPELINE", gpu_txt.as_str(), gx, card1_y),
            (
                "ACTIVE PROFILE & INPUT HOST",
                prof_txt.as_str(),
                gx + half_w + 10.0,
                card1_y,
            ),
            ("ANIMATION & MOTION STATE", anim_txt.as_str(), gx, card2_y),
            (
                "PERFORMANCE & UPLOAD BOOST",
                perf_txt.as_str(),
                gx + half_w + 10.0,
                card2_y,
            ),
        ]
        .into_iter()
        .enumerate()
        {
            let _ = r_idx;
            ui.rounded(x_off, y_pos, half_w, 46.0, 12.0, shell::H2_PANEL);
            ui.border(x_off, y_pos, half_w, 46.0, 12.0, line);
            ui.text(
                Face::SemiBold,
                9.5,
                x_off + 10.0,
                y_pos + 6.0,
                shell::H2_VIOLET,
                title,
            );
            let fit_v = ui.fit_text(Face::Medium, 11.2, val, half_w - 20.0);
            ui.text(
                Face::Medium,
                11.2,
                x_off + 10.0,
                y_pos + 23.0,
                shell::TEXT,
                &fit_v,
            );
        }

        // Summary & Error Log Box
        let log_y = card2_y + 54.0;
        let log_h = (mh - (log_y - my) - 60.0).max(52.0);
        ui.rounded(gx, log_y, gw, log_h, 12.0, shell::H2_PANEL);
        ui.border(gx, log_y, gw, log_h, 12.0, line);

        let summary_str = crate::ha_launcher::diagnostics::summary(&self.home);
        let err_str = std::fs::read_to_string(self.home.join("android-error.txt"))
            .ok()
            .map(|e| crate::ha_launcher::diagnostics::redact(&e))
            .unwrap_or_else(|| {
                "None — last session exited cleanly with zero unhandled errors.".into()
            });

        ui.text(
            Face::SemiBold,
            10.0,
            gx + 12.0,
            log_y + 6.0,
            shell::H2_VIOLET,
            "DIAGNOSTICS SUMMARY & LAST HANDLED ERROR",
        );
        let fit_sum = ui.fit_text(Face::Regular, 11.0, &summary_str, gw - 24.0);
        ui.text(
            Face::Regular,
            11.0,
            gx + 12.0,
            log_y + 22.0,
            shell::TEXT,
            &fit_sum,
        );
        let fit_err = ui.fit_text(
            Face::Mono,
            10.2,
            &format!("Last Error: {err_str}"),
            gw - 24.0,
        );
        ui.text(
            Face::Mono,
            10.2,
            gx + 12.0,
            log_y + 39.0,
            dim,
            &fit_err,
        );

        // Bottom Action Buttons: Close | Open Reports | Export ZIP
        let btn_y = my + mh - 46.0;
        let bw3 = (gw - 16.0) / 3.0;
        button(
            ui,
            &mut self.targets,
            [gx, btn_y, bw3, 36.0],
            "Close",
            Action::CloseDiagnosticsSummary,
            false,
        );
        button(
            ui,
            &mut self.targets,
            [gx + bw3 + 8.0, btn_y, bw3, 36.0],
            "Open Reports",
            Action::OpenReportsFolder,
            false,
        );
        button(
            ui,
            &mut self.targets,
            [gx + (bw3 + 8.0) * 2.0, btn_y, bw3, 36.0],
            "Export ZIP",
            Action::ExportDiagnostics,
            true,
        );
    }

    /// Revamped Settings tab matching `45062.jpg` with 2-column MY3 category cards
    /// and dedicated sub-pages for Video, Launcher, Controls, Experimental, and Diagnostics.
    #[allow(clippy::too_many_arguments)]
    fn draw_settings_page(
        &mut self,
        ui: &mut Ui,
        content_x: f32,
        content_w: f32,
        h: f32,
        compact: bool,
        slide_y: f32,
        ime_top_dp: Option<f32>,
    ) {
        let cat = self.catalog.settings_category;
        if cat == SettingsCategory::Overview {
            let fitted_settings = ui.fit_text(Face::SemiBold, 20.0, "Settings", content_w);
            ui.text(
                Face::SemiBold,
                20.0,
                content_x,
                62.0 + slide_y,
                my3_text(),
                &fitted_settings,
            );

            let cards: [(Icon, &str, &str, Action); 6] = [
                (
                    Icon::Monitor,
                    "Video Settings",
                    "Rendering, resolution and performance",
                    Action::SettingsCat(SettingsCategory::Video),
                ),
                (
                    Icon::Gear,
                    "Launcher Settings",
                    "Theme customization, profiles, DPI scale & preferences",
                    Action::SettingsCat(SettingsCategory::Launcher),
                ),
                (
                    Icon::Gamepad,
                    "Controls",
                    "HUD touch layout, buttons, sensitivity and profiles",
                    Action::SettingsCat(SettingsCategory::Controls),
                ),
                (
                    Icon::Flask,
                    "Experimental Stuff",
                    "Unstable features. We put the weird shit here.",
                    Action::SettingsCat(SettingsCategory::Experimental),
                ),
                (
                    Icon::Terminal,
                    "Diagnostics",
                    "Logs, device info and troubleshooting",
                    Action::SettingsCat(SettingsCategory::Diagnostics),
                ),
                (
                    Icon::MicrosoftGrid,
                    "Account",
                    "Microsoft and Xbox sign-in",
                    Action::Account,
                ),
            ];

            let grid_top = 98.0 + slide_y;
            let gap_x = 14.0;
            let gap_y = 12.0;
            // The grid's columns follow the width the content box has: one on a phone, two once two
            // cards are readable, three on a tablet where two would leave the row half empty.
            let cols = if content_w >= 760.0 {
                3
            } else if content_w >= 430.0 {
                2
            } else {
                1
            };
            let card_w = (content_w - gap_x * (cols as f32 - 1.0)) / cols as f32;
            let rows = (cards.len() + cols - 1) / cols;
            let card_h =
                ((h - grid_top - 52.0 - gap_y * (rows as f32 - 1.0)) / rows as f32).clamp(68.0, 92.0);

            for (idx, (icon, title, subtitle, action)) in cards.into_iter().enumerate() {
                let col = idx % cols;
                let row = idx / cols;
                let cx = content_x + col as f32 * (card_w + gap_x);
                let cy = grid_top + row as f32 * (card_h + gap_y);
                let rect = [cx, cy, card_w, card_h];

                ui.rounded(cx, cy, card_w, card_h, 16.0, my3_card_bg());
                ui.border(cx, cy, card_w, card_h, 16.0, my3_card_border());

                // Left vector icon + vertical divider line matching 45062.jpg
                let icon_size = 20.0;
                ui.icon(
                    icon,
                    cx + 20.0,
                    cy + (card_h - icon_size) * 0.5,
                    icon_size,
                    my3_accent(),
                );
                ui.rounded(
                    cx + 54.0,
                    cy + card_h * 0.26,
                    1.5,
                    card_h * 0.48,
                    0.75,
                    my3_border(),
                );

                let text_x = cx + 68.0;
                let text_max = (card_w - 82.0).max(60.0);
                let fitted_title = ui.fit_text(Face::SemiBold, 15.5, title, text_max);
                let fitted_sub = ui.fit_text(Face::Regular, 12.5, subtitle, text_max);
                let text_block_y = cy + (card_h - 40.0) * 0.5;
                ui.text(
                    Face::SemiBold,
                    15.5,
                    text_x,
                    text_block_y,
                    my3_text(),
                    &fitted_title,
                );
                ui.text(
                    Face::Regular,
                    12.5,
                    text_x,
                    text_block_y + 22.0,
                    my3_muted(),
                    &fitted_sub,
                );

                self.list_targets.push((rect, action));
                self.targets.push((rect, action));
            }
            return;
        }

        // Sub-category Header Bar with hierarchical Back button
        let header_y = 60.0 + slide_y;
        let back_cat = if cat == SettingsCategory::Theme {
            SettingsCategory::Launcher
        } else {
            SettingsCategory::Overview
        };
        button(
            ui,
            &mut self.targets,
            [content_x, header_y, 88.0, 32.0],
            "← Back",
            Action::SettingsCat(back_cat),
            false,
        );
        let fitted_cat = ui.fit_text(
            Face::SemiBold,
            18.5,
            cat.title(),
            (content_w - 104.0).max(80.0),
        );
        ui.text(
            Face::SemiBold,
            18.5,
            content_x + 100.0,
            header_y + 3.0,
            my3_text(),
            &fitted_cat,
        );

        let list_top = 102.0 + slide_y;
        let list_bottom = h - 42.0;
        let card_h = 58.0;
        let step_y = 66.0;

        let game_home = self.catalog.config.game_home(&self.home);
        let opts =
            crate::ha_launcher::client::settings::Settings::load(&game_home.join("options.txt"));
        let touch_cfg = crate::ha_launcher::client::touch::Settings::load_from(
            &game_home.join("sunrise-touch.json"),
        );

        match cat {
            SettingsCategory::Video => {
                let c = &self.catalog.config;
                let extra_ime = if ime_top_dp.is_some() { 180.0 } else { 0.0 };
                let renderer_str = format!("{} v", c.renderer.label());
                let res_pct = opts.sunrise.resolution_scale;
                let res_frac = (res_pct - 25) as f32 / 175.0;
                let res_str = if self.catalog.editing == Some("render_scale") {
                    self.catalog.render_scale_text.clone()
                } else {
                    format!("{res_pct}%")
                };
                let rd_str = format!("{} chunks", opts.render_distance);
                let rd_frac = ((opts.render_distance - 2) as f32 / 30.0).clamp(0.0, 1.0);
                let sd_str = format!("{} chunks", opts.simulation_distance);
                let sd_frac = ((opts.simulation_distance - 5) as f32 / 27.0).clamp(0.0, 1.0);
                let fov_str = format!("{:.0}°", opts.fov);
                let fov_frac = ((opts.fov - 30.0) / 80.0).clamp(0.0, 1.0);
                let preset_str = format!("{} ›", capitalize(&opts.graphics_preset));
                let fps_str = if opts.max_fps >= 260 {
                    "Unlimited ›".to_owned()
                } else {
                    format!("{} FPS ›", opts.max_fps)
                };
                let clouds_str = match opts.clouds.as_str() {
                    "false" => "Off ›",
                    "fast" => "Fast ›",
                    _ => "Fancy ›",
                };
                let game_anim_off = c.disable_game_animations || touch_cfg.disable_game_animations;

                let mut rows = vec![
                    (
                        "DISPLAY, RESOLUTION & RENDERER PIPELINE",
                        "Hardware GPU backend, 3D resolution scale & display geometry",
                        SettingControl::SectionHeader(c.renderer.label(), Icon::Monitor),
                    ),
                    (
                        "Rendering backend (Vulkan / GLES)",
                        "Hardware GPU driver pipeline used when launching Minecraft",
                        SettingControl::Button(&renderer_str, Action::Renderer, true),
                    ),
                    (
                        "Client resolution scale",
                        "3D framebuffer resolution percentage (also adjustable live in-game via Floating Menu)",
                        if self.catalog.editing == Some("render_scale") {
                            SettingControl::TextField {
                                label: "SCALE %",
                                value: &self.catalog.render_scale_text,
                                hint: "25 - 200%",
                                active: true,
                                action: Action::Field("render_scale"),
                            }
                        } else {
                            SettingControl::Slider {
                                value_label: &res_str,
                                fraction: res_frac,
                                minus_action: Action::RenderScaleDelta(-5),
                                plus_action: Action::RenderScaleDelta(5),
                            }
                        },
                    ),
                    (
                        "IN-GAME GRAPHICS, DISTANCES & MOTION",
                        "Chunk visibility, simulation radius, FOV, framerate & animation controls",
                        SettingControl::SectionHeader("Minecraft Video", Icon::Shaders),
                    ),
                    (
                        "Render Distance",
                        "Visible chunk radius (6–8 chunks recommended on Mali-G52 with shaders)",
                        SettingControl::Slider {
                            value_label: &rd_str,
                            fraction: rd_frac,
                            minus_action: Action::RenderDistDelta(-2),
                            plus_action: Action::RenderDistDelta(2),
                        },
                    ),
                    (
                        "Simulation Distance",
                        "Active entity and block-tick radius around the player",
                        SettingControl::Slider {
                            value_label: &sd_str,
                            fraction: sd_frac,
                            minus_action: Action::SimDistDelta(-1),
                            plus_action: Action::SimDistDelta(1),
                        },
                    ),
                    (
                        "Field of View (FOV)",
                        "Horizontal camera view angle in degrees",
                        SettingControl::Slider {
                            value_label: &fov_str,
                            fraction: fov_frac,
                            minus_action: Action::FovDelta(-5.0),
                            plus_action: Action::FovDelta(5.0),
                        },
                    ),
                    (
                        "Graphics Quality Preset",
                        "Cycle between Fast, Fancy and Fabulous rendering modes",
                        SettingControl::Button(&preset_str, Action::CycleGraphicsPreset, false),
                    ),
                    (
                        "Max Framerate Ceiling",
                        "Cap gameplay FPS to save power or unlock for high-refresh displays",
                        SettingControl::Button(&fps_str, Action::CycleMaxFps, false),
                    ),
                    (
                        "Vertical Sync & Cloud Rendering",
                        "Tap switch to toggle VSync, or cycle Clouds in in-game video options",
                        SettingControl::Toggle(opts.vsync, Action::ToggleVsync),
                    ),
                    (
                        "Menu Background Blur",
                        "Cached zero-lag backdrop blur when opening inventory or pause menus",
                        SettingControl::Toggle(opts.menu_blur > 0, Action::ToggleMenuBlur),
                    ),
                    (
                        "Disable In-Game Animations",
                        "Turn off animated block textures, chunk fade, hand bobbing & UI transitions completely",
                        SettingControl::Toggle(game_anim_off, Action::ToggleGameAnimations),
                    ),
                ];
                let values = display_settings::values(&opts);
                // After the renderer and the resolution scale, before the video settings.
                rows.splice(3..3, display_settings::rows(&opts, &values));
                let max_scroll =
                    (rows.len() as f32 * step_y + extra_ime - (list_bottom - list_top)).max(0.0);
                self.catalog.scroll = self.catalog.scroll.clamp(0.0, max_scroll);
                self.list_view = Some([list_top, list_bottom, max_scroll]);
                let _ = clouds_str;

                ui.set_clip(Some([
                    content_x - 2.0,
                    list_top,
                    content_w + 4.0,
                    (list_bottom - list_top).max(1.0),
                ]));
                for (i, (title, sub, ctrl)) in rows.into_iter().enumerate() {
                    let y = list_top + i as f32 * step_y - self.catalog.scroll;
                    if y + card_h < list_top || y > list_bottom {
                        continue;
                    }
                    draw_setting_card(
                        ui,
                        &mut self.targets,
                        &mut self.list_targets,
                        content_x,
                        y,
                        content_w,
                        card_h,
                        title,
                        sub,
                        ctrl,
                    );
                }
                ui.set_clip(None);
            }
            SettingsCategory::Launcher => {
                let c = &self.catalog.config;
                let count = 11;
                let extra_ime = if ime_top_dp.is_some() { 180.0 } else { 0.0 };
                let max_scroll =
                    (count as f32 * step_y + extra_ime - (list_bottom - list_top)).max(0.0);
                self.catalog.scroll = self.catalog.scroll.clamp(0.0, max_scroll);
                self.list_view = Some([list_top, list_bottom, max_scroll]);

                let theme_str = format!("{} ›", c.theme.preset.label());
                let ui_scale_str = format!("{} v", c.ui_scale_label());
                let profile_str = format!("Profile {} v", c.profile + 1);
                let input_str = format!("{} v", c.input_host.label());
                let worker_str = if c.worker_limit == 0 {
                    "Auto (Big.LITTLE Safe) v".to_owned()
                } else {
                    format!("{} threads v", c.worker_limit)
                };
                let game_anim_off = c.disable_game_animations || touch_cfg.disable_game_animations;

                let rows: [(&str, &str, SettingControl<'_>); 11] = [
                    (
                        "APPEARANCE, DPI SCALING & MOTION",
                        "Material 3 Expressive theme studio, adaptive phone DPI scaling & animation toggles",
                        SettingControl::SectionHeader(c.theme.preset.label(), Icon::Settings),
                    ),
                    (
                        "Theme",
                        "Preset themes, custom solid/accent colors, multi-stop gradients & light/dark mode",
                        SettingControl::Button(
                            &theme_str,
                            Action::SettingsCat(SettingsCategory::Theme),
                            true,
                        ),
                    ),
                    (
                        "Launcher UI scale (Phone DPI)",
                        "Adapts launcher cards, text and buttons to your screen DPI",
                        SettingControl::Button(&ui_scale_str, Action::UiScale, false),
                    ),
                    (
                        "Disable Launcher Animations",
                        "Turn off page transitions, nav rail slides, shimmer & modal animations in launcher",
                        SettingControl::Toggle(
                            c.disable_launcher_animations,
                            Action::ToggleLauncherAnimations,
                        ),
                    ),
                    (
                        "Disable In-Game Animations",
                        "Turn off animated block textures, chunk fade, view bobbing & HUD animations in-game",
                        SettingControl::Toggle(game_anim_off, Action::ToggleGameAnimations),
                    ),
                    (
                        "PROFILES, WORKER THREADS & STORAGE",
                        "Isolated game profiles, input mode, CPU worker threads & game folders",
                        SettingControl::SectionHeader(&profile_str, Icon::Folder),
                    ),
                    (
                        "Active game profile",
                        "Each profile isolates its own worlds, mods and options",
                        SettingControl::Button(&profile_str, Action::Profile, false),
                    ),
                    (
                        "Open directly in the game",
                        "Start in the selected instance. H > Launcher and the pause menu can still open the launcher",
                        SettingControl::Toggle(c.open_directly, Action::ToggleOpenDirectly),
                    ),
                    (
                        "Input host mode",
                        "Switch between touchscreen HUD and physical mouse/keyboard",
                        SettingControl::Button(&input_str, Action::InputHost, false),
                    ),
                    (
                        "Chunk worker thread ceiling",
                        "Background worldgen and chunk meshing worker limit",
                        SettingControl::Button(&worker_str, Action::WorkerLimit, false),
                    ),
                    (
                        "Open game & world folders",
                        "Manage saves, resource packs and mods in Android Files",
                        SettingControl::Button("Open Files", Action::GameFiles, false),
                    ),
                ];

                ui.set_clip(Some([
                    content_x - 2.0,
                    list_top,
                    content_w + 4.0,
                    (list_bottom - list_top).max(1.0),
                ]));
                for (i, (title, sub, ctrl)) in rows.into_iter().enumerate() {
                    let y = list_top + i as f32 * step_y - self.catalog.scroll;
                    if y + card_h < list_top || y > list_bottom {
                        continue;
                    }
                    draw_setting_card(
                        ui,
                        &mut self.targets,
                        &mut self.list_targets,
                        content_x,
                        y,
                        content_w,
                        card_h,
                        title,
                        sub,
                        ctrl,
                    );
                }
                ui.set_clip(None);
            }
            SettingsCategory::Theme => {
                use crate::ha_launcher::client::ui_theme::{
                    BackgroundMode, GradientDirection, THEME_ACCENT_SWATCHES,
                    THEME_BG_SWATCHES_DARK, THEME_BG_SWATCHES_LIGHT, ThemeAppearance, ThemePreset,
                    color,
                };
                let theme_cfg = self.catalog.config.theme.clone();
                let resolved = theme_cfg.resolve();
                let total_h = if theme_cfg.background_mode == BackgroundMode::Gradient {
                    690.0
                } else {
                    580.0
                };
                let extra_ime = if ime_top_dp.is_some() { 200.0 } else { 0.0 };
                let max_scroll = (total_h + extra_ime - (list_bottom - list_top)).max(0.0);
                if let Some(ime_y) = ime_top_dp {
                    let target_row_y = match self.catalog.editing {
                        Some("theme_accent") => Some(list_top + 320.0),
                        Some("theme_bg" | "theme_surface") => Some(list_top + 404.0),
                        Some("theme_grad_start" | "theme_grad_mid" | "theme_grad_end") => {
                            Some(list_top + 532.0)
                        }
                        _ => None,
                    };
                    if let Some(raw_y) = target_row_y {
                        let vis_y = raw_y - self.catalog.scroll;
                        if vis_y + 56.0 > ime_y - 12.0 {
                            self.catalog.scroll =
                                (raw_y + 56.0 - (ime_y - 16.0)).clamp(0.0, max_scroll);
                        }
                    }
                }
                self.catalog.scroll = self.catalog.scroll.clamp(0.0, max_scroll);
                self.list_view = Some([list_top, list_bottom, max_scroll]);

                ui.set_clip(Some([
                    content_x - 2.0,
                    list_top,
                    content_w + 4.0,
                    (list_bottom - list_top).max(1.0),
                ]));
                let mut cy = list_top - self.catalog.scroll;

                // 1. Live Interactive Theme Preview Card (with smooth pulse on change)
                let pulse = 0.985 + 0.015 * self.anim.theme_pulse;
                let prev_h = 96.0;
                let pw = content_w * pulse;
                let px = content_x + (content_w - pw) * 0.5;
                if cy + prev_h >= list_top && cy <= list_bottom {
                    ui.rounded(px, cy, pw, prev_h, 16.0, resolved.surface);
                    ui.clipped([px + 2.0, cy + 2.0, pw - 4.0, prev_h - 4.0], |ui| {
                        ui.draw_theme_background(
                            px + 2.0,
                            cy + 2.0,
                            pw - 4.0,
                            prev_h - 4.0,
                            &resolved,
                        );
                    });
                    ui.stroke_rounded(px, cy, pw, prev_h, 16.0, 1.5, resolved.accent);

                    // Mini surface card inside Live Preview
                    let inner_w = (pw - 28.0).max(160.0);
                    let inner_x = px + 14.0;
                    let inner_y = cy + 12.0;
                    ui.rounded(inner_x, inner_y, inner_w, 72.0, 12.0, resolved.surface);
                    ui.border(inner_x, inner_y, inner_w, 72.0, 12.0, resolved.border);
                    ui.rounded(
                        inner_x + 12.0,
                        inner_y + 12.0,
                        42.0,
                        20.0,
                        6.0,
                        resolved.accent_soft,
                    );
                    ui.centered_fit(
                        Face::SemiBold,
                        9.5,
                        [inner_x + 12.0, inner_y + 12.0, 42.0, 20.0],
                        resolved.accent,
                        "LIVE",
                    );
                    let p_title = format!(
                        "{} • {} • {}",
                        theme_cfg.preset.label(),
                        if resolved.is_light { "Light" } else { "Dark" },
                        theme_cfg.background_mode.label()
                    );
                    let fit_pt =
                        ui.fit_text(Face::SemiBold, 13.5, &p_title, (inner_w - 190.0).max(80.0));
                    ui.text(
                        Face::SemiBold,
                        13.5,
                        inner_x + 62.0,
                        inner_y + 11.0,
                        resolved.text_primary,
                        &fit_pt,
                    );
                    let p_sub = format!(
                        "Accent {}  •  Background {}",
                        theme_cfg.custom_accent_hex,
                        if resolved.is_gradient {
                            format!(
                                "{} → {}",
                                theme_cfg.gradient_start_hex, theme_cfg.gradient_end_hex
                            )
                        } else {
                            theme_cfg.custom_bg_hex.clone()
                        }
                    );
                    let fit_ps =
                        ui.fit_text(Face::Regular, 11.0, &p_sub, (inner_w - 190.0).max(80.0));
                    ui.text(
                        Face::Regular,
                        11.0,
                        inner_x + 12.0,
                        inner_y + 42.0,
                        resolved.text_muted,
                        &fit_ps,
                    );

                    // Reset to Default button inside Live Preview card
                    let reset_r = [inner_x + inner_w - 118.0, inner_y + 18.0, 106.0, 36.0];
                    button(
                        ui,
                        &mut self.targets,
                        reset_r,
                        "Reset Default",
                        Action::ResetTheme,
                        false,
                    );
                    self.list_targets.push((reset_r, Action::ResetTheme));
                }
                cy += prev_h + 14.0;

                // 2. Appearance Mode (Dark Mode vs Light Mode) & Background Mode (Solid vs Gradient)
                if cy + 44.0 >= list_top && cy <= list_bottom {
                    let half = (content_w - 10.0) * 0.5;
                    let quarter = (half - 6.0) * 0.5;
                    for (i, (lbl, mode, active)) in [
                        ("Dark", ThemeAppearance::Dark, !resolved.is_light),
                        ("Light", ThemeAppearance::Light, resolved.is_light),
                    ]
                    .into_iter()
                    .enumerate()
                    {
                        let r = [content_x + i as f32 * (quarter + 6.0), cy, quarter, 38.0];
                        button(
                            ui,
                            &mut self.targets,
                            r,
                            lbl,
                            Action::SetThemeAppearance(mode),
                            active,
                        );
                        self.list_targets
                            .push((r, Action::SetThemeAppearance(mode)));
                    }
                    for (i, (lbl, bmode, active)) in [
                        (
                            "Solid BG",
                            BackgroundMode::Solid,
                            theme_cfg.background_mode == BackgroundMode::Solid,
                        ),
                        (
                            "Gradient BG",
                            BackgroundMode::Gradient,
                            theme_cfg.background_mode == BackgroundMode::Gradient,
                        ),
                    ]
                    .into_iter()
                    .enumerate()
                    {
                        let r = [
                            content_x + half + 10.0 + i as f32 * (quarter + 6.0),
                            cy,
                            quarter,
                            38.0,
                        ];
                        button(
                            ui,
                            &mut self.targets,
                            r,
                            lbl,
                            Action::SetThemeBackgroundMode(bmode),
                            active,
                        );
                        self.list_targets
                            .push((r, Action::SetThemeBackgroundMode(bmode)));
                    }
                }
                cy += 50.0;

                // 3. Preset Themes Grid (8 Presets: 2 rows x 4 columns on wide, or 4 rows x 2 columns on compact)
                ui.text(
                    Face::SemiBold,
                    12.5,
                    content_x,
                    cy,
                    my3_accent(),
                    "PRESET THEMES",
                );
                cy += 22.0;
                let p_cols = if compact { 2 } else { 4 };
                let p_gap = 8.0;
                let p_w = (content_w - p_gap * (p_cols as f32 - 1.0)) / p_cols as f32;
                let p_h = 54.0;
                let p_rows = ThemePreset::ALL.len().div_ceil(p_cols);
                for (idx, preset) in ThemePreset::ALL.into_iter().enumerate() {
                    let col = idx % p_cols;
                    let row = idx / p_cols;
                    let rx = content_x + col as f32 * (p_w + p_gap);
                    let ry = cy + row as f32 * (p_h + p_gap);
                    let r = [rx, ry, p_w, p_h];
                    let active = theme_cfg.preset == preset;
                    self.list_targets
                        .push((r, Action::SelectThemePreset(preset)));
                    if ry + p_h >= list_top && ry <= list_bottom {
                        ui.rounded(
                            rx,
                            ry,
                            p_w,
                            p_h,
                            12.0,
                            if active {
                                my3_nav_active()
                            } else {
                                my3_card_bg()
                            },
                        );
                        ui.stroke_rounded(
                            rx,
                            ry,
                            p_w,
                            p_h,
                            12.0,
                            if active { 1.8 } else { 1.0 },
                            if active {
                                my3_accent()
                            } else {
                                my3_card_border()
                            },
                        );
                        let (p_bg, _, p_acc, _, _, _, _) = preset.palette_rgb();
                        ui.rounded(rx + 10.0, ry + 11.0, 16.0, 16.0, 8.0, color::hex(p_bg, 255));
                        ui.stroke_rounded(
                            rx + 10.0,
                            ry + 11.0,
                            16.0,
                            16.0,
                            8.0,
                            1.2,
                            color::hex(p_acc, 255),
                        );
                        ui.rounded(
                            rx + 20.0,
                            ry + 15.0,
                            12.0,
                            12.0,
                            6.0,
                            color::hex(p_acc, 255),
                        );
                        let fit_lbl = ui.fit_text(Face::SemiBold, 11.8, preset.label(), p_w - 42.0);
                        ui.text(
                            Face::SemiBold,
                            11.8,
                            rx + 36.0,
                            ry + 8.0,
                            my3_text(),
                            &fit_lbl,
                        );
                        let fit_sub =
                            ui.fit_text(Face::Regular, 9.5, preset.subtitle(), p_w - 20.0);
                        ui.text(
                            Face::Regular,
                            9.5,
                            rx + 10.0,
                            ry + 31.0,
                            my3_muted(),
                            &fit_sub,
                        );
                        if let Some(c) = ui.clip_rect(r) {
                            self.targets.push((c, Action::SelectThemePreset(preset)));
                        }
                    }
                }
                cy += p_rows as f32 * (p_h + p_gap) + 8.0;

                // 4. Custom Accent Color Swatches + Hex Input
                ui.text(
                    Face::SemiBold,
                    12.5,
                    content_x,
                    cy,
                    my3_accent(),
                    "CUSTOM ACCENT COLOR",
                );
                cy += 22.0;
                if cy + 52.0 >= list_top && cy <= list_bottom {
                    ui.rounded(content_x, cy, content_w, 50.0, 12.0, my3_card_bg());
                    ui.border(content_x, cy, content_w, 50.0, 12.0, my3_card_border());
                    let sw_size = 30.0;
                    let sw_gap = 8.0;
                    for (i, (rgb, hex_str, _name)) in THEME_ACCENT_SWATCHES.into_iter().enumerate()
                    {
                        let sx = content_x + 12.0 + i as f32 * (sw_size + sw_gap);
                        if sx + sw_size > content_x + content_w - 134.0 {
                            break;
                        }
                        let sr = [sx, cy + 10.0, sw_size, sw_size];
                        let is_sel = theme_cfg.custom_accent_hex.eq_ignore_ascii_case(hex_str);
                        ui.rounded(sr[0], sr[1], sr[2], sr[3], 15.0, color::hex(rgb, 255));
                        if is_sel {
                            ui.stroke_rounded(
                                sr[0] - 2.0,
                                sr[1] - 2.0,
                                sr[2] + 4.0,
                                sr[3] + 4.0,
                                17.0,
                                2.0,
                                my3_text(),
                            );
                        }
                        if let Some(c) = ui.clip_rect(sr) {
                            self.targets.push((c, Action::SelectAccentSwatch(rgb)));
                            self.list_targets.push((c, Action::SelectAccentSwatch(rgb)));
                        }
                    }
                    let hex_btn_r = ui.text_field(
                        content_x + content_w - 126.0,
                        cy + 5.0,
                        114.0,
                        40.0,
                        "ACCENT HEX",
                        &theme_cfg.custom_accent_hex,
                        "#9A7BFF",
                        self.catalog.editing == Some("theme_accent"),
                    );
                    if let Some(c) = ui.clip_rect(hex_btn_r) {
                        self.targets.push((c, Action::Field("theme_accent")));
                    }
                    self.list_targets
                        .push((hex_btn_r, Action::Field("theme_accent")));
                }
                cy += 62.0;

                // 5. Custom Background & Surface Colors
                ui.text(
                    Face::SemiBold,
                    12.5,
                    content_x,
                    cy,
                    my3_accent(),
                    "CUSTOM SOLID BACKGROUND & SURFACE COLORS",
                );
                cy += 22.0;
                if cy + 52.0 >= list_top && cy <= list_bottom {
                    ui.rounded(content_x, cy, content_w, 50.0, 12.0, my3_card_bg());
                    ui.border(content_x, cy, content_w, 50.0, 12.0, my3_card_border());
                    let bg_swatches = if resolved.is_light {
                        THEME_BG_SWATCHES_LIGHT
                    } else {
                        THEME_BG_SWATCHES_DARK
                    };
                    let sw_size = 30.0;
                    let sw_gap = 8.0;
                    for (i, (rgb, hex_str, _name)) in bg_swatches.into_iter().enumerate() {
                        let sx = content_x + 12.0 + i as f32 * (sw_size + sw_gap);
                        if sx + sw_size > content_x + content_w - 238.0 {
                            break;
                        }
                        let sr = [sx, cy + 10.0, sw_size, sw_size];
                        let is_sel = theme_cfg.custom_bg_hex.eq_ignore_ascii_case(hex_str);
                        ui.rounded(sr[0], sr[1], sr[2], sr[3], 15.0, color::hex(rgb, 255));
                        ui.stroke_rounded(
                            sr[0],
                            sr[1],
                            sr[2],
                            sr[3],
                            15.0,
                            if is_sel { 2.0 } else { 1.0 },
                            if is_sel { my3_accent() } else { my3_border() },
                        );
                        if let Some(c) = ui.clip_rect(sr) {
                            self.targets.push((c, Action::SelectBgSwatch(rgb)));
                            self.list_targets.push((c, Action::SelectBgSwatch(rgb)));
                        }
                    }
                    let bg_hex_r = ui.text_field(
                        content_x + content_w - 232.0,
                        cy + 5.0,
                        108.0,
                        40.0,
                        "BG HEX",
                        &theme_cfg.custom_bg_hex,
                        "#13111C",
                        self.catalog.editing == Some("theme_bg"),
                    );
                    if let Some(c) = ui.clip_rect(bg_hex_r) {
                        self.targets.push((c, Action::Field("theme_bg")));
                    }
                    self.list_targets
                        .push((bg_hex_r, Action::Field("theme_bg")));

                    let surf_hex_r = ui.text_field(
                        content_x + content_w - 118.0,
                        cy + 5.0,
                        108.0,
                        40.0,
                        "CARD HEX",
                        &theme_cfg.custom_surface_hex,
                        "#1D192B",
                        self.catalog.editing == Some("theme_surface"),
                    );
                    if let Some(c) = ui.clip_rect(surf_hex_r) {
                        self.targets.push((c, Action::Field("theme_surface")));
                    }
                    self.list_targets
                        .push((surf_hex_r, Action::Field("theme_surface")));
                }
                cy += 62.0;

                // 6. Custom Gradient Direction & Color Stops
                ui.text(
                    Face::SemiBold,
                    12.5,
                    content_x,
                    cy,
                    my3_accent(),
                    "CUSTOM GRADIENT DIRECTION & COLOR STOPS",
                );
                cy += 22.0;
                if cy + 44.0 >= list_top && cy <= list_bottom {
                    let dir_w = (content_w - 18.0) * 0.25;
                    for (i, dir) in GradientDirection::ALL.into_iter().enumerate() {
                        let r = [content_x + i as f32 * (dir_w + 6.0), cy, dir_w, 36.0];
                        button(
                            ui,
                            &mut self.targets,
                            r,
                            dir.label(),
                            Action::SetGradientDirection(dir),
                            theme_cfg.gradient_direction == dir,
                        );
                        self.list_targets
                            .push((r, Action::SetGradientDirection(dir)));
                    }
                }
                cy += 44.0;

                if cy + 54.0 >= list_top && cy <= list_bottom {
                    ui.rounded(content_x, cy, content_w, 50.0, 12.0, my3_card_bg());
                    ui.border(content_x, cy, content_w, 50.0, 12.0, my3_card_border());
                    let stop_w = ((content_w - 36.0) / 3.0).max(80.0);
                    for (i, (lbl, hex_val, field_name)) in [
                        (
                            "Stop 1",
                            theme_cfg.gradient_start_hex.as_str(),
                            "theme_grad_start",
                        ),
                        (
                            if theme_cfg.use_three_stops {
                                "Mid Stop"
                            } else {
                                "Mid (Off)"
                            },
                            theme_cfg.gradient_mid_hex.as_str(),
                            "theme_grad_mid",
                        ),
                        (
                            "End Stop",
                            theme_cfg.gradient_end_hex.as_str(),
                            "theme_grad_end",
                        ),
                    ]
                    .into_iter()
                    .enumerate()
                    {
                        let r = ui.text_field(
                            content_x + 8.0 + i as f32 * (stop_w + 8.0),
                            cy + 5.0,
                            stop_w,
                            40.0,
                            lbl,
                            hex_val,
                            "#1A1333",
                            self.catalog.editing == Some(field_name),
                        );
                        if let Some(c) = ui.clip_rect(r) {
                            self.targets.push((c, Action::Field(field_name)));
                        }
                        self.list_targets.push((r, Action::Field(field_name)));
                    }
                }
                cy += 58.0;

                if cy + 44.0 >= list_top && cy <= list_bottom {
                    let half = (content_w - 8.0) * 0.5;
                    let three_r = [content_x, cy, half, 38.0];
                    button(
                        ui,
                        &mut self.targets,
                        three_r,
                        if theme_cfg.use_three_stops {
                            "3-Stop Gradient: Enabled"
                        } else {
                            "2-Stop Gradient (Tap for 3)"
                        },
                        Action::ToggleGradientThreeStops,
                        theme_cfg.use_three_stops,
                    );
                    self.list_targets
                        .push((three_r, Action::ToggleGradientThreeStops));

                    let mid_lbl = format!(
                        "Mid Stop Position: {:.0}%",
                        theme_cfg.gradient_mid_pos * 100.0
                    );
                    let mid_r = [content_x + half + 8.0, cy, half, 38.0];
                    button(
                        ui,
                        &mut self.targets,
                        mid_r,
                        &mid_lbl,
                        Action::StepGradientMidPos(1),
                        false,
                    );
                    self.list_targets
                        .push((mid_r, Action::StepGradientMidPos(1)));
                }

                ui.set_clip(None);
            }
            SettingsCategory::Controls => {
                let count = 26;
                let max_scroll = (74.0 + count as f32 * step_y - (list_bottom - list_top)).max(0.0);
                self.catalog.scroll = self.catalog.scroll.clamp(0.0, max_scroll);
                self.list_view = Some([list_top, list_bottom, max_scroll]);

                let style = touch_cfg.control_style;
                let is_mcpe = style == crate::ha_launcher::client::touch::ControlStyle::Mcpe;
                let is_goy = style == crate::ha_launcher::client::touch::ControlStyle::GoyControl;
                let sys_name = style.label();
                let sys_presets =
                    crate::ha_launcher::client::touch::Settings::list_presets(&game_home, style);
                let preset_label = format!(
                    "{} ({} presets) v",
                    touch_cfg.preset_name,
                    sys_presets.len()
                );
                let preset_sub = format!(
                    "{}  •  controls/{}/{}.json{}",
                    touch_cfg.preset_description,
                    style.storage_subdir(),
                    touch_cfg.preset_id,
                    if touch_cfg.is_default_preset() {
                        " (Protected Default)"
                    } else {
                        ""
                    }
                );
                let editor_title = format!("{} Control Editor", sys_name);
                let editor_sub = match style {
                    crate::ha_launcher::client::touch::ControlStyle::Mcpe => {
                        "Customize MCPE controls with exact Minecraft sprites, size, opacity & alignment"
                    }
                    crate::ha_launcher::client::touch::ControlStyle::GoyControl => {
                        "Customize GoyControl buttons, custom keys, toggle, swipe & pass-through"
                    }
                };
                let preset_row_title = format!("{} Preset Selector", sys_name);
                let copy_title = format!("Copy {} Preset ('{}')", sys_name, touch_cfg.preset_name);
                let copy_btn_label = if self.catalog.editing == Some("profile_name")
                    && self.catalog.config.preset_edit_mode == "copy"
                {
                    "Typing Name..."
                } else if self.catalog.editing == Some("profile_desc")
                    && self.catalog.config.preset_edit_mode == "copy"
                {
                    "Typing Desc..."
                } else {
                    "Copy Preset"
                };
                let edit_meta_title = format!("Edit {} Preset Name & Description", sys_name);
                let edit_meta_sub = if touch_cfg.is_default_preset() {
                    "Default layout is protected and cannot be renamed or overwritten; use Copy Preset"
                } else {
                    "Pencil / Edit: rename or update description of the selected user preset"
                };
                let edit_meta_btn = if touch_cfg.is_default_preset() {
                    "Protected"
                } else if self.catalog.editing == Some("profile_name")
                    && self.catalog.config.preset_edit_mode == "edit"
                {
                    "Typing Name..."
                } else if self.catalog.editing == Some("profile_desc")
                    && self.catalog.config.preset_edit_mode == "edit"
                {
                    "Typing Desc..."
                } else {
                    "Edit (Pencil)"
                };

                let mouse_sens = format!("{:.0}%", opts.sensitivity * 200.0);
                let touch_sens = format!("{:.0}%", touch_cfg.sensitivity * 100.0);
                let btn_scale = format!("{:.0}%", touch_cfg.button_scale * 100.0);
                let ptr_size = format!("{:.0}%", touch_cfg.virtual_mouse_pointer_scale * 100.0);
                let gyro_sens = format!("{:.0}%", touch_cfg.gyro_sensitivity * 100.0);
                let touch_sens_frac = ((touch_cfg.sensitivity - 0.20) / 2.30).clamp(0.0, 1.0);
                let btn_scale_frac = ((touch_cfg.button_scale - 0.50) / 1.50).clamp(0.0, 1.0);
                let ptr_size_frac =
                    ((touch_cfg.virtual_mouse_pointer_scale - 0.50) / 1.50).clamp(0.0, 1.0);
                let gyro_sens_frac = ((touch_cfg.gyro_sensitivity - 0.20) / 2.80).clamp(0.0, 1.0);
                let mouse_sens_frac = opts.sensitivity.clamp(0.0, 1.0) as f32;
                let scheme_str = touch_cfg.mode.label();
                let zone_str = touch_cfg.joystick_style.move_area.label();
                let invert_y_active = opts.invert_y || touch_cfg.invert_y;
                let sprint_latch_active = opts.toggle_sprint || touch_cfg.sprint_toggle;

                let rows: [(&str, &str, SettingControl<'_>); 27] = [
                    (
                        "LAYOUT EDITOR & PRESET PROFILES",
                        "Visual HUD canvas editor, multi-profile switcher, duplication & JSON export",
                        SettingControl::SectionHeader(sys_name, Icon::MenuEquals),
                    ),
                    (
                        &editor_title,
                        editor_sub,
                        SettingControl::Button(
                            "Customize Controls",
                            Action::OpenControlEditor,
                            true,
                        ),
                    ),
                    (
                        &preset_row_title,
                        &preset_sub,
                        SettingControl::Button(&preset_label, Action::ControlProfileChooser, false),
                    ),
                    (
                        &copy_title,
                        "Duplicate selected layout into a new independent preset with custom name & description",
                        if self.catalog.editing == Some("profile_name") {
                            SettingControl::TextField {
                                label: "PRESET NAME",
                                value: &self.catalog.config.custom_profile_name,
                                hint: "Enter preset name",
                                active: true,
                                action: Action::Field("profile_name"),
                            }
                        } else {
                            SettingControl::Button(copy_btn_label, Action::CopyActivePreset, false)
                        },
                    ),
                    (
                        &edit_meta_title,
                        edit_meta_sub,
                        if self.catalog.editing == Some("profile_desc") {
                            SettingControl::TextField {
                                label: "DESCRIPTION",
                                value: &self.catalog.config.custom_profile_desc,
                                hint: "Enter preset description",
                                active: true,
                                action: Action::Field("profile_desc"),
                            }
                        } else {
                            SettingControl::Button(
                                edit_meta_btn,
                                Action::EditActivePresetMeta,
                                false,
                            )
                        },
                    ),
                    (
                        "Export Active Control Preset",
                        "Export current layout JSON to Sunrise Reports & controls folder",
                        SettingControl::Button("Export JSON", Action::ExportControlProfile, false),
                    ),
                    (
                        "CAMERA LOOK & AIMING SENSITIVITY",
                        "Touch swipe responsiveness, 3D look multiplier, Y-axis inversion & crosshair mode",
                        SettingControl::SectionHeader("CAMERA", Icon::Shaders),
                    ),
                    (
                        "Sensitivity (Touch Look Speed)",
                        "Direct finger drag camera rotation speed multiplier",
                        SettingControl::Slider {
                            value_label: &touch_sens,
                            fraction: touch_sens_frac,
                            minus_action: Action::TouchSensDelta(-0.10),
                            plus_action: Action::TouchSensDelta(0.10),
                        },
                    ),
                    (
                        "3D Camera Base Sensitivity",
                        "Base in-game 3D look sensitivity stored in options.txt",
                        SettingControl::Slider {
                            value_label: &mouse_sens,
                            fraction: mouse_sens_frac,
                            minus_action: Action::MouseSensDelta(-0.05),
                            plus_action: Action::MouseSensDelta(0.05),
                        },
                    ),
                    (
                        "Invert Y-Axis",
                        "Inverts vertical camera look direction for touch and mouse",
                        SettingControl::Toggle(invert_y_active, Action::ToggleInvertY),
                    ),
                    (
                        "Split Touch (Aim & Look)",
                        "Separates aiming and camera look with center crosshair",
                        SettingControl::Toggle(touch_cfg.crosshair(), Action::ToggleSplitControls),
                    ),
                    (
                        "MOVEMENT, HUD SCALE & ERGONOMICS",
                        "On-screen button scale, thumbstick vs D-Pad, active touch zone & haptics",
                        SettingControl::SectionHeader("ERGONOMICS", Icon::Settings),
                    ),
                    (
                        "HUD Button Scale",
                        "Global size multiplier for on-screen touch buttons",
                        SettingControl::Slider {
                            value_label: &btn_scale,
                            fraction: btn_scale_frac,
                            minus_action: Action::ButtonScaleDelta(-0.10),
                            plus_action: Action::ButtonScaleDelta(0.10),
                        },
                    ),
                    (
                        "Movement Control Scheme",
                        "Switch between classic D-Pad buttons and analog thumb joystick",
                        SettingControl::Button(scheme_str, Action::ToggleControlScheme, false),
                    ),
                    (
                        "Joystick Active Touch Zone",
                        "Choose Follow Finger, Mid-Bottom Left, Right Side, or Fixed origin",
                        SettingControl::Button(zone_str, Action::CycleJoystickZone, false),
                    ),
                    (
                        "Left-Handed HUD Mirroring",
                        "Mirrors movement controls to the right side of the screen",
                        SettingControl::Toggle(touch_cfg.left_handed, Action::ToggleLeftHanded),
                    ),
                    (
                        "Toggle Sprint Mode",
                        "Latch sprint on a single tap instead of holding the sprint button",
                        SettingControl::Toggle(sprint_latch_active, Action::ToggleSprintLatch),
                    ),
                    (
                        "Inventory Walk Controls",
                        "Keep movement controls active while inventory or chest screens are open",
                        SettingControl::Toggle(
                            touch_cfg.inventory_controls,
                            Action::ToggleInventoryControls,
                        ),
                    ),
                    (
                        "Auto-Jump",
                        "Automatically jump when walking up 1-block terrain steps",
                        SettingControl::Toggle(opts.auto_jump, Action::ToggleAutoJump),
                    ),
                    (
                        "Control Hub Button",
                        "Show the top-left control menu button",
                        SettingControl::Toggle(
                            touch_cfg.show_control_hub,
                            Action::ToggleControlHub,
                        ),
                    ),
                    (
                        "UI Vibration",
                        "Vibration when pressing interface buttons",
                        SettingControl::Toggle(touch_cfg.ui_vibrate, Action::ToggleTouchUiVibrate),
                    ),
                    (
                        "Gameplay Vibration",
                        "Vibration for damage and block breaking",
                        SettingControl::Toggle(touch_cfg.vibrate, Action::ToggleTouchVibrate),
                    ),
                    (
                        "VIRTUAL MOUSE & GYROSCOPE MOTION",
                        "Windows 11 menu cursor scaling and motion-assisted gyroscope aiming",
                        SettingControl::SectionHeader("POINTER & GYRO", Icon::Play),
                    ),
                    (
                        "Authoritative Virtual Mouse",
                        "Enable virtual mouse pointer in menus and on-demand in GoyControl",
                        SettingControl::Toggle(
                            touch_cfg.virtual_mouse_enabled,
                            Action::ToggleVirtualMouseEnabled,
                        ),
                    ),
                    (
                        "Virtual Cursor Scale",
                        "Adjust size of the Windows 11 virtual mouse arrow in menus",
                        SettingControl::Slider {
                            value_label: &ptr_size,
                            fraction: ptr_size_frac,
                            minus_action: Action::PointerSizeDelta(-0.10),
                            plus_action: Action::PointerSizeDelta(0.10),
                        },
                    ),
                    (
                        "Gyroscope Aiming",
                        "Tilt your phone for fine bow and crosshair aiming adjustments",
                        SettingControl::Toggle(touch_cfg.gyroscope, Action::ToggleGyro),
                    ),
                    (
                        "Gyroscope Sensitivity",
                        "Fine-tune motion tilt speed when Gyroscope Aiming is enabled",
                        SettingControl::Slider {
                            value_label: &gyro_sens,
                            fraction: gyro_sens_frac,
                            minus_action: Action::GyroSensDelta(-0.10),
                            plus_action: Action::GyroSensDelta(0.10),
                        },
                    ),
                ];

                ui.set_clip(Some([
                    content_x - 2.0,
                    list_top,
                    content_w + 4.0,
                    (list_bottom - list_top).max(1.0),
                ]));

                // M3 Expressive Control Engine Hero Selector Cards
                let picker_y = list_top - self.catalog.scroll;
                if picker_y + 66.0 >= list_top && picker_y <= list_bottom {
                    let half_w = (content_w - 10.0) * 0.5;
                    for (i, (title, sub, badge, selected, action)) in [
                        (
                            "MCPE (Default)",
                            "Vanilla touch sprites, D-Pad & thumbstick",
                            "CLASSIC HUD",
                            is_mcpe,
                            Action::SelectControlMode(
                                crate::ha_launcher::client::touch::ControlStyle::Mcpe,
                            ),
                        ),
                        (
                            "GoyControl",
                            "Custom multi-bind HUD, macros & pass-through",
                            "PRO OVERLAY",
                            is_goy,
                            Action::SelectControlMode(
                                crate::ha_launcher::client::touch::ControlStyle::GoyControl,
                            ),
                        ),
                    ]
                    .into_iter()
                    .enumerate()
                    {
                        let rx = content_x + i as f32 * (half_w + 10.0);
                        let rect = [rx, picker_y, half_w, 66.0];
                        if let Some(c) = ui.clip_rect(rect) {
                            self.targets.push((c, action));
                        }
                        self.list_targets.push((rect, action));
                        ui.rounded(
                            rx,
                            picker_y,
                            half_w,
                            66.0,
                            18.0,
                            if selected {
                                my3_surface()
                            } else {
                                my3_card_bg()
                            },
                        );
                        ui.border(
                            rx,
                            picker_y,
                            half_w,
                            66.0,
                            18.0,
                            if selected {
                                my3_accent()
                            } else {
                                my3_card_border()
                            },
                        );
                        if selected {
                            ui.rounded(rx + 4.0, picker_y + 12.0, 4.0, 42.0, 2.0, my3_accent());
                        }
                        let rad_x = rx + 16.0;
                        let rad_y = picker_y + 23.0;
                        ui.stroke_rounded(
                            rad_x,
                            rad_y,
                            20.0,
                            20.0,
                            10.0,
                            1.8,
                            if selected { my3_accent() } else { my3_muted() },
                        );
                        if selected {
                            ui.rounded(rad_x + 5.0, rad_y + 5.0, 10.0, 10.0, 5.0, my3_accent());
                        }
                        let chip_w = 78.0;
                        let chip_x = rx + half_w - chip_w - 10.0;
                        ui.rounded(
                            chip_x,
                            picker_y + 10.0,
                            chip_w,
                            20.0,
                            10.0,
                            if selected {
                                my3_accent_soft()
                            } else {
                                my3_surface_high()
                            },
                        );
                        ui.centered_fit(
                            Face::SemiBold,
                            8.5,
                            [chip_x + 4.0, picker_y + 10.0, chip_w - 8.0, 20.0],
                            if selected { my3_accent() } else { my3_muted() },
                            if selected { "ACTIVE" } else { badge },
                        );
                        let text_x = rx + 44.0;
                        let max_w = (half_w - 134.0).max(56.0);
                        let fitted = ui.fit_text(Face::SemiBold, 14.5, title, max_w);
                        ui.text(
                            Face::SemiBold,
                            14.5,
                            text_x,
                            picker_y + 11.0,
                            my3_text(),
                            &fitted,
                        );
                        let sub_max_w = (half_w - 54.0).max(60.0);
                        let fitted_sub = ui.fit_text(Face::Regular, 11.5, sub, sub_max_w);
                        ui.text(
                            Face::Regular,
                            11.5,
                            text_x,
                            picker_y + 36.0,
                            my3_muted(),
                            &fitted_sub,
                        );
                    }
                }

                for (i, (title, sub, ctrl)) in rows.into_iter().enumerate() {
                    let y = list_top + 74.0 + i as f32 * step_y - self.catalog.scroll;
                    if y + card_h < list_top || y > list_bottom {
                        continue;
                    }
                    draw_setting_card(
                        ui,
                        &mut self.targets,
                        &mut self.list_targets,
                        content_x,
                        y,
                        content_w,
                        card_h,
                        title,
                        sub,
                        ctrl,
                    );
                }
                ui.set_clip(None);
            }
            SettingsCategory::Experimental => {
                let c = &self.catalog.config;
                let count = 8;
                let max_scroll = (count as f32 * step_y - (list_bottom - list_top)).max(0.0);
                self.catalog.scroll = self.catalog.scroll.clamp(0.0, max_scroll);
                self.list_view = Some([list_top, list_bottom, max_scroll]);

                let active_mode_badge = if c.super_perf_mode {
                    "Super Perf Active"
                } else if c.battery_perf_mode {
                    "Battery Saver Active"
                } else if c.max_fps_mode {
                    "260 FPS Uncapped"
                } else {
                    "Balanced Default"
                };

                let rows: [(&str, &str, SettingControl<'_>); 8] = [
                    (
                        "PERFORMANCE PROFILES & GPU PIPELINE",
                        "Hardware-tuned presets for Mali-G52 / Adreno GPUs and high-refresh displays",
                        SettingControl::SectionHeader(active_mode_badge, Icon::Flask),
                    ),
                    (
                        "Super Performance Mode",
                        "Aggressive chunk culling, fast clouds, minimal particles & Vulkan batching",
                        SettingControl::Toggle(c.super_perf_mode, Action::ToggleSuperPerf),
                    ),
                    (
                        "Battery Performance Mode",
                        "Caps framerate to 60 FPS with VSync and reduces background worker wakeups",
                        SettingControl::Toggle(c.battery_perf_mode, Action::ToggleBatteryPerf),
                    ),
                    (
                        "Max FPS Mode (Uncapped 260 FPS)",
                        "Disables VSync, unlocks framerate ceiling and requests maximum display Hz",
                        SettingControl::Toggle(c.max_fps_mode, Action::ToggleMaxFpsMode),
                    ),
                    (
                        "LOW-LATENCY INPUT, STREAMING & SCHEDULER",
                        "4 MiB chunk upload budget boost, GPU pass profiling & leaf culling",
                        SettingControl::SectionHeader("Engine Tuning", Icon::Gear),
                    ),
                    (
                        "Fast Chunk Mesh Upload Boost",
                        "Increases per-frame GPU upload budget to 4 MiB to eliminate movement stutter",
                        SettingControl::Toggle(c.fast_chunk_upload, Action::ToggleFastChunkUpload),
                    ),
                    (
                        "Detailed GPU Pass Profiling",
                        "Records per-pass GPU timings in diagnostic reports (adds minor overhead)",
                        SettingControl::Toggle(c.device.gpu_profile, Action::GpuProfile),
                    ),
                    (
                        "Experimental Leaf Culling",
                        "Simplifies dense foliage and changes its appearance; applies on next Play",
                        SettingControl::Toggle(
                            c.experimental_leaf_culling,
                            Action::ToggleExperimentalLeaves,
                        ),
                    ),
                ];

                ui.set_clip(Some([
                    content_x - 2.0,
                    list_top,
                    content_w + 4.0,
                    (list_bottom - list_top).max(1.0),
                ]));
                for (i, (title, sub, ctrl)) in rows.into_iter().enumerate() {
                    let y = list_top + i as f32 * step_y - self.catalog.scroll;
                    if y + card_h < list_top || y > list_bottom {
                        continue;
                    }
                    draw_setting_card(
                        ui,
                        &mut self.targets,
                        &mut self.list_targets,
                        content_x,
                        y,
                        content_w,
                        card_h,
                        title,
                        sub,
                        ctrl,
                    );
                }
                ui.set_clip(None);
            }
            SettingsCategory::Diagnostics => {
                let c = &self.catalog.config;
                let count = 7;
                let max_scroll = (count as f32 * step_y - (list_bottom - list_top)).max(0.0);
                self.catalog.scroll = self.catalog.scroll.clamp(0.0, max_scroll);
                self.list_view = Some([list_top, list_bottom, max_scroll]);

                let has_err = self.home.join("android-error.txt").is_file();
                let health_badge = if has_err {
                    "Crash Log Recorded"
                } else {
                    "Runtime Healthy"
                };

                let rows: [(&str, &str, SettingControl<'_>); 7] = [
                    (
                        "RUNTIME HEALTH & CRASH DIAGNOSTICS",
                        "Live engine summary, shader/Vulkan health check, crash logs & ZIP bundle export",
                        SettingControl::SectionHeader(health_badge, Icon::Terminal),
                    ),
                    (
                        "Inspect logs & device summary",
                        "Open interactive Diagnostics & Runtime Health Summary dialog",
                        SettingControl::Button("View Summary", Action::Logs, true),
                    ),
                    (
                        "Export diagnostic report (.zip)",
                        "Packages logs and device info into a local ZIP for troubleshooting",
                        SettingControl::Button("Export ZIP", Action::ExportDiagnostics, false),
                    ),
                    (
                        "FRAME TELEMETRY & WORLD STORAGE",
                        "JSONL frame-time recorder and direct access to profile world saves",
                        SettingControl::SectionHeader("Telemetry & Saves", Icon::Folder),
                    ),
                    (
                        "Record gameplay performance",
                        "Captures frame-time and chunk-build telemetry during Play (up to 30 min)",
                        SettingControl::Toggle(c.record_performance, Action::RecordPerformance),
                    ),
                    (
                        "Export raw performance data (.jsonl)",
                        "Share or inspect recorded frame telemetry in Android Files",
                        SettingControl::Button("Export JSONL", Action::ExportPerformance, false),
                    ),
                    (
                        "World backup & file manager",
                        "Open worlds folder in system Files to back up or copy saves",
                        SettingControl::Button("World Files", Action::WorldFiles, false),
                    ),
                ];

                ui.set_clip(Some([
                    content_x - 2.0,
                    list_top,
                    content_w + 4.0,
                    (list_bottom - list_top).max(1.0),
                ]));
                for (i, (title, sub, ctrl)) in rows.into_iter().enumerate() {
                    let y = list_top + i as f32 * step_y - self.catalog.scroll;
                    if y + card_h < list_top || y > list_bottom {
                        continue;
                    }
                    draw_setting_card(
                        ui,
                        &mut self.targets,
                        &mut self.list_targets,
                        content_x,
                        y,
                        content_w,
                        card_h,
                        title,
                        sub,
                        ctrl,
                    );
                }
                ui.set_clip(None);
            }
            // Not reachable from the category grid yet.
            SettingsCategory::Overview | SettingsCategory::Account => {}
        }
    }

    /// Moves the shell to a rail page and keeps the old layer's page in step. The shell's pages that
    /// have an old-layer twin open it; the rest put the old layer on Home, so a fallback draw or a
    /// dialog never shows a page the player is not on. The rail avatar and Servers>All used to move
    /// the shell only, leaving the old layer pointing at whatever page it was left on.
    fn shell_page(&mut self, rail: usize) {
        crate::ha_launcher::rimefell_ui::set_active(rail);
        // The rail starts a page at its top, so an open Settings card closes.
        crate::ha_launcher::rimefell_ui::set_settings_card(0);
        let page = RIMEFELL_RAIL_PAGES
            .get(rail)
            .copied()
            .flatten()
            .unwrap_or(crate::ha_launcher::catalog::Page::Play);
        self.open_page(page);
    }

    /// Switches the active profile: the same steps the launcher's own chooser takes, in one place so
    /// the home screen's pills and its profile chip cannot drift from it.
    fn choose_profile(&mut self, profile: u32) -> Result<()> {
        std::fs::create_dir_all(if profile == 0 {
            self.home.clone()
        } else {
            self.home.join("profiles").join(format!("profile-{profile}"))
        })?;
        self.catalog.config.profile = profile;
        self.catalog.config.save(&self.home)?;
        self.catalog.refresh(&self.home);
        invalidate_shell_lists();
        crate::ha_launcher::display::migrate_preferences(&self.catalog.config, &self.home);
        self.configure_screen();
        Ok(())
    }

    pub(super) fn activate(&mut self, events: &ActiveEventLoop) -> Result<()> {
        let (Some(r), Some(gui)) = (&self.renderer, &self.gui) else {
            return Ok(());
        };
        let mut b = HudBatch::scratch([r.config.width, r.config.height]);
        let ui = Ui::mobile(&gui.atlas, &mut b, (0.0, 0.0));
        let p = self.focus.and_then(|index| self.targets.get(index)).map_or(
            [
                self.cursor.0 as f32 / ui.density,
                self.cursor.1 as f32 / ui.density,
            ],
            |([x, y, w, h], _)| [x + w / 2.0, y + h / 2.0],
        );
        let action = self
            .targets
            .iter()
            .rev()
            .find(|([x, y, w, h], _)| {
                (*x..*x + *w).contains(&p[0]) && (*y..*y + *h).contains(&p[1])
            })
            .map(|(_, a)| *a);
        if crate::ha_launcher::documents::busy() {
            return Ok(());
        }
        if self.catalog.busy()
            && !matches!(
                action,
                Some(
                    Action::PauseCatalogDownload
                        | Action::CancelCatalogDownload
                        | Action::Page(_)
                        | Action::Account
                )
            )
        {
            return Ok(());
        }
        self.feedback = action.map(|action| (action, std::time::Instant::now()));
        self.focus = None;
        if action.is_some() && crate::ha_launcher::client::official_install::ready(&self.home) {
            let audio = self.audio.get_or_insert_with(|| {
                let mut audio = crate::ha_launcher::client::audio::Audio::new(
                    &crate::ha_launcher::client::resource_source::ResourceSource::directory(
                        crate::ha_launcher::client::logging::private_home().join("resources"),
                    ),
                );
                let settings = crate::ha_launcher::client::settings::Settings::load(
                    &self
                        .catalog
                        .config
                        .game_home(&self.home)
                        .join("options.txt"),
                );
                audio.master = settings.volumes[0] as f32;
                let mut volumes = settings.volumes.map(|gain| gain as f32);
                volumes[0] = 1.0;
                crate::ha_launcher::client::settings::set_source_volumes(volumes);
                audio
            });
            audio.play_button_click();
        }
        self.perform(action, events)
    }

    /// Runs one of the launcher's actions: the body a tap on a drawn control reaches. A control the
    /// shell draws and a control the old pages draw go through this one path, so the two cannot
    /// drift apart, and a shell row can run a real action instead of a second copy of it.
    fn perform(&mut self, action: Option<Action>, events: &ActiveEventLoop) -> Result<()> {
        match action {
            Some(Action::PauseInstall) => {
                let next = !self.install_paused.load(Ordering::Relaxed);
                self.install_paused.store(next, Ordering::Relaxed);
            }
            Some(Action::CancelInstall) => {
                self.install_cancelled.store(true, Ordering::Relaxed);
                self.install_paused.store(false, Ordering::Relaxed);
                self.worker = None;
                self.catalog.status = "Game preparation cancelled.".into();
            }
            Some(Action::PauseCatalogDownload) => {
                self.catalog.toggle_pause();
            }
            Some(Action::CancelCatalogDownload) => {
                self.catalog.cancel_download();
            }
            Some(Action::ConfirmExit) => {
                events.exit();
            }
            Some(Action::SettingsCat(cat)) => {
                self.catalog.settings_category = cat;
                self.catalog.scroll = 0.0;
                self.anim.trigger_page_transition();
            }
            Some(Action::OpenProject(index)) => {
                if let Some(project) = self.catalog.results.get(index).cloned() {
                    self.catalog
                        .open_project_modal(&self.home, project, None, Some(index));
                }
            }
            Some(Action::OpenBundledProject(id)) => {
                if let Some((_, title, desc)) =
                    crate::ha_launcher::client::mod_list::ANDROID_BUNDLED
                        .iter()
                        .find(|(bid, _, _)| *bid == id)
                {
                    let project = crate::ha_launcher::browser::Project {
                        source: crate::ha_launcher::browser::SourceId::Sunrise,
                        id: (*id).to_owned(),
                        slug: (*id).to_owned(),
                        title: (*title).to_owned(),
                        summary: (*desc).to_owned(),
                        author: "Sunrise Built-in".into(),
                        downloads: 0,
                        icon: None,
                        page: String::new(),
                        kind: crate::ha_launcher::browser::Kind::Mod,
                        license: "MIT / Apache-2.0".into(),
                        game_versions: vec![crate::ha_launcher::browser::GAME.into()],
                        loaders: vec!["sunrise".into()],
                    };
                    self.catalog
                        .open_project_modal(&self.home, project, Some(id), None);
                }
            }
            Some(Action::CloseProjectModal) => {
                self.catalog.project_modal = None;
                self.catalog.modal_worker = None;
            }
            Some(Action::SelectModalVersion(v_idx)) => {
                if let Some(modal) = &mut self.catalog.project_modal {
                    modal.selected_version = v_idx;
                }
            }
            Some(Action::InstallModalProject) => {
                if let Some(modal) = self.catalog.project_modal.take() {
                    self.catalog.modal_worker = None;
                    if let Some(id) = modal.bundled_id {
                        self.toggle_bundled_mod(id)?;
                    } else if let Some(idx) = modal.catalog_index {
                        self.catalog.install(&self.home, idx);
                        invalidate_shell_lists();
                    }
                }
            }
            Some(Action::UiScale) => self.open_chooser(chooser::Kind::UiScale),
            Some(Action::ChooseUiScale(pct)) => {
                self.catalog.config.ui_scale_percent = pct;
                crate::ha_launcher::client::ui_theme::set_ui_scale_percent(pct);
                self.catalog.config.save(&self.home)?;
                self.chooser = None;
                self.catalog.status = format!(
                    "Launcher UI scale set to {}.",
                    self.catalog.config.ui_scale_label()
                );
            }
            // Video settings mutations
            Some(Action::RenderScaleDelta(delta)) => {
                self.modify_game_settings(|s| {
                    s.sunrise.resolution_scale =
                        (s.sunrise.resolution_scale as i32 + delta).clamp(25, 200) as u32
                });
            }
            Some(Action::RenderDistDelta(delta)) => {
                self.modify_game_settings(|s| {
                    s.render_distance = (s.render_distance + delta).clamp(2, 32);
                });
            }
            Some(Action::SimDistDelta(delta)) => {
                self.modify_game_settings(|s| {
                    s.simulation_distance = (s.simulation_distance + delta).clamp(5, 32);
                });
            }
            Some(Action::FovDelta(delta)) => {
                self.modify_game_settings(|s| {
                    s.fov = (s.fov + delta).clamp(30.0, 110.0);
                });
            }
            Some(Action::CycleMaxFps) => {
                self.modify_game_settings(|s| {
                    s.max_fps = match s.max_fps {
                        0..=45 => 60,
                        46..=75 => 90,
                        76..=105 => 120,
                        106..=200 => 260,
                        _ => 30,
                    };
                });
            }
            Some(Action::CycleGraphicsPreset) => {
                self.modify_game_settings(|s| {
                    s.graphics_preset = match s.graphics_preset.as_str() {
                        "fast" => "fancy".into(),
                        "fancy" => "fabulous".into(),
                        _ => "fast".into(),
                    };
                });
            }
            Some(Action::ToggleVsync) => {
                self.modify_game_settings(|s| s.vsync = !s.vsync);
            }
            Some(Action::ToggleSmoothLighting) => {
                self.modify_game_settings(|s| s.smooth_lighting = !s.smooth_lighting);
            }
            Some(Action::CycleClouds) => {
                self.modify_game_settings(|s| {
                    s.clouds = match s.clouds.as_str() {
                        "false" => "fast".into(),
                        "fast" => "true".into(),
                        _ => "false".into(),
                    };
                });
            }
            Some(Action::ToggleMenuBlur) => {
                self.modify_game_settings(|s| {
                    s.menu_blur = if s.menu_blur > 0 { 0 } else { 4 };
                });
            }
            // Experimental settings mutations
            Some(Action::ToggleSuperPerf) => {
                self.catalog.config.super_perf_mode = !self.catalog.config.super_perf_mode;
                if self.catalog.config.super_perf_mode {
                    self.catalog.config.battery_perf_mode = false;
                    self.catalog.config.renderer =
                        crate::ha_launcher::catalog::RendererMode::Vulkan;
                }
                crate::ha_launcher::client::ui_theme::motion::set_reduced_motion(
                    self.catalog.config.super_perf_mode || self.catalog.config.battery_perf_mode,
                );
                self.catalog.config.save(&self.home)?;
                self.catalog.config.apply_experimental_to_game(&self.home);
                self.catalog.status = if self.catalog.config.super_perf_mode {
                    "Super Performance Mode enabled: fast chunk culling, minimal particles & Vulkan batching."
                } else {
                    "Super Performance Mode disabled."
                }
                .into();
            }
            Some(Action::ToggleBatteryPerf) => {
                self.catalog.config.battery_perf_mode = !self.catalog.config.battery_perf_mode;
                if self.catalog.config.battery_perf_mode {
                    self.catalog.config.super_perf_mode = false;
                    self.catalog.config.max_fps_mode = false;
                }
                crate::ha_launcher::client::ui_theme::motion::set_reduced_motion(
                    self.catalog.config.super_perf_mode || self.catalog.config.battery_perf_mode,
                );
                self.catalog.config.save(&self.home)?;
                self.catalog.config.apply_experimental_to_game(&self.home);
                self.catalog.status = if self.catalog.config.battery_perf_mode {
                    "Battery Performance Mode enabled: 60 FPS cap with VSync and balanced workers."
                } else {
                    "Battery Performance Mode disabled."
                }
                .into();
            }
            Some(Action::ToggleMaxFpsMode) => {
                self.catalog.config.max_fps_mode = !self.catalog.config.max_fps_mode;
                if self.catalog.config.max_fps_mode {
                    self.catalog.config.battery_perf_mode = false;
                }
                self.catalog.config.save(&self.home)?;
                self.catalog.config.apply_experimental_to_game(&self.home);
                self.catalog.status = if self.catalog.config.max_fps_mode {
                    "Max FPS Mode enabled: 260 FPS uncapped with VSync disabled."
                } else {
                    "Max FPS Mode disabled."
                }
                .into();
            }
            Some(Action::ToggleExperimentalLeaves) => {
                self.catalog.config.experimental_leaf_culling ^= true;
                self.catalog.config.save(&self.home)?;
            }
            Some(Action::ToggleFastChunkUpload) => {
                self.catalog.config.fast_chunk_upload = !self.catalog.config.fast_chunk_upload;
                self.catalog.config.save(&self.home)?;
                self.catalog.config.apply_experimental_to_game(&self.home);
                self.catalog.status = if self.catalog.config.fast_chunk_upload {
                    "Fast Chunk Mesh Upload Boost active."
                } else {
                    "Standard chunk mesh upload active."
                }
                .into();
            }
            // Controls & Control Editor actions
            Some(Action::SelectControlMode(style)) => {
                let game_home = self.catalog.config.game_home(&self.home);
                let mut touch = crate::ha_launcher::client::touch::Settings::load_from(
                    &game_home.join("sunrise-touch.json"),
                );
                touch.switch_control_system(&game_home, style);
                self.catalog.status = format!(
                    "Control Mode set to {} (Active preset: '{}').",
                    style.label(),
                    touch.preset_name
                );
            }
            Some(Action::OpenControlEditor) => {
                let game_home = self.catalog.config.game_home(&self.home);
                let mut tc = crate::ha_launcher::client::touch::TouchControls::default();
                tc.settings = crate::ha_launcher::client::touch::Settings::load_from(
                    &game_home.join("sunrise-touch.json"),
                );
                tc.open_editor();
                self.control_editor = Some(tc);
            }
            Some(Action::CloseControlEditor) => {
                if let Some(mut tc) = self.control_editor.take() {
                    let game_home = self.catalog.config.game_home(&self.home);
                    if !tc.settings.is_default_preset() {
                        let _ = tc.settings.save_replace_preset(&game_home);
                    } else {
                        let _ = tc.settings.save_to(&game_home.join("sunrise-touch.json"));
                    }
                    self.catalog.status = format!(
                        "Saved {} preset '{}'.",
                        tc.settings.control_style.label(),
                        tc.settings.preset_name
                    );
                }
            }
            Some(Action::ControlProfileChooser) => {
                self.open_chooser(chooser::Kind::ControlProfile);
            }
            Some(Action::ChooseControlProfile(idx)) => {
                let game_home = self.catalog.config.game_home(&self.home);
                let mut touch = crate::ha_launcher::client::touch::Settings::load_from(
                    &game_home.join("sunrise-touch.json"),
                );
                let style = touch.control_style;
                let presets =
                    crate::ha_launcher::client::touch::Settings::list_presets(&game_home, style);
                if let Some(meta) = presets.get(idx as usize) {
                    touch.select_preset(&game_home, style, &meta.id);
                    self.catalog.status = format!(
                        "Selected {} preset '{}' ({}).",
                        style.label(),
                        meta.name,
                        meta.description
                    );
                }
                self.chooser = None;
            }
            Some(Action::CopyActivePreset) => {
                let game_home = self.catalog.config.game_home(&self.home);
                let touch = crate::ha_launcher::client::touch::Settings::load_from(
                    &game_home.join("sunrise-touch.json"),
                );
                self.catalog.config.preset_edit_mode = "copy".into();
                self.catalog.config.custom_profile_name = format!("{} Copy", touch.preset_name);
                self.catalog.config.custom_profile_desc = touch.preset_description.clone();
                self.catalog.editing = Some("profile_name");
                crate::ha_launcher::platform::show(&self.catalog.config.custom_profile_name);
                self.catalog.status = format!(
                    "Step 1/2: Enter new {} preset name and press Enter.",
                    touch.control_style.label()
                );
            }
            Some(Action::EditActivePresetMeta) => {
                let game_home = self.catalog.config.game_home(&self.home);
                let touch = crate::ha_launcher::client::touch::Settings::load_from(
                    &game_home.join("sunrise-touch.json"),
                );
                if touch.is_default_preset() {
                    self.catalog.status = format!(
                        "{} Default preset is protected and cannot be renamed or overwritten. Use 'Copy Preset' to create an editable copy.",
                        touch.control_style.label()
                    );
                } else {
                    self.catalog.config.preset_edit_mode = "edit".into();
                    self.catalog.config.custom_profile_name = touch.preset_name.clone();
                    self.catalog.config.custom_profile_desc = touch.preset_description.clone();
                    self.catalog.editing = Some("profile_name");
                    crate::ha_launcher::platform::show(&self.catalog.config.custom_profile_name);
                    self.catalog.status = format!(
                        "Step 1/2: Edit {} preset name and press Enter.",
                        touch.control_style.label()
                    );
                }
            }
            Some(Action::SaveControlProfileAsNew) => {
                let game_home = self.catalog.config.game_home(&self.home);
                let touch = crate::ha_launcher::client::touch::Settings::load_from(
                    &game_home.join("sunrise-touch.json"),
                );
                self.catalog.config.preset_edit_mode = "copy".into();
                self.catalog.config.custom_profile_name = format!("{} Copy", touch.preset_name);
                self.catalog.config.custom_profile_desc = touch.preset_description.clone();
                self.catalog.editing = Some("profile_name");
                crate::ha_launcher::platform::show(&self.catalog.config.custom_profile_name);
                self.catalog.status = format!(
                    "Step 1/2: Enter new {} preset name and press Enter.",
                    touch.control_style.label()
                );
            }
            Some(Action::ExportControlProfile) => {
                let game_home = self.catalog.config.game_home(&self.home);
                let touch = crate::ha_launcher::client::touch::Settings::load_from(
                    &game_home.join("sunrise-touch.json"),
                );
                match touch.export_profile(&self.home, &game_home, &touch.preset_id) {
                    Ok(path) => {
                        let file_name = path
                            .file_name()
                            .unwrap_or_default()
                            .to_string_lossy()
                            .into_owned();
                        let _ = crate::ha_launcher::platform::open_documents("reports");
                        self.catalog.status = format!(
                            "Exported '{}' to Reports & controls/{}/{}.json.",
                            file_name,
                            touch.control_style.storage_subdir(),
                            touch.preset_id
                        );
                    }
                    Err(e) => self.catalog.status = e.to_string(),
                }
            }
            Some(Action::ImportControlProfile) => {
                let game_home = self.catalog.config.game_home(&self.home);
                let touch = crate::ha_launcher::client::touch::Settings::load_from(
                    &game_home.join("sunrise-touch.json"),
                );
                let _ = std::fs::create_dir_all(
                    game_home
                        .join("controls")
                        .join(touch.control_style.storage_subdir()),
                );
                let _ = crate::ha_launcher::platform::open_documents(
                    crate::ha_launcher::document_store::ROOT,
                );
                self.catalog.status = format!(
                    "Place any .json preset file in controls/{}/ and select it under {} Preset Selector.",
                    touch.control_style.storage_subdir(),
                    touch.control_style.label()
                );
            }
            Some(Action::MouseSensDelta(delta)) => {
                self.modify_game_settings(|s| {
                    s.sensitivity = (s.sensitivity + f64::from(delta)).clamp(0.05, 1.0);
                });
            }
            Some(Action::TouchSensDelta(delta)) => {
                self.modify_touch_settings(|t| {
                    t.sensitivity = (t.sensitivity + delta).clamp(0.10, 3.0);
                });
            }
            Some(Action::VirtualMouseSpeedDelta(delta)) => {
                self.modify_touch_settings(|t| {
                    t.virtual_mouse_sensitivity =
                        (t.virtual_mouse_sensitivity + delta).clamp(0.25, 3.0);
                });
            }
            Some(Action::ButtonScaleDelta(delta)) => {
                self.modify_touch_settings(|t| {
                    t.button_scale = (t.button_scale + delta).clamp(0.60, 1.60);
                });
            }
            Some(Action::ToggleControlScheme) => {
                self.modify_touch_settings(|t| {
                    t.mode = match t.mode {
                        crate::ha_launcher::client::touch::Mode::Crosshair => {
                            crate::ha_launcher::client::touch::Mode::Tap
                        }
                        crate::ha_launcher::client::touch::Mode::Tap => {
                            crate::ha_launcher::client::touch::Mode::Dpad
                        }
                        crate::ha_launcher::client::touch::Mode::Dpad => {
                            crate::ha_launcher::client::touch::Mode::Crosshair
                        }
                    };
                });
            }
            Some(Action::ToggleSplitControls) => {
                self.modify_touch_settings(|t| t.toggle_split_touch());
            }
            Some(Action::ToggleSprintLatch) => {
                self.modify_touch_settings(|t| t.sprint_toggle = !t.sprint_toggle);
            }
            Some(Action::ToggleLeftHanded) => {
                self.modify_touch_settings(|t| t.left_handed = !t.left_handed);
            }
            Some(Action::ToggleInvertY) => {
                let mut next = false;
                self.modify_game_settings(|s| {
                    s.invert_y = !s.invert_y;
                    next = s.invert_y;
                });
                self.modify_touch_settings(|t| t.invert_y = next);
            }
            Some(Action::ToggleGyro) => {
                self.modify_touch_settings(|t| t.gyroscope = !t.gyroscope);
            }
            Some(Action::GyroSensDelta(delta)) => {
                self.modify_touch_settings(|t| {
                    t.gyro_sensitivity = (t.gyro_sensitivity + delta).clamp(0.10, 3.0);
                });
            }
            Some(Action::ToggleVirtualMouseEnabled) => {
                self.modify_touch_settings(|t| {
                    t.virtual_mouse_enabled = !t.virtual_mouse_enabled;
                });
            }
            Some(Action::PointerSizeDelta(delta)) => {
                self.modify_touch_settings(|t| {
                    t.virtual_mouse_pointer_scale =
                        (t.virtual_mouse_pointer_scale + delta).clamp(0.50, 2.00);
                });
            }
            Some(Action::CycleJoystickZone) => {
                self.modify_touch_settings(|t| {
                    t.joystick_style.move_area = t.joystick_style.move_area.next();
                });
            }
            Some(Action::ToggleTouchUiVibrate) => {
                self.modify_touch_settings(|t| t.ui_vibrate = !t.ui_vibrate);
            }
            Some(Action::ToggleControlHub) => {
                self.modify_touch_settings(|t| t.show_control_hub = !t.show_control_hub);
            }
            Some(Action::ToggleTouchVibrate) => {
                self.modify_touch_settings(|t| t.vibrate = !t.vibrate);
            }
            Some(Action::ToggleAutoJump) => {
                self.modify_game_settings(|s| s.auto_jump = !s.auto_jump);
            }
            Some(Action::ToggleInventoryControls) => {
                self.modify_touch_settings(|t| t.inventory_controls = !t.inventory_controls);
            }
            Some(Action::GameDisplay(option)) => self.open_chooser(chooser::Kind::Display(option)),
            Some(Action::ChooseDisplay(option, value)) => {
                self.modify_game_settings(|s| option.set(s, value));
                self.configure_screen();
                self.chooser = None;
            }
            Some(Action::DisplayMarginDelta(option, delta)) => {
                self.modify_game_settings(|s| option.set(s, option.value(s) + delta));
            }
            Some(Action::ToggleBundled(id)) => {
                self.toggle_bundled_mod(id)?;
            }
            Some(Action::GameFiles) => {
                self.catalog.status = if crate::ha_launcher::platform::open_documents(crate::ha_launcher::document_store::ROOT) {
                    "Game files opened. Worlds, mods, packs, shaders and reports are available here."
                } else { "Open system Files > Rimefell." }.into();
            }
            Some(Action::WorldFiles) => {
                let id = crate::ha_launcher::document_store::folder_id(
                    self.catalog.config.profile,
                    "worlds",
                );
                self.catalog.status = if crate::ha_launcher::platform::open_documents(&id) {
                    "In Android Files, select a complete world folder, then Copy to a folder you choose."
                } else { "Open system Files > Rimefell > Worlds. Copy complete world folders while the game is closed." }.into();
            }
            Some(Action::WorkerLimit) => self.open_chooser(chooser::Kind::WorkerLimit),
            Some(Action::ChooseWorkerLimit(limit)) => {
                self.catalog.config.worker_limit = limit.min(64);
                self.catalog.config.save(&self.home)?;
                self.chooser = None;
                self.catalog.status = "Chunk worker ceiling saved. Applies on the next Play; other engine threads are unchanged.".into();
            }
            Some(Action::GpuProfile) => {
                self.catalog.config.device.gpu_profile ^= true;
                self.catalog.status="Detailed GPU profiling records diagnostics and has overhead. Reports remain on this device.".into();
                self.catalog.config.save(&self.home)?;
            }

            Some(Action::ModSource(origin)) => {
                self.catalog.config.mod_source = origin;
                self.catalog.config.save(&self.home)?;
                self.catalog.offset = 0;
                self.catalog.browse(&self.home);
            }
            Some(Action::ShaderSource(origin)) => {
                self.catalog.config.shader_source = origin;
                self.catalog.config.save(&self.home)?;
                self.catalog.offset = 0;
                self.catalog.browse(&self.home);
            }
            Some(Action::OpenFolder(kind)) => {
                crate::ha_launcher::platform::hide();
                let folder = match kind {
                    crate::ha_launcher::client::content_files::Kind::Mods => "mods",
                    crate::ha_launcher::client::content_files::Kind::Packs => "packs",
                    crate::ha_launcher::client::content_files::Kind::Shaders => "shaders",
                };
                let id = crate::ha_launcher::document_store::folder_id(
                    self.catalog.config.profile,
                    folder,
                );
                self.catalog.status = if crate::ha_launcher::platform::open_documents(&id) {
                    "Opened in Files. Return here after copying files.".into()
                } else {
                    "Open the system Files app and choose Rimefell.".into()
                };
            }
            Some(Action::Import(kind)) => {
                crate::ha_launcher::platform::hide();
                let home = self.catalog.config.game_home(&self.home);
                if let Err(e) = crate::ha_launcher::documents::begin(kind, home) {
                    self.catalog.status = e;
                }
            }
            Some(Action::ToggleSection(i)) => {
                self.catalog.sections[i] = !self.catalog.sections[i];
                self.catalog.scroll = 0.0;
            }
            Some(Action::ToggleLocal(i)) => self.catalog.toggle_local(&self.home, i),
            Some(Action::DeleteLocal(i)) => {
                self.catalog.pending_delete = self.catalog.local.get(i).cloned();
                if let Some(item) = &self.catalog.pending_delete {
                    self.chooser = Some(super::chooser::Chooser::confirm_delete(item.file.clone()));
                }
            }
            Some(Action::ConfirmDeleteLocal) => {
                self.catalog.remove_local(&self.home);
                invalidate_shell_lists();
                self.chooser = None;
            }
            Some(Action::Repository) => {
                self.catalog.status = if crate::ha_launcher::platform::open_repository() {
                    "Repository opened in browser."
                } else {
                    "No browser available to open the repository."
                }
                .into();
            }
            Some(Action::Discord) => {
                self.catalog.status = if crate::ha_launcher::platform::open_discord() {
                    "Rimefell's Discord opened."
                } else {
                    "No app available to open Rimefell's Discord."
                }
                .into();
            }
            Some(Action::Account) => {
                self.catalog.editing = None;
                crate::ha_launcher::platform::hide();
                self.login.refresh_status();
                self.login.visible = true;
                self.login.offline = false;
                self.login.ely = false;
                if self.login.signed_in {
                    // Already signed in: open the selector, with the current
                    // Microsoft/Ely.by account called out, instead of asking
                    // the player to choose a provider again.
                    self.login.providers = false;
                    self.login.choosing = true;
                    self.login.account_offset = 0;
                } else {
                    self.login.providers = true;
                    self.login.choosing = false;
                }
            }
            Some(Action::AddAccount) => {
                self.login.choosing = false;
                self.login.providers = true;
                self.login.offline = false;
                self.login.ely = false;
                self.login.visible = true;
            }
            Some(Action::OfflineAccount | Action::MicrosoftAccount) => {
                self.login.providers = false;
                self.login.offline = matches!(action, Some(Action::OfflineAccount));
                self.login.ely = false;
                self.login.choosing = false;
                self.login.visible = true;
            }
            Some(Action::SavedAccounts) => {
                self.login.providers = false;
                self.login.refresh_status();
                self.login.choosing = true;
                self.login.ely = false;
            }
            Some(Action::SavedPage(next)) => {
                if next && self.login.account_offset + 3 < self.login.saved_accounts.len() {
                    self.login.account_offset += 3;
                } else if !next {
                    self.login.account_offset = self.login.account_offset.saturating_sub(3);
                }
            }
            Some(Action::SelectAccount(index)) => {
                let mut accounts = crate::ha_launcher::account::Accounts::load();
                if let Some(account) = self.login.saved_accounts.get(index)
                    && accounts.accounts.iter().any(|a| a.key() == account.key())
                {
                    accounts.selected = Some(account.key());
                    accounts.save()?;
                }
                self.login.refresh_status();
                self.refresh_wardrobe_account();
            }
            Some(Action::SelectOffline) => {
                self.catalog.config.save(&self.home)?;
                self.catalog.editing = None;
                crate::ha_launcher::platform::hide();
                self.login.hide();
                let mut accounts = crate::ha_launcher::account::Accounts::load();
                accounts.selected = None;
                accounts.save()?;
                self.login.choosing = false;
                self.login.refresh_status();
                self.refresh_wardrobe_account();
            }
            Some(Action::ElySignIn) => {
                self.login.providers = false;
                self.login.close();
                self.login.ely = true;
                self.login.visible = true;
            }
            Some(Action::SubmitEly) => {
                self.catalog.editing = None;
                crate::ha_launcher::platform::hide();
                if !self.login.pending() {
                    self.login.start_ely();
                }
            }
            Some(Action::CloseLogin) => {
                self.login.hide();
                crate::ha_launcher::platform::hide();
                self.catalog.editing = None;
                self.refresh_wardrobe_account();
            }
            Some(Action::DeviceSignIn) => {
                self.login
                    .start_device(&self.catalog.config.microsoft_client_id);
            }
            Some(Action::CopyLoginCode) => self.login.copy_code(),
            Some(Action::CancelLogin) => {
                self.login.close();
                self.login.visible = true;
            }
            Some(Action::ReviewApp) => self.login.review_app(),
            Some(Action::SignIn) => {
                self.login.start(&self.catalog.config.microsoft_client_id);
            }
            Some(Action::SignOut) => {
                self.login.sign_out();
                self.refresh_wardrobe_account();
            }
            Some(Action::LoginLink) => self.login.open_link(),
            Some(Action::Page(page)) => self.open_page(page),
            Some(Action::Rimefell(act)) => {
                use crate::ha_launcher::rimefell_ui::Act;
                match act {
                    Act::Rail(index) => self.shell_page(index),
                    // The banner's launch pill is the launcher's own Play.
                    Act::Launch => self.action(events)?,
                    Act::HelpTopic(topic) => {
                        crate::ha_launcher::rimefell_ui::set_help_topic(topic);
                    }
                    Act::CancelLaunch => {
                        // The tap is taken back before it reaches the game: nothing was started, so
                        // nothing is left running.
                        self.launching = false;
                        self.launch_pending_tick = false;
                        self.catalog.status = "Launch cancelled before the game started.".into();
                    }
                    // News opens the launcher's own news sheet, drawn over the shell.
                    Act::News(_) | Act::NewsAll => {
                        self.news = Some(News {
                            items: crate::ha_launcher::notices::all(
                                &crate::ha_launcher::client::logging::private_home(),
                                &crate::ha_launcher::platform::language(),
                            ),
                            scroll: 0.0,
                        });
                        self.pending_focus = Some(Action::Dismiss);
                    }
                    Act::ServersAll => {
                        self.shell_page(7);
                        crate::ha_launcher::rimefell_servers::refresh(true);
                        self.catalog.status = "Refreshing server counts…".into();
                    }
                    // The launcher cannot join a server by itself yet: say where to add it
                    // instead of pretending the tap worked.
                    Act::Connect(index) => {
                        // The launcher cannot join a server itself. What Connect can honestly do is
                        // put the address on the clipboard, so it can be pasted into Minecraft.
                        let rows = crate::ha_launcher::rimefell_servers::rows();
                        self.catalog.status = match rows.get(index) {
                            Some(row) => {
                                crate::ha_launcher::platform::clipboard_set(&row.ip);
                                format!("Copied {}. Paste it under Multiplayer in Minecraft.", row.ip)
                            }
                            None => "That server is no longer listed.".to_string(),
                        };
                    }
                    // Deliberate: signing out hands over to the real login sheet, which has
                    // fields, errors and account choices the shell does not draw.
                    Act::SignOut => {
                        self.login.sign_out();
                        self.refresh_wardrobe_account();
                    }
                    // A card opens its own page, not the Settings screen again: all six used to
                    // land on the same page, so every card read as the same card.
                    Act::SettingsCard(index) => {
                        crate::ha_launcher::rimefell_ui::set_settings_card(index + 1);
                    }
                    Act::SettingsBack => crate::ha_launcher::rimefell_ui::set_settings_card(0),
                    // A row runs the launcher's own control for that setting, so the card opens the
                    // real chooser or toggle instead of a second copy of it. The tag comes from the
                    // same table the row was drawn from.
                    Act::SettingsRow(card, row) => {
                        let entry = crate::ha_launcher::rimefell_ui::settings_rows(card).get(row).copied();
                        let action = match entry.map_or("", |row| row.2) {
                            "renderer" => Some(Action::Renderer),
                            "render_scale" => Some(Action::RenderScale),
                            "worker" => Some(Action::WorkerLimit),
                            "graphics_preset" => Some(Action::CycleGraphicsPreset),
                            "max_fps" => Some(Action::CycleMaxFps),
                            "vsync" => Some(Action::ToggleVsync),
                            "ui_scale" => Some(Action::UiScale),
                            "profile" => Some(Action::Profile),
                            "input_host" => Some(Action::InputHost),
                            "launcher_animations" => Some(Action::ToggleLauncherAnimations),
                            "open_directly" => Some(Action::ToggleOpenDirectly),
                            "control_profile" => Some(Action::ControlProfileChooser),
                            "control_editor" => Some(Action::OpenControlEditor),
                            "super_perf" => Some(Action::ToggleSuperPerf),
                            "battery_perf" => Some(Action::ToggleBatteryPerf),
                            "max_fps_mode" => Some(Action::ToggleMaxFpsMode),
                            "fast_chunk" => Some(Action::ToggleFastChunkUpload),
                            "leaves" => Some(Action::ToggleExperimentalLeaves),
                            "logs" => Some(Action::Logs),
                            "export_diagnostics" => Some(Action::ExportDiagnostics),
                            "reports_folder" => Some(Action::OpenReportsFolder),
                            "account" => Some(Action::Account),
                            "saved_accounts" => Some(Action::SavedAccounts),
                            "sign_out" => Some(Action::SignOut),
                            _ => None,
                        };
                        match action {
                            Some(action) => self.perform(Some(action), events)?,
                            // A row with no control says where the setting really lives rather
                            // than tapping into nothing.
                            None => {
                                let title = entry.map_or("That setting", |row| row.0);
                                self.catalog.status = format!(
                                    "{} is set in game, under Pause then Controls.",
                                    title
                                );
                            }
                        }
                    }
                    // The account tile at the foot of the rail opens the profile page.
                    Act::Avatar => self.shell_page(8),
                    // The update modal: installing hands over to the game's own updater, which is
                    // not wired here yet, so both buttons close it and say what happened.
                    Act::UpdateNow => {
                        crate::ha_launcher::rimefell_ui::set_update(None);
                        self.catalog.status =
                            "Installing an update is not wired yet; the launcher has no update check."
                                .to_string();
                    }
                    Act::UpdateLater => crate::ha_launcher::rimefell_ui::set_update(None),
                    // Tapping the home screen's search field gives it the keyboard: the launcher's
                    // editor owns the text, and the shell draws what it holds.
                    Act::SearchField => {
                        crate::ha_launcher::rimefell_ui::close_chip();
                        self.catalog.editing = Some("search");
                    }
                    Act::SearchClear => {
                        self.catalog.query.clear();
                        self.catalog.editing = None;
                    }
                    // A chip's head opens or closes its list.
                    Act::Chip(index) => crate::ha_launcher::rimefell_ui::toggle_chip(index),
                    // The page heading's action runs that page's own action. It ran Play from every
                    // page, so "Browse mods" and "Refresh" started the game instead.
                    Act::PageAction => match crate::ha_launcher::rimefell_ui::active() {
                        // Servers: read the counts again.
                        7 => {
                            crate::ha_launcher::rimefell_servers::refresh(true);
                            self.catalog.status = "Refreshing server counts…".into();
                        }
                        // Instances: a profile is an instance in this launcher - its own saves,
                        // mods and packs - so the heading opens the profile chooser, whose own
                        // Create profile row is the real create path.
                        2 => {
                            self.catalog.status =
                                "Create a profile to get a separate instance.".into();
                            self.open_chooser(chooser::Kind::Profile);
                        }
                        // Screenshots: the game's own folder, in the system's file manager.
                        6 => {
                            crate::ha_launcher::platform::hide();
                            let id = crate::ha_launcher::document_store::folder_id(
                                self.catalog.config.profile,
                                "screenshots",
                            );
                            self.catalog.status =
                                if crate::ha_launcher::platform::open_documents(&id) {
                                    "Opened the screenshots folder in Files.".into()
                                } else {
                                    "Open the system Files app and choose Rimefell, then screenshots."
                                        .to_string()
                                };
                        }
                        // Profile: the heading's Sign out.
                        8 => {
                            self.login.sign_out();
                            self.refresh_wardrobe_account();
                        }
                        // The rest have no destination in this build, and say so rather than
                        // starting the game or opening a page that is not theirs.
                        page => {
                            self.catalog.status = match page {
                                3 => "The mod catalogue is not on this screen yet. Install mods from the Installed page.".to_string(),
                                10 => "There is nothing on this page to reset yet.".to_string(),
                                _ => "This page's heading action is not wired yet.".to_string(),
                            };
                        }
                    },
                    // A row picked in a chip's list: the profile chip switches the profile, the
                    // other two have nothing to switch and only close.
                    Act::ChipPick(chip, row) => {
                        crate::ha_launcher::rimefell_ui::toggle_chip(chip);
                        if chip == 1 {
                            self.choose_profile(row as u32)?;
                        }
                    }
                    // A profile's Play pill starts that profile: it is chosen the way the launcher
                    // chooses one, and then Play runs it.
                    Act::ProfilePlay(index) => {
                        self.choose_profile(index as u32)?;
                        self.action(events)?;
                    }
                    Act::Row(index) => {
                        let active = crate::ha_launcher::rimefell_ui::active();
                        self.catalog.status = match active {
                            2 => "Opening an instance from here is not wired yet. The installed instances are under Installed.".to_string(),
                            3 => "Mods are managed under Installed; this page only lists what is installed.".to_string(),
                            8 => "Account actions are under Settings > Account.".to_string(),
                            _ => format!(
                                "{} row {} is not wired to the launcher yet.",
                                crate::ha_launcher::rimefell_ui::RAIL
                                    .get(active)
                                    .map_or("This", |item| item.name),
                                index + 1
                            ),
                        };
                    }
                    Act::Footer(index) => match index {
                        0 => {
                            self.news = Some(News {
                                items: crate::ha_launcher::notices::all(
                                    &crate::ha_launcher::client::logging::private_home(),
                                    &crate::ha_launcher::platform::language(),
                                ),
                                scroll: 0.0,
                            });
                            self.pending_focus = Some(Action::Dismiss);
                        }
                        1 => {
                            self.catalog.status = if crate::ha_launcher::platform::open_discord() {
                                "Rimefell's Discord opened.".into()
                            } else {
                                "No app available to open Rimefell's Discord.".into()
                            };
                        }
                        _ => {
                            self.catalog.status = if crate::ha_launcher::platform::open_repository() {
                                "Repository opened in browser.".into()
                            } else {
                                "No browser available to open the repository.".into()
                            };
                        }
                    },
                }
            }
            Some(Action::Play) => self.action(events)?,
            Some(Action::ChooseSetupDestination(directly)) => {
                self.setup_destination_open = false;
                self.catalog.config.open_directly = directly;
                self.catalog.config.onboarding =
                    crate::ha_launcher::catalog::OnboardingState::Chosen;
                self.action(events)?;
            }
            Some(Action::WardrobeKind(cape)) => {
                self.wardrobe.set_tab(cape);
                self.catalog.scroll = 0.0;
            }
            Some(Action::WardrobeSelect(index)) => self.wardrobe.select(index),
            Some(Action::WardrobeImport) => self.wardrobe.import(),
            Some(Action::WardrobeCloud) => self
                .wardrobe
                .cloud(&self.catalog.config.microsoft_client_id, None),
            Some(Action::WardrobeUpload) => self.wardrobe.cloud(
                &self.catalog.config.microsoft_client_id,
                Some(wardrobe::CloudAction::Upload),
            ),
            Some(Action::WardrobeActivateCape(index)) => self.wardrobe.cloud(
                &self.catalog.config.microsoft_client_id,
                Some(wardrobe::CloudAction::Cape(index)),
            ),
            Some(Action::WardrobeUseCloud) => self.wardrobe.use_cloud(),
            Some(Action::WardrobeModel) => self.wardrobe.model(),
            Some(Action::WardrobeRotate(direction)) => {
                self.wardrobe.camera.rotate(-direction as f32 * 25.0, 0.0);
                self.wardrobe.preview();
            }
            Some(Action::WardrobeZoom(inward)) => {
                self.wardrobe
                    .camera
                    .zoom(if inward { 1.15 } else { 1.0 / 1.15 });
                self.wardrobe.preview();
            }
            Some(Action::WardrobeHideCape) => self.wardrobe.hide_cape(),
            Some(Action::Search) => {
                crate::ha_launcher::platform::hide();
                self.catalog.offset = 0;
                self.catalog.search(&self.home);
            }
            Some(Action::FinishNameEdit) => {
                if self.catalog.editing == Some("name") {
                    self.refresh_wardrobe_account();
                }
                self.catalog.editing = None;
                crate::ha_launcher::platform::hide();
                self.catalog.config.touch_name_changed();
                self.catalog.config.save(&self.home)?;
            }
            Some(Action::Field(name)) => {
                if let Some(value) = self.login.field(name) {
                    self.catalog.editing = Some(name);
                    if name == "ely_password" || name == "ely_otp" {
                        crate::ha_launcher::platform::show_secret(value);
                    } else {
                        crate::ha_launcher::platform::show(value);
                    }
                    return Ok(());
                }
                if name == "render_scale" {
                    self.catalog.render_scale_text = self
                        .catalog
                        .config
                        .game_render_scale(&self.home)
                        .percent()
                        .to_string();
                    self.chooser = None;
                }
                self.catalog.editing = Some(name);
                let initial = match name {
                    "name" => &self.catalog.config.name,
                    "profile_name" => &self.catalog.config.custom_profile_name,
                    "profile_desc" => &self.catalog.config.custom_profile_desc,
                    "render_scale" => &self.catalog.render_scale_text,
                    "client_id" => &self.catalog.config.microsoft_client_id,
                    "theme_bg" => &self.catalog.config.theme.custom_bg_hex,
                    "theme_surface" => &self.catalog.config.theme.custom_surface_hex,
                    "theme_accent" => &self.catalog.config.theme.custom_accent_hex,
                    "theme_grad_start" => &self.catalog.config.theme.gradient_start_hex,
                    "theme_grad_mid" => &self.catalog.config.theme.gradient_mid_hex,
                    "theme_grad_end" => &self.catalog.config.theme.gradient_end_hex,
                    "installed_search" => &self.catalog.installed_query,
                    "fm_rename" | "fm_new_folder" => &self.catalog.fm_input_text,
                    _ => &self.catalog.query,
                };
                crate::ha_launcher::platform::show(initial);
            }
            Some(Action::Install(i)) => {
                self.catalog.install(&self.home, i);
                invalidate_shell_lists();
            }
            Some(Action::Next) => {
                self.catalog.offset += 12;
                self.catalog.search(&self.home);
            }
            Some(Action::Previous) => {
                self.catalog.offset = self.catalog.offset.saturating_sub(12);
                self.catalog.search(&self.home);
            }
            Some(Action::Profile) => self.open_chooser(chooser::Kind::Profile),
            Some(Action::Renderer) => self.open_chooser(chooser::Kind::Renderer),
            Some(Action::RenderScale) => self.open_chooser(chooser::Kind::RenderScale),
            Some(Action::ChooseRenderScale(scale)) => {
                self.catalog.config.set_game_render_scale(&self.home, scale);
                self.chooser = None;
            }
            Some(Action::InputHost) => self.open_chooser(chooser::Kind::InputHost),
            Some(Action::ChooseInputHost(mode)) => {
                self.catalog.config.input_host = mode;
                self.catalog.config.save(&self.home)?;
                self.chooser = None;
                crate::ha_launcher::configure_input_mode(mode);
            }
            Some(Action::ChooseRenderer(mode)) => {
                self.catalog.config.renderer = mode;
                self.catalog.config.save(&self.home)?;
                self.catalog.config.apply_renderer_to_game(&self.home);
                self.chooser = None;
            }
            Some(Action::ChooseProfile(profile)) => {
                std::fs::create_dir_all(if profile == 0 {
                    self.home.clone()
                } else {
                    self.home
                        .join("profiles")
                        .join(format!("profile-{profile}"))
                })?;
                self.catalog.config.profile = profile;
                self.catalog.config.save(&self.home)?;
                self.catalog.refresh(&self.home);
                crate::ha_launcher::display::migrate_preferences(&self.catalog.config, &self.home);
                self.configure_screen();
                self.chooser = None;
            }
            Some(Action::DeleteProfile(profile)) => {
                self.chooser = Some(super::chooser::Chooser::confirm_delete_profile(profile));
            }
            Some(Action::ConfirmDeleteProfile(profile)) => {
                // Profile 0 is the game folder itself: it has no Delete.
                if profile != 0 {
                    let dir = self
                        .home
                        .join("profiles")
                        .join(format!("profile-{profile}"));
                    if let Err(e) = std::fs::remove_dir_all(&dir)
                        && e.kind() != std::io::ErrorKind::NotFound
                    {
                        self.catalog.status =
                            format!("Profile {} was not deleted: {e}", profile + 1);
                    }
                    if self.catalog.config.profile == profile {
                        self.catalog.config.profile = 0;
                        self.catalog.config.save(&self.home)?;
                        self.catalog.refresh(&self.home);
                        self.configure_screen();
                    }
                }
                // The list the shell shows has one fewer profile now.
                invalidate_shell_lists();
                self.open_chooser(chooser::Kind::Profile);
            }
            Some(Action::OpenNotice) => {
                if let Some((_, address, _)) = self.notices.front().and_then(|n| n.link.clone())
                    && crate::ha_launcher::platform::open_url(&address)
                {
                    self.close_notice();
                }
            }
            Some(Action::Dismiss) if !self.notices.is_empty() && !self.exit_confirmation => {
                self.close_notice();
            }
            Some(Action::News) => {
                self.news = Some(News {
                    items: crate::ha_launcher::notices::all(
                        &crate::ha_launcher::client::logging::private_home(),
                        &crate::ha_launcher::platform::language(),
                    ),
                    scroll: 0.0,
                });
                self.pending_focus = Some(Action::Dismiss);
            }
            Some(Action::OpenNews(index)) => {
                if let Some((_, address, _)) = self
                    .news
                    .as_ref()
                    .and_then(|news| news.items.get(index)?.link.as_ref())
                {
                    crate::ha_launcher::platform::open_url(address);
                }
            }
            Some(Action::Dismiss) if self.news.is_some() && !self.exit_confirmation => {
                self.news = None;
            }
            Some(Action::Dismiss) => {
                self.setup_destination_open = false;
                self.exit_confirmation = false;
                self.chooser = None;
            }
            Some(Action::Logs) => {
                self.catalog.status = crate::ha_launcher::diagnostics::summary(&self.home);
                if let Ok(error) = std::fs::read_to_string(self.home.join("android-error.txt")) {
                    self.catalog.status = format!(
                        "Last handled error: {}. {}",
                        crate::ha_launcher::diagnostics::redact(&error),
                        self.catalog.status
                    );
                }
                self.diagnostics_modal_open = true;
            }
            Some(Action::CloseDiagnosticsSummary) => {
                self.diagnostics_modal_open = false;
            }
            Some(Action::OpenReportsFolder) => {
                self.diagnostics_modal_open = false;
                self.catalog.status = if crate::ha_launcher::platform::open_documents("reports") {
                    "Opened Reports folder in system Files.".into()
                } else {
                    "Reports are saved in Rimefell's diagnostics.".into()
                };
            }
            Some(Action::ToggleOpenDirectly) => {
                self.catalog.config.open_directly = !self.catalog.config.open_directly;
                // A first start that chose its destination and never finished the game's setup (`Chosen`)
                // still opened the game at every start: the switch is the player's choice now.
                if self.catalog.config.onboarding
                    == crate::ha_launcher::catalog::OnboardingState::Chosen
                {
                    self.catalog.config.onboarding =
                        crate::ha_launcher::catalog::OnboardingState::Complete;
                }
                self.catalog.config.save(&self.home)?;
                self.catalog.status = if self.catalog.config.open_directly {
                    format!(
                        "Rimefell now opens directly in profile {}. Press Launcher in the H menu or the pause menu to come back.",
                        self.catalog.config.profile + 1
                    )
                } else {
                    "Rimefell opens in the launcher.".into()
                };
            }
            Some(Action::ToggleLauncherAnimations) => {
                self.catalog.config.disable_launcher_animations =
                    !self.catalog.config.disable_launcher_animations;
                crate::ha_launcher::client::ui_theme::motion::set_launcher_animations_disabled(
                    self.catalog.config.disable_launcher_animations,
                );
                self.catalog.config.save(&self.home)?;
                self.catalog.status = if self.catalog.config.disable_launcher_animations {
                    "Launcher animations disabled (instant page & modal transitions)."
                } else {
                    "Launcher animations enabled."
                }
                .into();
            }
            Some(Action::ToggleGameAnimations) => {
                let next = !self.catalog.config.disable_game_animations;
                self.catalog.config.disable_game_animations = next;
                crate::ha_launcher::client::ui_theme::motion::set_game_animations_disabled(next);
                self.catalog.config.save(&self.home)?;
                self.catalog.config.apply_experimental_to_game(&self.home);
                self.modify_touch_settings(|t| t.disable_game_animations = next);
                self.catalog.status = if next {
                    "In-game animations disabled (static textures, instant FOV/menus, no view bobbing)."
                } else {
                    "In-game animations enabled."
                }
                .into();
            }
            Some(Action::ExportDiagnostics) if self.diagnostic_export.is_none() => {
                let home = self.home.clone();
                let (sender, receiver) = mpsc::channel();
                self.diagnostic_export = Some(receiver);
                self.catalog.status =
                    "Preparing local diagnostic ZIP. No upload; review before sharing.".into();
                std::thread::spawn(move || {
                    let result = crate::ha_launcher::diagnostics::export(&home).map(|p| {
                        p.file_name()
                            .unwrap_or_default()
                            .to_string_lossy()
                            .into_owned()
                    });
                    let _ = sender.send(result);
                });
            }
            Some(Action::ExportDiagnostics) => {}
            Some(Action::RecordPerformance) => {
                self.catalog.config.record_performance = !self.catalog.config.record_performance;
                if !self.catalog.config.record_performance {
                    crate::ha_launcher::performance::stop();
                }
                self.catalog.config.save(&self.home)?;
                self.catalog.status = if self.catalog.config.record_performance {
                    "Recording starts on Play. Detailed timings add overhead. Return here to save the report."
                } else { "Performance recording off." }.into();
            }
            Some(Action::ExportPerformance) => {
                self.catalog.status = match crate::ha_launcher::performance::export(&self.home) {
                    Ok(()) => "Reports opened in Files. Copy or share a report from there.".into(),
                    Err(e) => e,
                };
            }
            Some(Action::SelectThemePreset(preset)) => {
                self.catalog.config.theme.apply_preset(preset);
                crate::ha_launcher::client::ui_theme::set_active_theme(
                    self.catalog.config.theme.resolve(),
                );
                self.anim.trigger_theme_pulse();
                self.catalog.config.save(&self.home)?;
                self.catalog.status = format!("Applied '{}' theme.", preset.label());
            }
            Some(Action::SetThemeAppearance(appearance)) => {
                self.catalog.config.theme.appearance = appearance;
                if self.catalog.config.theme.preset
                    == crate::ha_launcher::client::ui_theme::ThemePreset::DaylightFrost
                    && appearance == crate::ha_launcher::client::ui_theme::ThemeAppearance::Dark
                {
                    self.catalog.config.theme.preset =
                        crate::ha_launcher::client::ui_theme::ThemePreset::ObsidianViolet;
                }
                crate::ha_launcher::client::ui_theme::set_active_theme(
                    self.catalog.config.theme.resolve(),
                );
                self.anim.trigger_theme_pulse();
                self.catalog.config.save(&self.home)?;
                self.catalog.status = format!("Switched to {}.", appearance.label());
            }
            Some(Action::SetThemeBackgroundMode(mode)) => {
                self.catalog.config.theme.background_mode = mode;
                crate::ha_launcher::client::ui_theme::set_active_theme(
                    self.catalog.config.theme.resolve(),
                );
                self.anim.trigger_theme_pulse();
                self.catalog.config.save(&self.home)?;
                self.catalog.status = format!("Background style set to {}.", mode.label());
            }
            Some(Action::SetGradientDirection(dir)) => {
                self.catalog.config.theme.gradient_direction = dir;
                self.catalog.config.theme.background_mode =
                    crate::ha_launcher::client::ui_theme::BackgroundMode::Gradient;
                crate::ha_launcher::client::ui_theme::set_active_theme(
                    self.catalog.config.theme.resolve(),
                );
                self.anim.trigger_theme_pulse();
                self.catalog.config.save(&self.home)?;
                self.catalog.status = format!("Gradient direction set to {}.", dir.label());
            }
            Some(Action::ToggleGradientThreeStops) => {
                self.catalog.config.theme.use_three_stops =
                    !self.catalog.config.theme.use_three_stops;
                self.catalog.config.theme.background_mode =
                    crate::ha_launcher::client::ui_theme::BackgroundMode::Gradient;
                crate::ha_launcher::client::ui_theme::set_active_theme(
                    self.catalog.config.theme.resolve(),
                );
                self.anim.trigger_theme_pulse();
                self.catalog.config.save(&self.home)?;
            }
            Some(Action::StepGradientMidPos(dir)) => {
                let cur = self.catalog.config.theme.gradient_mid_pos;
                let next = if dir >= 0 {
                    if cur < 0.35 {
                        0.50
                    } else if cur < 0.65 {
                        0.75
                    } else {
                        0.25
                    }
                } else if cur > 0.65 {
                    0.50
                } else {
                    0.25
                };
                self.catalog.config.theme.gradient_mid_pos = next;
                self.catalog.config.theme.background_mode =
                    crate::ha_launcher::client::ui_theme::BackgroundMode::Gradient;
                crate::ha_launcher::client::ui_theme::set_active_theme(
                    self.catalog.config.theme.resolve(),
                );
                self.anim.trigger_theme_pulse();
                self.catalog.config.save(&self.home)?;
            }
            Some(Action::SelectAccentSwatch(rgb)) => {
                self.catalog.config.theme.custom_accent_hex =
                    crate::ha_launcher::client::ui_theme::format_hex_color(rgb);
                self.catalog.config.theme.preset =
                    crate::ha_launcher::client::ui_theme::ThemePreset::Custom;
                crate::ha_launcher::client::ui_theme::set_active_theme(
                    self.catalog.config.theme.resolve(),
                );
                self.anim.trigger_theme_pulse();
                self.catalog.config.save(&self.home)?;
            }
            Some(Action::SelectBgSwatch(rgb)) => {
                self.catalog.config.theme.custom_bg_hex =
                    crate::ha_launcher::client::ui_theme::format_hex_color(rgb);
                self.catalog.config.theme.preset =
                    crate::ha_launcher::client::ui_theme::ThemePreset::Custom;
                self.catalog.config.theme.background_mode =
                    crate::ha_launcher::client::ui_theme::BackgroundMode::Solid;
                crate::ha_launcher::client::ui_theme::set_active_theme(
                    self.catalog.config.theme.resolve(),
                );
                self.anim.trigger_theme_pulse();
                self.catalog.config.save(&self.home)?;
            }
            Some(Action::SelectGradStartSwatch(rgb)) => {
                self.catalog.config.theme.gradient_start_hex =
                    crate::ha_launcher::client::ui_theme::format_hex_color(rgb);
                self.catalog.config.theme.preset =
                    crate::ha_launcher::client::ui_theme::ThemePreset::Custom;
                self.catalog.config.theme.background_mode =
                    crate::ha_launcher::client::ui_theme::BackgroundMode::Gradient;
                crate::ha_launcher::client::ui_theme::set_active_theme(
                    self.catalog.config.theme.resolve(),
                );
                self.anim.trigger_theme_pulse();
                self.catalog.config.save(&self.home)?;
            }
            Some(Action::SelectGradEndSwatch(rgb)) => {
                self.catalog.config.theme.gradient_end_hex =
                    crate::ha_launcher::client::ui_theme::format_hex_color(rgb);
                self.catalog.config.theme.preset =
                    crate::ha_launcher::client::ui_theme::ThemePreset::Custom;
                self.catalog.config.theme.background_mode =
                    crate::ha_launcher::client::ui_theme::BackgroundMode::Gradient;
                crate::ha_launcher::client::ui_theme::set_active_theme(
                    self.catalog.config.theme.resolve(),
                );
                self.anim.trigger_theme_pulse();
                self.catalog.config.save(&self.home)?;
            }
            Some(Action::ResetTheme) => {
                self.catalog.config.theme =
                    crate::ha_launcher::client::ui_theme::LauncherThemeConfig::default();
                crate::ha_launcher::client::ui_theme::set_active_theme(
                    self.catalog.config.theme.resolve(),
                );
                self.anim.trigger_theme_pulse();
                self.catalog.config.save(&self.home)?;
                self.catalog.status = "Theme reset to Sunrise default (Obsidian Violet).".into();
            }
            Some(Action::SkipIntro) => {
                self.anim.intro_done = true;
            }
            Some(Action::SetInstalledSubTab(tab)) => {
                self.catalog.installed_sub_tab = tab;
                self.catalog.editing = None;
                crate::ha_launcher::platform::hide();
                self.catalog.scroll = 0.0;
                if tab == crate::ha_launcher::catalog::InstalledSubTab::FileManager {
                    self.catalog.refresh_fm(&self.home);
                }
                self.anim.trigger_page_transition();
            }
            Some(Action::SetInstalledFilter(filter)) => {
                self.catalog.installed_filter = filter;
                self.catalog.scroll = 0.0;
            }
            Some(Action::CycleInstalledSort) => {
                self.catalog.installed_sort = self.catalog.installed_sort.next();
                self.catalog.sort_local_items();
                self.catalog.scroll = 0.0;
            }
            Some(Action::ExportLocal(idx)) => {
                if let Some(item) = self.catalog.local.get(idx).cloned() {
                    let game_home = self.catalog.config.game_home(&self.home);
                    let direct = game_home.join(&item.file);
                    let path = if direct.exists() {
                        direct
                    } else {
                        game_home.join(item.kind.folder()).join(&item.file)
                    };
                    self.catalog.status = match crate::ha_launcher::documents::export_file(
                        &self.home,
                        self.catalog.config.profile,
                        &path,
                    ) {
                        Ok(msg) => msg,
                        Err(e) => e,
                    };
                }
            }
            Some(Action::FmNavigateRoot(rel)) => {
                self.catalog.fm_navigate(&self.home, (*rel).to_owned());
            }
            Some(Action::FmBreadcrumb(depth)) => {
                if depth == 0 {
                    self.catalog.fm_navigate(&self.home, String::new());
                } else {
                    let target = self
                        .catalog
                        .fm_current_dir
                        .split('/')
                        .filter(|s| !s.is_empty())
                        .take(depth)
                        .collect::<Vec<_>>()
                        .join("/");
                    self.catalog.fm_navigate(&self.home, target);
                }
            }
            Some(Action::FmBack) => {
                let _ = self.catalog.fm_back(&self.home);
            }
            Some(Action::FmForward) => {
                let _ = self.catalog.fm_forward(&self.home);
            }
            Some(Action::FmUp) => {
                self.catalog.fm_up(&self.home);
            }
            Some(Action::FmOpenEntry(idx)) => {
                if let Some(entry) = self.catalog.fm_entries.get(idx).cloned() {
                    if entry.is_dir {
                        self.catalog.fm_navigate(&self.home, entry.rel_path);
                    } else {
                        let game_home = self.catalog.config.game_home(&self.home);
                        match crate::ha_launcher::document_store::fm_details(
                            &self.home,
                            &game_home,
                            &entry.rel_path,
                        ) {
                            Ok(details) => {
                                self.catalog.fm_modal =
                                    Some(crate::ha_launcher::catalog::FmModal::Details(details));
                            }
                            Err(e) => self.catalog.status = e,
                        }
                    }
                }
            }
            Some(Action::FmToggleSelect(idx)) => {
                if let Some(entry) = self.catalog.fm_entries.get(idx) {
                    let rel = entry.rel_path.clone();
                    if !self.catalog.fm_selected.remove(&rel) {
                        self.catalog.fm_selected.insert(rel);
                    }
                }
            }
            Some(Action::FmSelectAll) => {
                for entry in &self.catalog.fm_entries {
                    self.catalog.fm_selected.insert(entry.rel_path.clone());
                }
            }
            Some(Action::FmClearSelection) => {
                self.catalog.fm_selected.clear();
            }
            Some(Action::FmCopy) => {
                self.catalog.fm_copy_or_cut(&self.home, false);
            }
            Some(Action::FmCut) => {
                self.catalog.fm_copy_or_cut(&self.home, true);
            }
            Some(Action::FmPaste) => {
                self.catalog.fm_paste_here(&self.home);
            }
            Some(Action::FmImportHere) => {
                let game_home = self.catalog.config.game_home(&self.home);
                match crate::ha_launcher::document_store::resolve_fm_path(
                    &self.home,
                    &game_home,
                    &self.catalog.fm_current_dir,
                ) {
                    Ok(target_dir) => {
                        if let Err(e) = crate::ha_launcher::documents::begin_into_dir(target_dir) {
                            self.catalog.status = e;
                        }
                    }
                    Err(e) => self.catalog.status = e,
                }
            }
            Some(Action::FmOpenNewFolder) => {
                self.catalog.fm_input_text = "New Folder".into();
                self.catalog.fm_modal = Some(crate::ha_launcher::catalog::FmModal::NewFolder);
                self.catalog.editing = Some("fm_new_folder");
                crate::ha_launcher::platform::show(&self.catalog.fm_input_text);
            }
            Some(Action::FmSubmitNewFolder) => {
                self.catalog.fm_submit_new_folder(&self.home);
            }
            Some(Action::FmOpenRename(idx)) => {
                if let Some(entry) = self.catalog.fm_entries.get(idx).cloned() {
                    if crate::ha_launcher::document_store::is_protected_root_folder(&entry.rel_path)
                    {
                        self.catalog.status =
                            "Built-in profile root folders cannot be renamed.".into();
                    } else {
                        self.catalog.fm_input_text = entry.name;
                        self.catalog.fm_modal =
                            Some(crate::ha_launcher::catalog::FmModal::Rename {
                                target_rel: entry.rel_path,
                            });
                        self.catalog.editing = Some("fm_rename");
                        crate::ha_launcher::platform::show(&self.catalog.fm_input_text);
                    }
                }
            }
            Some(Action::FmOpenRenameSelected) => {
                if let Some(rel) = self.catalog.fm_selected.iter().next().cloned() {
                    if crate::ha_launcher::document_store::is_protected_root_folder(&rel) {
                        self.catalog.status =
                            "Built-in profile root folders cannot be renamed.".into();
                    } else {
                        let cur_name = rel.rsplit_once('/').map_or(rel.as_str(), |(_, n)| n);
                        self.catalog.fm_input_text = cur_name.to_owned();
                        self.catalog.fm_modal =
                            Some(crate::ha_launcher::catalog::FmModal::Rename { target_rel: rel });
                        self.catalog.editing = Some("fm_rename");
                        crate::ha_launcher::platform::show(&self.catalog.fm_input_text);
                    }
                } else {
                    self.catalog.status = "Select a single file or folder to rename.".into();
                }
            }
            Some(Action::FmSubmitRename) => {
                self.catalog.fm_submit_rename(&self.home);
            }
            Some(Action::FmRequestDeleteSingle(idx)) => {
                if let Some(entry) = self.catalog.fm_entries.get(idx).cloned() {
                    if crate::ha_launcher::document_store::is_protected_root_folder(&entry.rel_path)
                    {
                        self.catalog.status =
                            "Built-in profile root folders cannot be deleted.".into();
                    } else {
                        self.catalog.fm_modal =
                            Some(crate::ha_launcher::catalog::FmModal::ConfirmDelete {
                                paths: vec![entry.rel_path],
                            });
                    }
                }
            }
            Some(Action::FmRequestDeleteSelected) => {
                if self.catalog.fm_selected.is_empty() {
                    self.catalog.status = "Select one or more items to delete.".into();
                } else {
                    let paths: Vec<String> = self
                        .catalog
                        .fm_selected
                        .iter()
                        .filter(|p| {
                            !crate::ha_launcher::document_store::is_protected_root_folder(p)
                        })
                        .cloned()
                        .collect();
                    if paths.is_empty() {
                        self.catalog.status =
                            "Built-in profile root folders cannot be deleted.".into();
                    } else {
                        self.catalog.fm_modal =
                            Some(crate::ha_launcher::catalog::FmModal::ConfirmDelete { paths });
                    }
                }
            }
            Some(Action::FmConfirmDelete) => {
                self.catalog.fm_confirm_delete(&self.home);
            }
            Some(Action::FmOpenDetails(idx)) => {
                if let Some(entry) = self.catalog.fm_entries.get(idx).cloned() {
                    let game_home = self.catalog.config.game_home(&self.home);
                    match crate::ha_launcher::document_store::fm_details(
                        &self.home,
                        &game_home,
                        &entry.rel_path,
                    ) {
                        Ok(details) => {
                            self.catalog.fm_modal =
                                Some(crate::ha_launcher::catalog::FmModal::Details(details));
                        }
                        Err(e) => self.catalog.status = e,
                    }
                }
            }
            Some(Action::FmExportSingle(idx)) => {
                if let Some(entry) = self.catalog.fm_entries.get(idx).cloned() {
                    let game_home = self.catalog.config.game_home(&self.home);
                    match crate::ha_launcher::document_store::resolve_fm_path(
                        &self.home,
                        &game_home,
                        &entry.rel_path,
                    ) {
                        Ok(path) => {
                            self.catalog.status = match crate::ha_launcher::documents::export_file(
                                &self.home,
                                self.catalog.config.profile,
                                &path,
                            ) {
                                Ok(msg) => msg,
                                Err(e) => e,
                            };
                        }
                        Err(e) => self.catalog.status = e,
                    }
                }
            }
            Some(Action::FmExportSelected) => {
                if let Some(rel) = self.catalog.fm_selected.iter().next().cloned() {
                    let game_home = self.catalog.config.game_home(&self.home);
                    match crate::ha_launcher::document_store::resolve_fm_path(
                        &self.home, &game_home, &rel,
                    ) {
                        Ok(path) => {
                            self.catalog.status = match crate::ha_launcher::documents::export_file(
                                &self.home,
                                self.catalog.config.profile,
                                &path,
                            ) {
                                Ok(msg) => msg,
                                Err(e) => e,
                            };
                        }
                        Err(e) => self.catalog.status = e,
                    }
                } else {
                    self.catalog.status = "Select a file to export.".into();
                }
            }
            Some(Action::FmCloseModal) => {
                self.catalog.fm_modal = None;
                self.catalog.editing = None;
                crate::ha_launcher::platform::hide();
            }
            None => {}
        }
        Ok(())
    }

    fn toggle_bundled_mod(&mut self, id: &'static str) -> Result<()> {
        let game = self.catalog.config.game_home(&self.home);
        let mut list = crate::ha_launcher::client::mod_list::ModList::load(&game);
        let enabled = list.enabled.contains(id) && !list.disabled.contains(id);
        if enabled {
            list.enabled.remove(id);
            list.disabled.insert(id.into());
        } else {
            list.disabled.remove(id);
            list.enabled.insert(id.into());
        }
        std::fs::create_dir_all(&game)?;
        std::fs::write(
            game.join(crate::ha_launcher::client::mod_list::FILE),
            list.serialize(),
        )?;
        self.catalog.refresh(&self.home);
        self.catalog.status = format!(
            "Bundled {id} {}. Applies on Play; settings are in Options > Mods.",
            if enabled {
                "disabled"
            } else {
                "installed & enabled"
            }
        );
        Ok(())
    }

    fn modify_game_settings(
        &mut self,
        f: impl FnOnce(&mut crate::ha_launcher::client::settings::Settings),
    ) {
        self.catalog.config.update_game_settings(&self.home, f);
    }

    fn modify_touch_settings(
        &mut self,
        f: impl FnOnce(&mut crate::ha_launcher::client::touch::Settings),
    ) {
        let game_home = self.catalog.config.game_home(&self.home);
        let _ = std::fs::create_dir_all(&game_home);
        let mut t = crate::ha_launcher::client::touch::Settings::load_from(
            &game_home.join("sunrise-touch.json"),
        );
        f(&mut t);
        if !t.is_default_preset() {
            let _ = t.save_replace_preset(&game_home);
        } else {
            let _ = t.save_to(&game_home.join("sunrise-touch.json"));
        }
    }

    fn apply_slider_fraction(&mut self, action: Action, frac: f32) {
        let t = frac.clamp(0.0, 1.0);
        match action {
            Action::RenderScaleDelta(_) => {
                self.modify_game_settings(|s| {
                    s.sunrise.resolution_scale = 25 + (t * 35.0).round() as u32 * 5
                });
            }
            Action::DisplayMarginDelta(option, _) => {
                self.modify_game_settings(|s| {
                    option.set(s, (t * option.max() as f32).round() as i32)
                });
            }
            Action::RenderDistDelta(_) => {
                let rd = (2.0 + t * 30.0).round() as i32;
                self.modify_game_settings(|s| s.render_distance = rd.clamp(2, 32));
            }
            Action::SimDistDelta(_) => {
                let sd = (5.0 + t * 27.0).round() as i32;
                self.modify_game_settings(|s| s.simulation_distance = sd.clamp(5, 32));
            }
            Action::FovDelta(_) => {
                let fov = (30.0 + t * 80.0).round();
                self.modify_game_settings(|s| s.fov = fov.clamp(30.0, 110.0));
            }
            Action::TouchSensDelta(_) => {
                let v = ((0.10 + t * 2.90) * 100.0).round() / 100.0;
                self.modify_touch_settings(|ts| ts.sensitivity = v.clamp(0.10, 3.0));
            }
            Action::MouseSensDelta(_) => {
                let v = ((0.05 + t * 0.95) * 100.0).round() / 100.0;
                self.modify_game_settings(|s| s.sensitivity = f64::from(v.clamp(0.05, 1.0)));
            }
            Action::ButtonScaleDelta(_) => {
                let v = ((0.60 + t * 1.00) * 100.0).round() / 100.0;
                self.modify_touch_settings(|ts| ts.button_scale = v.clamp(0.60, 1.60));
            }
            Action::PointerSizeDelta(_) => {
                let v = ((0.50 + t * 1.50) * 100.0).round() / 100.0;
                self.modify_touch_settings(|ts| {
                    ts.virtual_mouse_pointer_scale = v.clamp(0.50, 2.0)
                });
            }
            Action::GyroSensDelta(_) => {
                let v = ((0.10 + t * 2.90) * 100.0).round() / 100.0;
                self.modify_touch_settings(|ts| ts.gyro_sensitivity = v.clamp(0.10, 3.0));
            }
            _ => {}
        }
    }

    pub(super) fn ui_density(&self) -> f32 {
        let (Some(r), Some(gui)) = (&self.renderer, &self.gui) else {
            return 1.0;
        };
        let mut batch = HudBatch::scratch([r.config.width, r.config.height]);
        Ui::mobile(&gui.atlas, &mut batch, (0.0, 0.0)).density
    }

    pub(super) fn touch_event(&mut self, events: &ActiveEventLoop, t: Touch) -> Result<()> {
        if self.catalog.page == Page::Skins
            && !self.login.visible
            && self.wardrobe.gesture(&t, self.ui_density())
        {
            if let Some(window) = &self.window {
                window.request_redraw();
            }
            return Ok(());
        }
        self.focus = None;
        self.pending_focus = None;
        if let Some(window) = &self.window {
            window.request_redraw();
        }
        self.cursor = (t.location.x, t.location.y);

        // Route all touches in the MCPE + GoyControl Editor through touch_hud_editor
        // and persist changes directly to the active profile's game_home.
        if self.control_editor.is_some() {
            let (rw, rh) = self.renderer.as_ref().map_or((1920, 1080), |r| {
                (r.config.width.max(1), r.config.height.max(1))
            });
            let game_home = self.catalog.config.game_home(&self.home);
            let prev_cwd = std::env::current_dir().ok();
            let _ = std::env::set_current_dir(&game_home);
            if let (Some(tc), Some(gui)) = (&mut self.control_editor, &self.gui) {
                tc.viewport(rw, rh);
                let mut b = HudBatch::scratch([rw, rh]);
                let norm = [
                    (t.location.x as f32 / rw as f32).clamp(0.0, 1.0),
                    (t.location.y as f32 / rh as f32).clamp(0.0, 1.0),
                ];
                let ended = matches!(t.phase, TouchPhase::Ended | TouchPhase::Cancelled);
                let closed = crate::ha_launcher::client::touch_ui::touch_hud_editor(
                    tc,
                    &mut b,
                    &gui.atlas,
                    t.id,
                    norm,
                    t.phase == TouchPhase::Started,
                    ended,
                );
                if let Some(ed) = &mut tc.editor
                    && std::mem::take(&mut ed.keyboard_request)
                {
                    let text = if ed.editing_save_desc {
                        ed.save_desc_input.clone()
                    } else {
                        ed.save_name_input.clone()
                    };
                    crate::ha_launcher::platform::show(&text);
                }
                if ended || closed {
                    let _ = tc.settings.save_to(&game_home.join("sunrise-touch.json"));
                }
                if closed || tc.editor.is_none() {
                    self.catalog.status = format!(
                        "Saved {} preset '{}' (controls/{}/{}.json).",
                        tc.settings.control_style.label(),
                        tc.settings.preset_name,
                        tc.settings.control_style.storage_subdir(),
                        tc.settings.preset_id
                    );
                    self.control_editor = None;
                }
            }
            if let Some(prev) = prev_cwd {
                let _ = std::env::set_current_dir(prev);
            }
            return Ok(());
        }

        let density = self.ui_density();
        let px = t.location.x as f32 / density;
        let py = t.location.y as f32 / density;
        match t.phase {
            TouchPhase::Started => {
                let hit_slider = SLIDER_TRACK_TARGETS.with(|list| {
                    list.borrow()
                        .iter()
                        .rev()
                        .find(|([x, y, w, h], _, _, _)| {
                            (*x..*x + *w).contains(&px) && (*y..*y + *h).contains(&py)
                        })
                        .map(|(_, action, bar_x, bar_w)| (*action, *bar_x, *bar_w))
                });
                if let Some((action, bar_x, bar_w)) = hit_slider {
                    ACTIVE_SLIDER_DRAG.with(|c| c.set(Some((action, bar_x, bar_w))));
                    self.drag = None;
                    let frac = ((px - bar_x) / bar_w.max(1.0)).clamp(0.0, 1.0);
                    self.apply_slider_fraction(action, frac);
                } else {
                    ACTIVE_SLIDER_DRAG.with(|c| c.set(None));
                    self.drag = Some(super::gesture::Drag::new(t.location.x, t.location.y));
                    // A press shows on touch-down, not on release: the shell draws the held control's
                    // pressed plate and outline from this, and the frame is asked for at once.
                    let held = self
                        .targets
                        .iter()
                        .rev()
                        .find(|([x, y, w, h], _)| {
                            (*x..*x + *w).contains(&px) && (*y..*y + *h).contains(&py)
                        })
                        .map(|(_, action)| *action);
                    if let Some(Action::Rimefell(act)) = held {
                        crate::ha_launcher::rimefell_ui::set_pressed(Some(act));
                        if let Some(window) = &self.window {
                            window.request_redraw();
                        }
                    }
                }
            }
            TouchPhase::Moved => {
                if let Some((action, bar_x, bar_w)) = ACTIVE_SLIDER_DRAG.with(|c| c.get()) {
                    let frac = ((px - bar_x) / bar_w.max(1.0)).clamp(0.0, 1.0);
                    self.apply_slider_fraction(action, frac);
                } else {
                    let density_f64 = density as f64;
                    if let Some(drag) = &mut self.drag {
                        let delta = drag.update(t.location.x, t.location.y, density_f64);
                        if drag.moved {
                            crate::ha_launcher::rimefell_ui::set_pressed(None);
                            if let Some(news) = &mut self.news {
                                news.scroll = (news.scroll + delta).max(0.0);
                            } else if let Some(chooser) = &mut self.chooser {
                                chooser.scroll = (chooser.scroll + delta).max(0.0);
                            } else if let Some(modal) = &mut self.catalog.project_modal {
                                modal.scroll = (modal.scroll + delta).max(0.0);
                            } else if self
                                .list_view
                                .is_some_and(|view| drag.origin_y() / density_f64 >= view[0] as f64)
                            {
                                self.catalog.scroll = (self.catalog.scroll + delta).max(0.0);
                            } else {
                                // The Rimefell shell draws its own lists and keeps its own offsets,
                                // one per page, so a drag over a page moves that page's list only.
                                crate::ha_launcher::rimefell_ui::scroll_by(
                                    crate::ha_launcher::rimefell_ui::active(),
                                    delta,
                                );
                            }
                        }
                    }
                }
            }
            TouchPhase::Ended => {
                crate::ha_launcher::rimefell_ui::set_pressed(None);
                if ACTIVE_SLIDER_DRAG.with(|c| c.take()).is_some() {
                    self.drag = None;
                } else if self.drag.take().is_some_and(|drag| !drag.moved) {
                    self.activate(events)?;
                }
            }
            TouchPhase::Cancelled => {
                crate::ha_launcher::rimefell_ui::set_pressed(None);
                ACTIVE_SLIDER_DRAG.with(|c| c.set(None));
                self.drag = None;
            }
        }
        Ok(())
    }
    pub(super) fn type_key(&mut self, key: KeyEvent) {
        if key.physical_key == PhysicalKey::Code(KeyCode::Escape)
            || key.logical_key
                == winit::keyboard::Key::Named(winit::keyboard::NamedKey::BrowserBack)
        {
            if !key.repeat {
                self.request_back();
            }
            return;
        }
        let editor_typing = self
            .control_editor
            .as_ref()
            .and_then(|tc| tc.editor.as_ref())
            .is_some_and(|ed| ed.save_dialog_open);
        if self.catalog.editing.is_none() && !editor_typing {
            return;
        }
        let out = match key.physical_key {
            PhysicalKey::Code(KeyCode::Backspace) => Some(Output::Backspace),
            PhysicalKey::Code(KeyCode::Enter) => {
                crate::ha_launcher::platform::hide();
                Some(Output::Enter)
            }
            _ => key.text.map(|s| Output::Text(s.into())),
        };
        if let Some(out) = out {
            self.edit_text(out);
        }
    }
}

fn format_downloads(n: u64) -> String {
    if n >= 1_000_000 {
        format!("{:.1}M", n as f64 / 1_000_000.0)
    } else if n >= 1_000 {
        format!("{:.1}K", n as f64 / 1_000.0)
    } else {
        n.to_string()
    }
}

fn capitalize(s: &str) -> String {
    let mut chars = s.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
        None => String::new(),
    }
}

/// News, open over the launcher: the messages and how far down they are.
pub(super) struct News {
    pub items: Vec<crate::ha_launcher::notices::Notice>,
    pub scroll: f32,
}

fn wrap_text_lines(ui: &Ui, face: Face, size: f32, text: &str, max_w: f32) -> Vec<String> {
    let mut lines = Vec::new();
    for raw_line in text.lines() {
        let trimmed = raw_line.trim();
        if trimmed.is_empty() {
            if lines.last().is_some_and(|l: &String| !l.is_empty()) {
                lines.push(String::new());
            }
            continue;
        }
        let mut current = String::new();
        for word in trimmed.split_whitespace() {
            let candidate = if current.is_empty() {
                word.to_owned()
            } else {
                format!("{current} {word}")
            };
            if ui.measure(face, size, &candidate) <= max_w || current.is_empty() {
                current = candidate;
            } else {
                lines.push(current);
                current = word.to_owned();
            }
            if lines.len() >= 16 {
                break;
            }
        }
        if !current.is_empty() && lines.len() < 16 {
            lines.push(current);
        }
        if lines.len() >= 16 {
            break;
        }
    }
    if lines.is_empty() {
        lines.push("No additional description available.".into());
    }
    lines
}


/// The client page behind each rail item, in `rimefell_ui::RAIL`'s order. `None` is a page the
/// shell draws itself: those have no client page to open, so a tap only moves the shell.
const RIMEFELL_RAIL_PAGES: [Option<crate::ha_launcher::catalog::Page>; 12] = [
    Some(crate::ha_launcher::catalog::Page::Play), // Home
    None,                                          // News
    Some(crate::ha_launcher::catalog::Page::Installed), // Instances
    Some(crate::ha_launcher::catalog::Page::Mods), // Mods
    Some(crate::ha_launcher::catalog::Page::Skins), // Cosmetics
    None,                                          // Themes
    None,                                          // Screenshots
    None,                                          // Servers
    None,                                          // Profile
    None,                                          // Store
    Some(crate::ha_launcher::catalog::Page::Settings), // Settings
    None,                                          // Help
];




/// One frame's layout, worked out once from the surface and read by the pages.
///
/// The pages each invented their own minimum sizes, and those minimums disagreed with each other and
/// with the content box: a short surface got a card taller than the room it had and a tall one got a
/// card capped at 280 dp with the button pinned to the bottom of the screen, which left a hole
/// between them. Sizes are decided here and nowhere else, from the content box outwards, so a narrow
/// surface narrows the boxes and a tall one gives the content the room it has.
#[derive(Clone, Copy)]
struct Layout {
    /// The surface.
    w: f32,
    h: f32,
    /// The rail down the left and the divider that ends it.
    rail: f32,
    /// The content box: where a page may draw, and how wide.
    x: f32,
    content_w: f32,
    /// The gap between the content box and the edge, and between stacked things.
    pad: f32,
    gap: f32,
    /// The card's band and the action row under it.
    card_y: f32,
    card_h: f32,
    action_y: f32,
    action_h: f32,
}

impl Layout {
    fn new(w: f32, h: f32, rail: f32) -> Self {
        let pad = 22.0_f32;
        let x = rail + pad;
        let content_w = (w - x - pad).max(160.0);
        // The action band holds two lines: the play button and, under it, the profile switch.
        let action_h = 96.0_f32;
        let gap = 12.0_f32;
        let card_y = 66.0_f32;
        // The action row sits at the bottom of the content box, and the card takes everything above
        // it. A floor keeps both on a surface too short for the design, so nothing is negative.
        let action_y = (h - pad - action_h).max(card_y + 132.0);
        let band_h = (action_y - gap - card_y).max(132.0);
        // On a tall surface the card does not grow into a tall slab of picture with its words
        // stranded at the top: it keeps a sane height and sits centred in the band instead.
        let card_h = if h > 620.0 { band_h.min(380.0) } else { band_h };
        let card_y = card_y + (band_h - card_h) * 0.5;
        Self {
            w,
            h,
            rail,
            x,
            content_w,
            pad,
            gap,
            card_y,
            card_h,
            action_y,
            action_h,
        }
    }
}

/// The vertical centre of the progress view's column.
///
/// The design puts it at 44% of the height, kept between 168 dp and the height less 135 dp. A
/// surface shorter than 303 dp makes that minimum larger than its maximum, and `f32::clamp` panics
/// when min > max: a split screen or a small window crashed the page instead of drawing it. The
/// band is folded into the surface here, so a short surface still draws.
fn progress_center_y(h: f32) -> f32 {
    let lo = 168.0_f32.min(h * 0.5);
    let hi = (h - 135.0).max(lo);
    (h * 0.44).clamp(lo, hi)
}

#[cfg(test)]
mod progress_center_tests {
    use super::progress_center_y;

    #[test]
    fn a_short_surface_draws_instead_of_panicking() {
        for h in [120.0_f32, 200.0, 260.0, 302.0, 303.0, 360.0, 1080.0] {
            let y = progress_center_y(h);
            assert!(y.is_finite(), "h={h} produced {y}");
            assert!(y >= 0.0 && y <= h, "h={h} put the centre at {y}, outside the surface");
        }
    }
}
