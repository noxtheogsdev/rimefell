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
pub const DESIGN_W: f32 = 2400.;
pub const DESIGN_H: f32 = 1080.;

/// Chrome.
pub const RAIL_W: f32 = 187.;
pub const TOP_H: f32 = 88.;
pub const LEFT: f32 = 210.;
pub const RIGHT: f32 = 2360.;

/// The hero banner and the right-hand panel share one vertical band.
pub const HERO_X: f32 = 210.;
pub const HERO_Y: f32 = 110.;
pub const HERO_W: f32 = 1575.;
pub const HERO_H: f32 = 560.;
pub const HERO_R: f32 = 40.;
pub const PANEL_X: f32 = 1805.;
pub const PANEL_Y: f32 = 110.;
pub const PANEL_W: f32 = 555.;
pub const PANEL_H: f32 = 560.;
pub const PANEL_R: f32 = 24.;

/// News.
pub const NEWS_BASELINE: f32 = 760.;
pub const CARD_Y: f32 = 790.;
pub const CARD_H: f32 = 190.;
pub const CARD_W: f32 = 700.;
pub const CARD_GAP: f32 = 20.;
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
pub const T_TITLE: f32 = 46.5;
pub const T_NAV: f32 = 18.1;
pub const T_HEAD: f32 = 23.3;
pub const T_BODY: f32 = 20.;
pub const T_SMALL: f32 = 16.8;
pub const T_TINY: f32 = 14.2;
pub const T_PILL: f32 = 22.;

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
