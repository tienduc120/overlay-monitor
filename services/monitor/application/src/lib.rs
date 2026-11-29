//! The sensor port every hardware adapter implements, and the [`Sampler`] that turns one round of readings into the
//! overlay's text lines (ADR-0007, ADR-0014).

mod diagnostics;
mod ports;
mod sample;
mod settings;
mod startup;
mod style;
#[cfg(any(test, feature = "test-support"))]
pub mod testing;

/// The app's name as people see it: in the Store, the Start menu, the tray, and every window.
pub const APP_NAME: &str = "FPS & Temp Overlay";

pub use diagnostics::{GpuFact, SystemFacts, SystemInfo, diagnostics_report};
pub use ports::{
    DriverStatus, Extras, GpuPair, GpuSensors, PawnIoStatus, ReadError, Sensor, Sensors, SettingsStore, StartupTask,
    StartupTaskError,
};
pub use sample::{Outcome, OverlayFrame, ReadingReport, Sampler, SamplerControl, is_news};
pub use settings::{
    Field, InvalidShortcut, Line, LineSettings, LoadSettingsError, SaveSettingsError, Settings, ShortcutKeys,
    StyleSettings, SystemSettings, Theme, WindowPlace, blank_frame, line_fields, load_settings, overlay_style,
};
pub use startup::{Elevation, StartedAs, TaskPlan};
pub use style::OverlayStyle;
