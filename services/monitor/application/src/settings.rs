use std::error::Error;
use std::fmt;
use std::time::Duration;

use jiff::{SignedDuration, Timestamp};
use monitor_domain::{
    Field as DomainField, LONGEST_INTERVAL, Layout, LineConfig, LineKind, MemoryKind, Modifiers, Rgb, Shortcut,
    Snapshot, Style, clamp_interval, shortcut_text,
};

use crate::{OverlayFrame, OverlayStyle, SettingsStore};

/// Which line of the overlay a setting is about.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Line {
    Fps,
    Cpu,
    Gpu,
    Memory,
}

/// One value a line can show; a plain mirror of the domain's, for delivery.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Field {
    Fps,
    FrameTime,
    WorstFrameTime,
    Load,
    Temperature,
    Fan,
    MemoryClock,
    VideoLoad,
    Used,
    Sticks,
}

const LINES: [Line; 4] = [Line::Fps, Line::Cpu, Line::Gpu, Line::Memory];

impl Line {
    const fn kind(self) -> LineKind {
        match self {
            Self::Fps => LineKind::Fps,
            Self::Cpu => LineKind::Cpu,
            Self::Gpu => LineKind::Gpu,
            Self::Memory => LineKind::Memory,
        }
    }

    const fn of(kind: LineKind) -> Self {
        match kind {
            LineKind::Fps => Self::Fps,
            LineKind::Cpu => Self::Cpu,
            LineKind::Gpu => Self::Gpu,
            LineKind::Memory => Self::Memory,
        }
    }
}

impl Field {
    const fn to_domain(self) -> DomainField {
        match self {
            Self::Fps => DomainField::Fps,
            Self::FrameTime => DomainField::FrameTime,
            Self::WorstFrameTime => DomainField::WorstFrameTime,
            Self::Load => DomainField::Load,
            Self::Temperature => DomainField::Temperature,
            Self::Fan => DomainField::Fan,
            Self::MemoryClock => DomainField::MemoryClock,
            Self::VideoLoad => DomainField::VideoLoad,
            Self::Used => DomainField::Used,
            Self::Sticks => DomainField::Sticks,
        }
    }

    const fn from_domain(field: DomainField) -> Self {
        match field {
            DomainField::Fps => Self::Fps,
            DomainField::FrameTime => Self::FrameTime,
            DomainField::WorstFrameTime => Self::WorstFrameTime,
            DomainField::Load => Self::Load,
            DomainField::Temperature => Self::Temperature,
            DomainField::Fan => Self::Fan,
            DomainField::MemoryClock => Self::MemoryClock,
            DomainField::VideoLoad => Self::VideoLoad,
            DomainField::Used => Self::Used,
            DomainField::Sticks => Self::Sticks,
        }
    }
}

/// What a line can show, in display order (the domain's table, as delivery's values).
pub fn line_fields(line: Line) -> &'static [Field] {
    match line {
        Line::Fps => &[Field::Fps, Field::FrameTime, Field::WorstFrameTime],
        Line::Cpu => &[Field::Load, Field::Temperature],
        Line::Gpu => &[
            Field::Load,
            Field::Temperature,
            Field::Fan,
            Field::MemoryClock,
            Field::VideoLoad,
        ],
        Line::Memory => &[Field::Load, Field::Used, Field::Temperature, Field::Sticks],
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LineSettings {
    pub line: Line,
    pub label: String,
    pub enabled: bool,
    pub fields: Vec<Field>,
}

/// A global hotkey as plain values: modifiers and a Windows virtual-key code.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ShortcutKeys {
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
    pub key: u8,
}

#[derive(Debug, thiserror::Error)]
#[error("{text} is not a usable shortcut: {reason}")]
pub struct InvalidShortcut {
    pub text: String,
    pub reason: String,
}

impl ShortcutKeys {
    fn modifiers(self) -> Modifiers {
        Modifiers::default()
            .with_ctrl(self.ctrl)
            .with_shift(self.shift)
            .with_alt(self.alt)
    }

    const fn of(shortcut: Shortcut) -> Self {
        let m = shortcut.modifiers();
        Self {
            ctrl: m.ctrl(),
            shift: m.shift(),
            alt: m.alt(),
            key: shortcut.key(),
        }
    }

    /// Reads text like `Ctrl+Shift+O`.
    ///
    /// # Errors
    /// `InvalidShortcut` when the text is not modifiers and one known key, or has neither Ctrl nor Alt.
    pub fn parse(text: &str) -> Result<Self, InvalidShortcut> {
        Shortcut::parse(text).map(Self::of).map_err(|e| InvalidShortcut {
            text: String::from(text),
            reason: e.to_string(),
        })
    }

