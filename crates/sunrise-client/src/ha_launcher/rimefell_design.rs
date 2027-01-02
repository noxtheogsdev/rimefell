//! Rimefell's launcher design tokens, in one place.
//!
//! These are the numbers from the approved 2400x1080 home and settings screens, kept out of the
//! drawing code so a design change is an edit here and nowhere else. Sizes are logical pixels in
//! the design's own 2400x1080 space; the drawing code converts them to the client's space, the
//! same way the rest of the launcher converts its own layout.
//!
//! Colours are written `0xRRGGBB` and every one of them goes through `color::hex`, which is
//! what puts the alpha byte on and swaps the channels into the HUD's `0xAABBGGRR` order: a bare
//! `0xRRGGBB` handed to the `Ui` draws nothing at all.

#![allow(dead_code)] // the drawing code lands in stages; every token here is used by it.

use crate::ha_launcher::client::ui_theme::color;

/// The design space every length below is measured in.
/// The frozen board's own width. The approved screen is a 16:9 frame, so the design space is 16:9
/// too: on a 20:9 phone the frame scales to fit and the page colour fills the bars at the sides.
pub const DESIGN_W: f32 = 2400.;
pub const DESIGN_H: f32 = 1080.;

/// Chrome. The x values are in the 1920-wide frame: the older pages were authored at 2400 wide and
/// their x positions and widths are re-expressed here at the ratio between the two widths.
/// The rail ends before the content box starts: the approved screen puts search, hero, chips and
/// panels at x = 174, so a rail as wide as the old 187 had them intruding into it.
pub const RAIL_W: f32 = 117.;
pub const TOP_H: f32 = 88.;
pub const LEFT: f32 = 138.;
pub const RIGHT: f32 = 2363.;

/// The hero banner and the right-hand panel share one vertical band.
pub const HERO_X: f32 = 168.;
pub const HERO_Y: f32 = 110.;
pub const HERO_W: f32 = 1260.;
pub const HERO_H: f32 = 560.;
pub const HERO_R: f32 = 40.;
pub const PANEL_X: f32 = 1444.;
pub const PANEL_Y: f32 = 110.;
pub const PANEL_W: f32 = 444.;
pub const PANEL_H: f32 = 560.;
pub const PANEL_R: f32 = 24.;

/// News.
pub const NEWS_BASELINE: f32 = 760.;
pub const CARD_Y: f32 = 790.;
pub const CARD_H: f32 = 190.;
pub const CARD_W: f32 = 560.;
pub const CARD_GAP: f32 = 16.;
pub const CARD_R: f32 = 22.;
pub const CARD_ROW_GAP: f32 = 20.;

/// Colours: the one accent, and the glass over the player's own background.
pub const ACCENT: u32 = color::hex(0xB6FF3D, 255);
pub const ACCENT_WASH: f32 = 0.10;
pub const LIVE: u32 = color::hex(0x33D17A, 255);
pub const CONNECT: u32 = color::hex(0x3DDC84, 255);
pub const RAIL: u32 = color::hex(0x050911, 255);
pub const TEXT: u32 = color::hex(0xF2F5F9, 255);
pub const TEXT_DIM: f32 = 0.62;
pub const TEXT_FAINT: f32 = 0.42;
pub const ICON: f32 = 0.56;
pub const HAIRLINE: f32 = 0.12;
pub const PANEL_TINT: f32 = 0.78;
pub const CARD_TOP: u32 = color::hex(0x18365A, 255);
pub const CARD_BOTTOM: u32 = color::hex(0x0B1524, 255);
pub const TILE_FILL: f32 = 0.08;
pub const TILE_LINE: f32 = 0.10;
/// The owner's crown in the top bar.
pub const CROWN: u32 = color::hex(0xE8B23A, 255);
/// Indian servers the panel counts; the panel itself lists the six it has rows for.
pub const INDIA_TOTAL: usize = 10;

/// The violet the chosen background puts behind the banner, and where it peaks.
pub const HERO_GLOW: u32 = color::hex(0x2D2056, 255);
pub const HERO_GLOW_X: f32 = 0.30;
pub const HERO_GLOW_Y: f32 = 0.46;
pub const HERO_GLOW_R: f32 = 760.;

/// Type, in design pixels.
pub const T_TITLE: f32 = 70.;
pub const T_NAV: f32 = 22.;
pub const T_HEAD: f32 = 18.5;
pub const T_BODY: f32 = 20.;
pub const T_SMALL: f32 = 18.;
pub const T_TINY: f32 = 15.;
pub const T_PILL: f32 = 24.;

