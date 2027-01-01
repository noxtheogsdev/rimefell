//! The launcher module the frame renderer draws through, without Android.
//!
//! The launcher (`crate::ha_launcher`) is compiled for Android only: its activity, its file
//! pickers and its process switching mean nothing on a build host. The screens need none of that.
//! They are drawn with the client's own `Ui` and the tokens beside them, so this module hands the
//! renderer the same paths the app's own code uses, pointed at the real files:
//! `crate::ha_launcher::rimefell_ui` here is the file that ships in the APK, byte for byte.
//!
//! Nothing else belongs here. If a screen starts needing something from the launcher's Android
//! side, that is a sign the screen should not be reaching for it.

/// The drawing types the screens use, as the launcher re-exports them.
pub mod client {
    pub use sunrise_client_lib::android_control_theme as ui_theme;
}

#[path = "../src/ha_launcher/rimefell_assets.rs"]
pub mod rimefell_assets;

#[path = "../src/ha_launcher/rimefell_design.rs"]
pub mod rimefell_design;

#[path = "../src/ha_launcher/rimefell_ui.rs"]
pub mod rimefell_ui;

/// What the screens ask of the launcher's host. The app's own backend carries its version and its
/// folders; a frame needs the version, and the folders are only read for data a frame does not have.
pub mod backend {
    pub const VERSION: &str = env!("CARGO_PKG_VERSION");
}