    pub fn is_valid(self) -> bool {
        Shortcut::new(self.modifiers(), self.key).is_ok()
    }
}

impl fmt::Display for ShortcutKeys {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&shortcut_text(self.modifiers(), self.key))
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct StyleSettings {
    pub font_family: String,
    pub size_pt: f32,
    pub bold: bool,
    pub italic: bool,
    pub text_rgb: u32,
    pub outline_rgb: u32,
    pub outline_px: f32,
    pub background_rgb: u32,
    pub background_opacity_percent: u8,
}

impl StyleSettings {
    fn of(style: &Style) -> Self {
        Self {
            font_family: String::from(style.font_family()),
            size_pt: style.size_pt(),
            bold: style.is_bold(),
            italic: style.is_italic(),
            text_rgb: style.text().value(),
            outline_rgb: style.outline().value(),
            outline_px: style.outline_px(),
            background_rgb: style.background().value(),
            background_opacity_percent: style.background_opacity_percent(),
        }
    }

    fn to_domain(&self) -> Style {
        Style::default()
            .with_font(self.font_family.clone(), self.size_pt)
            .with_bold(self.bold)
            .with_italic(self.italic)
            .with_colours(
                Rgb::new(self.text_rgb),
                Rgb::new(self.outline_rgb),
                Rgb::new(self.background_rgb),
            )
            .with_outline_px(self.outline_px)
            .with_background_opacity_percent(self.background_opacity_percent)
    }
}

/// Where a window sits, so it opens there again: a monitor's device name and the offset of the window's top-left inside
/// it, which survives a changed monitor setup.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WindowPlace {
    pub monitor: String,
    pub x: i32,
    pub y: i32,
}

/// How the app sits in Windows, apart from the overlay itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SystemSettings {
    pub start_with_windows: bool,
    /// Whether the notification area shows the app's icon; the overlay's menu and the shortcuts work either way.
    pub show_tray_icon: bool,
    /// Whether a build that leaves it to the user runs as administrator, which FPS and the `PawnIO` temperatures need.
    pub run_as_administrator: bool,
}

impl Default for SystemSettings {
    fn default() -> Self {
        Self {
            start_with_windows: false,
            show_tray_icon: true,
            run_as_administrator: false,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
#[expect(
    clippy::struct_field_names,
    reason = "`settings_window` and `settings_theme` are about the settings window, and the settings file calls them so"
)]
pub struct Settings {
    pub style: StyleSettings,
    pub lines: Vec<LineSettings>,
    pub update_interval: Duration,
    pub gpu: Option<String>,
    pub show_hide: ShortcutKeys,
    pub lock_unlock: ShortcutKeys,
    pub system: SystemSettings,
    pub visible: bool,
    pub locked: bool,
    pub position: Option<WindowPlace>,
    /// Where the settings window was when it last closed; it opens there again.
    pub settings_window: Option<WindowPlace>,
    /// The look the user chose for the settings window; `None` follows Windows' app mode.
    pub settings_theme: Option<Theme>,
}

/// A window's look.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Theme {
    Light,
    Dark,
}

/// An interval as the domain reads it; one too long for a `SignedDuration` is simply the longest allowed.
fn signed(interval: Duration) -> SignedDuration {
    SignedDuration::try_from(interval).unwrap_or(LONGEST_INTERVAL)
}

fn default_shortcut(shortcut: Shortcut, stored: ShortcutKeys) -> ShortcutKeys {
    if stored.is_valid() {
        stored
    } else {
        ShortcutKeys::of(shortcut)
    }
}

impl Settings {
    pub fn defaults(memory: MemoryKind) -> Self {
        let layout = Layout::for_memory(memory);
        Self {
            style: StyleSettings::of(&Style::default()),
            lines: layout.lines().iter().map(line_settings).collect(),
            update_interval: layout.interval().unsigned_abs(),
            gpu: None,
            show_hide: ShortcutKeys::of(Shortcut::SHOW_HIDE),
            lock_unlock: ShortcutKeys::of(Shortcut::LOCK_UNLOCK),
            system: SystemSettings::default(),
            visible: true,
            locked: false,
            position: None,
            settings_window: None,
            settings_theme: None,
        }
    }