/// The servers the panel lists. Counts here are the last-known values; the live ones come from
/// `api.mcsrvstat.us` (see `servers` in the launcher).
pub const SERVERS: [(&str, &str, &str, u32, u32, bool); 6] = [
    ("FireMC", "play.firemc.fun", "firemc", 567, 2000, true),
    ("Minewind", "play.minewind.net", "minewind", 167, 1000, true),
    ("AppleMC", "play.applemc.fun", "applemc", 971, 3000, true),
    ("BattlePie", "play.battlepie.net", "battlepie", 0, 0, false),
    ("GoldenElytra", "goldenelytra.fun", "goldenelytra", 167, 500, true),
    ("NexCoreMC", "play.nexcoremc.in", "nexcoremc", 127, 500, true),
];

/// How often the counts are refreshed, in seconds.
pub const SERVER_REFRESH_SECS: u64 = 60;

/// The safe rectangle the launcher layout subtracts from its edges, in logical pixels. Zero until
/// the platform reports one, so a device that reports nothing lays out exactly as before.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SafeArea {
    pub left: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
}

impl SafeArea {
    pub const ZERO: Self = Self { left: 0., top: 0., right: 0., bottom: 0. };

    /// The rectangle the launcher may draw in, from a full window size.
    pub fn content(self, w: f32, h: f32) -> [f32; 4] {
        [
            self.left,
            self.top,
            (w - self.left - self.right).max(1.),
            (h - self.top - self.bottom).max(1.),
        ]
    }
}

// ---- The approved home screen, measured off the frozen 20:9 board -----------------------------
// Every number below is a pixel read off `rimefell-phone-2400x1080-20x9-588d3bf4`, in that file's
// own 2400x1080 space. Nothing here is a scaled copy of an older token: the frame scales both axes
// by the same factor, so a design length stays a length. The vertical numbers are unchanged from
// the 16:9 board - the screen got wider, not taller - and every block that grew, grew in width.

/// The search field across the top.
pub const H2_SEARCH: [f32; 4] = [138., 11., 1024., 38.];
/// The hero block.
pub const H2_HERO: [f32; 4] = [138., 67., 2226., 499.];
/// The row of three chips and the wide Play button under it.
pub const H2_CHIP_Y: f32 = 584.;
pub const H2_CHIP_H: f32 = 64.;
pub const H2_CHIP_W: f32 = 628.;
pub const H2_CHIP_GAP: f32 = 15.;
pub const H2_PLAY_X: f32 = 2067.;
pub const H2_PLAY_W: f32 = 297.;
/// The two panels at the foot of the screen.
pub const H2_PANEL_Y: f32 = 666.;
pub const H2_PANEL_H: f32 = 395.;
pub const H2_NEWS_X: f32 = 138.;
pub const H2_NEWS_W: f32 = 1291.;
pub const H2_PROFILES_X: f32 = 1443.;
pub const H2_PROFILES_W: f32 = 921.;
pub const H2_R: f32 = 14.;
/// The rail's six items, its mark above them and the account tile below them.
pub const H2_RAIL_X: f32 = 32.;
pub const H2_RAIL_ICON: f32 = 53.;
pub const H2_RAIL_FIRST: f32 = 87.;
pub const H2_RAIL_STEP: f32 = 63.;
pub const H2_RAIL_H: f32 = 52.;
pub const H2_AVATAR_Y: f32 = 1009.;
pub const H2_AVATAR_H: f32 = 48.;
/// The hero's own type and button, measured on the same board.
pub const H2_HERO_PAD: f32 = 50.;
pub const H2_HERO_PLAY: [f32; 4] = [48., 314., 236., 66.];
/// The hero's Online pill and version chip, as x, y from the hero's own corner.
pub const H2_HERO_ONLINE: [f32; 2] = [1561., 15.];
pub const H2_HERO_VERSION: [f32; 2] = [1651., 15.];
/// The home screen's own violet. The rest of the launcher follows the player's theme colour; this
/// screen is the approved board and its button face is this violet.
pub const H2_VIOLET: u32 = color::hex(0x592AC8, 255);
/// The rail's active pill, and the selected row in a chip's list: the locked, deeper violet the
/// board uses. #4A239F is the hover/pressed violet, not this.
pub const H2_PILL_ACTIVE: u32 = color::hex(0x2A1857, 255);
pub const H2_VIOLET_DIM: u32 = color::hex(0x4A239F, 255);
/// The primary button's pressed face: the same violet, a step lighter, so the press is visible on a
/// solid violet button instead of repainting it the colour it already is.
pub const H2_VIOLET_PRESS: u32 = color::hex(0x7440E0, 255);
/// The search field's own fill on the board.
pub const H2_FIELD: u32 = color::hex(0x0E0D1E, 255);
pub const H2_PANEL: u32 = color::hex(0x181827, 255);
pub const H2_PAGE: u32 = color::hex(0x0A0A0C, 255);
pub const H2_GREEN: u32 = color::hex(0x31D16F, 255);

/// The grass block the "Latest Version" chip is marked with, and the dirt under it.
pub const H2_GRASS: u32 = color::hex(0x63B04A, 255);
pub const H2_DIRT: u32 = color::hex(0x7A4A28, 255);