    /// The settings with every value in a range the app can use, for a file edited by hand.
    #[must_use]
    pub fn normalized(self, memory: MemoryKind) -> Self {
        let lines = LINES.map(|line| self.normalized_line(line, memory));
        let mut show_hide = default_shortcut(Shortcut::SHOW_HIDE, self.show_hide);
        let mut lock_unlock = default_shortcut(Shortcut::LOCK_UNLOCK, self.lock_unlock);
        if show_hide == lock_unlock {
            show_hide = ShortcutKeys::of(Shortcut::SHOW_HIDE);
            lock_unlock = ShortcutKeys::of(Shortcut::LOCK_UNLOCK);
        }
        Self {
            style: StyleSettings::of(&self.style.to_domain().clamped()),
            lines: lines.into(),
            update_interval: clamp_interval(signed(self.update_interval)).unsigned_abs(),
            gpu: self.gpu.filter(|g| !g.trim().is_empty()),
            show_hide,
            lock_unlock,
            position: self.position.filter(|p| !p.monitor.trim().is_empty()),
            settings_window: self.settings_window.filter(|p| !p.monitor.trim().is_empty()),
            ..self
        }
    }

    fn normalized_line(&self, line: Line, memory: MemoryKind) -> LineSettings {
        let kind = line.kind();
        let stored = self.lines.iter().find(|l| l.line == line);
        let label = stored.map_or("", |l| l.label.trim());
        LineSettings {
            line,
            label: String::from(if label.is_empty() {
                kind.default_label(memory)
            } else {
                label
            }),
            enabled: stored.is_none_or(|l| l.enabled),
            fields: stored.map_or_else(
                || kind.default_fields().iter().copied().map(Field::from_domain).collect(),
                |l| {
                    line_fields(line)
                        .iter()
                        .copied()
                        .filter(|f| l.fields.contains(f))
                        .collect()
                },
            ),
        }
    }
}

impl Default for Settings {
    fn default() -> Self {
        Self::defaults(MemoryKind::Ddr5)
    }
}

fn line_settings(config: &LineConfig) -> LineSettings {
    LineSettings {
        line: Line::of(config.kind()),
        label: String::from(config.label()),
        enabled: config.is_enabled(),
        fields: config.fields().iter().copied().map(Field::from_domain).collect(),
    }
}

/// A settings file that could not be used.
#[derive(Debug, thiserror::Error)]
pub enum LoadSettingsError {
    /// The file exists but is not usable; it was set aside under this name so a save does not overwrite it.
    #[error("the settings file is unreadable and was kept as {kept_as}")]
    Unreadable {
        kept_as: String,
        #[source]
        source: Box<dyn Error + Send + Sync>,
    },
    #[error("the settings file could not be read")]
    Io(#[source] Box<dyn Error + Send + Sync>),
}

#[derive(Debug, thiserror::Error)]
#[error("the settings could not be saved")]
pub struct SaveSettingsError(#[source] pub Box<dyn Error + Send + Sync>);

/// The stored settings, or the defaults when there are none or they cannot be read (logged, never fatal).
pub fn load_settings(store: &dyn SettingsStore, memory: MemoryKind) -> Settings {
    match store.load() {
        Ok(Some(settings)) => settings.normalized(memory),
        Ok(None) => Settings::defaults(memory),
        Err(e) => {
            let mut chain = e.to_string();
            let mut source = e.source();
            while let Some(cause) = source {
                chain.push_str(": ");
                chain.push_str(&cause.to_string());
                source = cause.source();
            }
            tracing::warn!(error = %chain, "settings not loaded, using the defaults");
            Settings::defaults(memory)
        }
    }
}

/// The overlay's look; an unlocked overlay keeps a visible-to-the-mouse alpha (see `Style::background_alpha`).
pub fn overlay_style(settings: &Settings) -> OverlayStyle {
    let style = &settings.style;
    OverlayStyle {
        font_family: style.font_family.clone(),
        size_pt: style.size_pt,
        bold: style.bold,
        italic: style.italic,
        text_rgb: style.text_rgb,
        outline_rgb: style.outline_rgb,
        outline_px: style.outline_px,
        background_rgb: style.background_rgb,
        background_alpha: style.to_domain().background_alpha(settings.locked),
    }
}

/// The domain's layout for these settings, for the sampler.
pub(crate) fn layout_of(settings: &Settings) -> Layout {
    let lines = settings.lines.iter().map(|l| {
        let fields = l.fields.iter().copied().map(Field::to_domain).collect();
        LineConfig::new(l.line.kind(), l.label.clone(), l.enabled, fields)
    });
    Layout::new(lines.collect(), signed(settings.update_interval))
}

/// The frame with every enabled line's values as `—`, for an overlay whose sampler has gone quiet.
pub fn blank_frame(settings: &Settings) -> OverlayFrame {
    // An empty snapshot has no samples, so the time the lines are rendered at decides nothing.
    OverlayFrame {
        lines: layout_of(settings).render(&Snapshot::default(), Timestamp::UNIX_EPOCH),
    }
}

#[cfg(test)]
mod tests;
