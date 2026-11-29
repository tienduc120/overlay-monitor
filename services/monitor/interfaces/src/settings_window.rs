//! The settings window: a dialog over the [`SettingsEditor`], turning what the user does to each control into a
//! preview for the overlay, a problem to show, or the end of the edit.

use std::time::Duration;

use monitor_application::{
    APP_NAME, Elevation, Field, Line, PawnIoStatus, Settings, ShortcutKeys, StyleSettings, SystemSettings, Theme,
    WindowPlace,
};
use platform_win32::Win32Error;
use platform_win32::dialog::{
    DECORATIVE_ID, Dialog, DialogChange, DialogItem, DialogTemplate, Face, ItemKind, can_be_dark,
};
use platform_win32::memory::trim_working_set;
use platform_win32::placement::MonitorPlacement;
use platform_win32::text::installed_font_families;
use platform_win32::theme::apps_use_dark_theme;
use platform_win32::ui::MessageWindow;

use crate::settings_editor::{Change, Colour, SettingsEditor, ShortcutSlot};
use crate::shortcuts::{hotkey_keys, shortcut_keys};

const OK: u16 = 1;
const CANCEL: u16 = 2;
const FONT_FAMILY: u16 = 101;
const FONT_SIZE: u16 = 102;
const SIZE_ARROWS: u16 = 111;
const BOLD: u16 = 112;
const ITALIC: u16 = 113;
/// The font size limits, in points, which the editor enforces too.
const SMALLEST_FONT_PT: i16 = 6;
const LARGEST_FONT_PT: i16 = 72;
const OUTLINE_WIDTH: u16 = 106;
const OPACITY: u16 = 109;
const GPU: u16 = 220;
const SHOW_HIDE_KEYS: u16 = 301;
const LOCK_UNLOCK_KEYS: u16 = 302;
const START_WITH_WINDOWS: u16 = 303;
const DRIVER_STATUS: u16 = 304;
const INSTALL_DRIVER: u16 = 305;
const SHOW_TRAY_ICON: u16 = 306;
const RUN_AS_ADMINISTRATOR: u16 = 307;
const INTERVAL: u16 = 221;
const PROBLEM: u16 = 400;
const THEME: u16 = 500;
const ABOUT: u16 = 501;
/// The moon in Windows' symbol font.
const MOON: &str = "\u{E708}";
const DARK_TIP: &str = "Dark theme for this window";
const NO_DARK_TIP: &str = "This Windows cannot draw this window dark.";
/// `PawnIO`'s own page, where its installer is.
pub(crate) const PAWNIO_URL: &str = "https://pawnio.eu/";
const AUTOMATIC_GPU: &str = "Automatic (most video memory)";
/// Why the administrator box is greyed in a build that asks for administrator at every start.
const ALWAYS_ADMINISTRATOR_TIP: &str = "This version always runs as administrator, so it cannot be turned off here. \
                                        The Microsoft Store version lets you choose.";

/// A colour and the swatch that shows it and opens its picker when clicked.
struct ColourRow {
    colour: Colour,
    swatch: u16,
}

static COLOUR_ROWS: [ColourRow; 3] = [
    ColourRow {
        colour: Colour::Text,
        swatch: 103,
    },
    ColourRow {
        colour: Colour::Outline,
        swatch: 105,
    },
    ColourRow {
        colour: Colour::Background,
        swatch: 108,
    },
];

/// A line's check box and label edit.
struct LineRow {
    line: Line,
    check: u16,
    label: u16,
    name: &'static str,
}

static LINE_ROWS: [LineRow; 4] = [
    LineRow {
        line: Line::Fps,
        check: 201,
        label: 211,
        name: "FPS",
    },
    LineRow {
        line: Line::Cpu,
        check: 202,
        label: 212,
        name: "CPU",
    },
    LineRow {
        line: Line::Gpu,
        check: 203,
        label: 213,
        name: "GPU",
    },
    LineRow {
        line: Line::Memory,
        check: 204,
        label: 214,
        name: "Memory",
    },
];

/// One value's check box, in its line's display order, and its width in dialog units.
struct ValueBox {
    id: u16,
    line: Line,
    field: Field,
    text: &'static str,
    width: i16,
}

const fn value(id: u16, line: Line, field: Field, text: &'static str, width: i16) -> ValueBox {
    ValueBox {
        id,
        line,
        field,
        text,
        width,
    }
}

static VALUE_BOXES: [ValueBox; 14] = [
    value(231, Line::Fps, Field::Fps, "FPS", 28),
    value(232, Line::Fps, Field::FrameTime, "frame time", 48),
    value(233, Line::Fps, Field::WorstFrameTime, "worst frame", 52),
    value(241, Line::Cpu, Field::Load, "load", 28),
    value(242, Line::Cpu, Field::Temperature, "temperature", 52),
    value(251, Line::Gpu, Field::Load, "load", 28),
    value(252, Line::Gpu, Field::Temperature, "temperature", 52),
    value(253, Line::Gpu, Field::Fan, "fan", 24),
    value(254, Line::Gpu, Field::MemoryClock, "VRAM clock", 50),
    value(255, Line::Gpu, Field::VideoLoad, "video", 30),
    value(261, Line::Memory, Field::Load, "load", 28),
    value(262, Line::Memory, Field::Used, "used", 28),
    value(263, Line::Memory, Field::Temperature, "temperature", 52),
    value(264, Line::Memory, Field::Sticks, "each stick", 48),
];

/// What the Ui does after an event of the window.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum WindowOutcome {
    Nothing,
    /// Show these settings now; they are kept only on OK.
    Preview(Settings),
    /// OK: keep these settings, and close.
    Finished(Settings),
    /// Cancel or close: go back to the settings the window opened with, and close.
    Cancelled(Settings),
    /// Install…: open `PawnIO`'s page.
    InstallPawnio,
    /// The window now has this look, which the user chose for it.
    Theme(Theme),
    /// About…: open the About window.
    About,
}

/// The open settings window; dropping it closes the window.
pub(crate) struct SettingsWindow {
    dialog: Dialog,
    editor: SettingsEditor,
    /// The adapters the drop-down lists after "Automatic", in its order.
    gpu_names: Vec<String>,
    /// The family drop-down's entries, in its order.
    families: Vec<String>,
    /// Whether this build leaves administrator to the user, which decides whether its box can be changed.
    elevation: Elevation,
    /// Opens the colour picker at a colour; a field so a test can answer without the modal picker.
    pick_colour: fn(&Dialog, u32) -> Option<u32>,
}

impl SettingsWindow {
    /// Opens the window in front, its controls showing `settings`.
    ///
    /// # Errors
    /// The dialog could not be created.
    pub(crate) fn open(
        window: &MessageWindow,
        settings: &Settings,
        gpu_names: &[String],
        pawnio: &PawnIoStatus,
        elevation: Elevation,
        windows_theme: Theme,
    ) -> Result<Self, Win32Error> {
        let can_be_dark = can_be_dark();
        let dark = opens_dark(settings.settings_theme, windows_theme, can_be_dark);
        let place = settings.settings_window.as_ref().map(|place| MonitorPlacement {
            monitor: place.monitor.clone(),
            x: place.x,
            y: place.y,
        });
        let opened = Self {
            dialog: Dialog::open_at(window, &settings_template(), place.as_ref(), dark)?,
            editor: SettingsEditor::new(settings.clone()),
            gpu_names: gpu_names.to_vec(),
            families: font_family_list(
                &installed_font_families().unwrap_or_default(),
                &settings.style.font_family,
            ),
            pick_colour: Dialog::choose_color,
            elevation,
        };
        opened.fill(settings);
        opened.show_driver(pawnio);
        opened.show_theme(can_be_dark);
        opened.dialog.set_tooltip(BOLD, "Bold");
        opened.dialog.set_tooltip(ITALIC, "Italic");
        if elevation == Elevation::Always {
            opened
                .dialog
                .set_tooltip(RUN_AS_ADMINISTRATOR, ALWAYS_ADMINISTRATOR_TIP);
        }
        Ok(opened)
    }

    fn fill(&self, settings: &Settings) {
        let style = &settings.style;
        let family = style.font_family.to_lowercase();
        let selected = self
            .families
            .iter()
            .position(|name| name.to_lowercase() == family)
            .unwrap_or_default();
        self.dialog.set_choices(FONT_FAMILY, &self.families, selected);
        self.dialog.set_text(FONT_SIZE, &size_text(style.size_pt));
        self.dialog.set_checked(BOLD, style.bold);
        self.dialog.set_checked(ITALIC, style.italic);
        for row in &COLOUR_ROWS {
            self.dialog.set_swatch(row.swatch, colour_of(style, row.colour));
        }
        self.dialog.set_text(OUTLINE_WIDTH, &format!("{:.0}", style.outline_px));
        self.dialog
            .set_text(OPACITY, &style.background_opacity_percent.to_string());
        for row in &LINE_ROWS {
            let Some(line) = settings.lines.iter().find(|l| l.line == row.line) else {
                continue;
            };
            self.dialog.set_checked(row.check, line.enabled);
            self.dialog.set_text(row.label, &line.label);
            for value in VALUE_BOXES.iter().filter(|v| v.line == row.line) {
                self.dialog.set_checked(value.id, line.fields.contains(&value.field));
            }
            self.enable_values(row.line, line.enabled);
        }
        let choices: Vec<String> = std::iter::once(AUTOMATIC_GPU.to_owned())
            .chain(self.gpu_names.iter().cloned())
            .collect();
        // A saved adapter that is gone shows as automatic, which is what the sampler falls back to.
        let selected = settings
            .gpu
            .as_ref()
            .and_then(|saved| self.gpu_names.iter().position(|name| name == saved))
            .map_or(0, |index| index + 1);
        self.dialog.set_choices(GPU, &choices, selected);
        self.dialog.set_text(INTERVAL, &seconds_text(settings.update_interval));
        self.dialog.set_hotkey(SHOW_HIDE_KEYS, hotkey_keys(settings.show_hide));
        self.dialog
            .set_hotkey(LOCK_UNLOCK_KEYS, hotkey_keys(settings.lock_unlock));
        self.dialog.set_checked(SHOW_TRAY_ICON, settings.system.show_tray_icon);
        self.fill_startup(settings.system);
    }

    /// The start with Windows and administrator boxes; a build that always asks for administrator shows that box ticked
    /// and fixed.
    fn fill_startup(&self, system: SystemSettings) {
        self.dialog.set_checked(START_WITH_WINDOWS, system.start_with_windows);
        let chosen = self.elevation == Elevation::Chosen;
        self.dialog
            .set_checked(RUN_AS_ADMINISTRATOR, !chosen || system.run_as_administrator);
        self.dialog.set_enabled(RUN_AS_ADMINISTRATOR, chosen);
    }

    /// The theme button: pressed while the window is dark, and greyed, saying why, where Windows cannot draw it dark.
    fn show_theme(&self, can_be_dark: bool) {
        self.dialog.set_checked(THEME, self.dialog.is_dark());
        self.dialog.set_enabled(THEME, can_be_dark);
        self.dialog
            .set_tooltip(THEME, if can_be_dark { DARK_TIP } else { NO_DARK_TIP });
    }

    /// The theme button was pressed or released: the window turns dark or light at once.
    fn choose_theme(&self) -> WindowOutcome {
        let dark = self.dialog.is_checked(THEME);
        self.dialog.set_dark(dark);
        WindowOutcome::Theme(if dark { Theme::Dark } else { Theme::Light })
    }

    fn show_driver(&self, status: &PawnIoStatus) {
        self.dialog
            .set_text(DRIVER_STATUS, &format!("Sensor driver (PawnIO): {}", status.describe()));
        self.dialog.set_enabled(INSTALL_DRIVER, offers_install(status));
    }

    /// Reads the control the user changed and hands it to the editor.
    pub(crate) fn on_event(&mut self, control: u16, change: DialogChange) -> WindowOutcome {
        let edit = match (control, change) {
            (OK, DialogChange::Clicked) => return self.finish(),
            (CANCEL, DialogChange::Clicked) => return WindowOutcome::Cancelled(self.editor.original().clone()),
            (INSTALL_DRIVER, DialogChange::Clicked) => return WindowOutcome::InstallPawnio,
            (THEME, DialogChange::Clicked) => return self.choose_theme(),
            (ABOUT, DialogChange::Clicked) => return WindowOutcome::About,
            (SHOW_HIDE_KEYS | LOCK_UNLOCK_KEYS, DialogChange::Edited) => self.edited_shortcut(control),
            (FONT_FAMILY, DialogChange::Selected) => self.choose_family(),
            (FONT_SIZE, DialogChange::Edited) => self.editor.set_size(&self.dialog.text(control)),
            (OUTLINE_WIDTH, DialogChange::Edited) => self.editor.set_outline_width(&self.dialog.text(control)),
            (OPACITY, DialogChange::Edited) => self.editor.set_opacity(&self.dialog.text(control)),
            (INTERVAL, DialogChange::Edited) => self.editor.set_interval(&self.dialog.text(control)),
            (GPU, DialogChange::Selected) => self.choose_gpu(),
            (_, DialogChange::Clicked) => self.clicked(control),
            (_, DialogChange::Edited) => self.edited_label(control),
            (_, DialogChange::Selected) => Change::Unchanged,
        };
        self.outcome(edit)
    }

    /// The settings the window opened with, which stay the saved ones until OK.
    pub(crate) const fn original(&self) -> &Settings {
        self.editor.original()
    }

    pub(crate) fn show_problem(&self, text: &str) {
        self.dialog.set_text(PROBLEM, text);
    }

    pub(crate) fn bring_to_front(&self) {
        self.dialog.bring_to_front();
    }

    /// Greys the window while the About window stands in front of it, or makes it usable again.
    pub(crate) fn set_usable(&self, on: bool) {
        self.dialog.set_usable(on);
    }

    pub(crate) fn is_dark(&self) -> bool {
        self.dialog.is_dark()
    }

    /// Where the window is now, so it opens there next time; `None` when Windows cannot say.
    pub(crate) fn place(&self) -> Option<WindowPlace> {
        self.dialog.placement().map(|place| WindowPlace {
            monitor: place.monitor,
            x: place.x,
            y: place.y,
        })
    }

    #[cfg(test)]
    pub(crate) const fn dialog(&self) -> &Dialog {
        &self.dialog
    }

    fn finish(&self) -> WindowOutcome {
        match self.editor.finish() {
            Ok(settings) => WindowOutcome::Finished(settings),
            Err(problem) => {
                self.show_problem(&problem.to_string());
                WindowOutcome::Nothing
            }
        }
    }

    /// A refused edit shows why; any other shows the first problem still standing, or clears the line.
    fn outcome(&self, change: Change) -> WindowOutcome {
        if let Change::Invalid(problem) = change {
            self.show_problem(&problem.to_string());
            return WindowOutcome::Nothing;
        }
        let standing = self.editor.finish().err().map(|problem| problem.to_string());
        self.show_problem(standing.as_deref().unwrap_or_default());
        match change {
            Change::Preview => WindowOutcome::Preview(self.editor.edited().clone()),
            Change::Unchanged | Change::Invalid(_) => WindowOutcome::Nothing,
        }
    }

    /// A colour's swatch, bold or italic, a general check box, a line's check box, or a value's check box.
    fn clicked(&mut self, control: u16) -> Change {
        if let Some(row) = COLOUR_ROWS.iter().find(|row| row.swatch == control) {
            return self.choose_colour(row);
        }
        let on = self.dialog.is_checked(control);
        match control {
            BOLD => return self.editor.set_bold(on),
            ITALIC => return self.editor.set_italic(on),
            START_WITH_WINDOWS => return self.editor.set_start_with_windows(on),
            SHOW_TRAY_ICON => return self.editor.set_show_tray_icon(on),
            RUN_AS_ADMINISTRATOR => return self.editor.set_run_as_administrator(on),
            _ => {}
        }
        if let Some(row) = LINE_ROWS.iter().find(|row| row.check == control) {
            self.enable_values(row.line, on);
            return self.editor.set_line_enabled(row.line, on);
        }
        VALUE_BOXES
            .iter()
            .find(|value| value.id == control)
            .map_or(Change::Unchanged, |value| {
                self.editor.set_field(value.line, value.field, on)
            })
    }

    fn edited_shortcut(&mut self, control: u16) -> Change {
        let slot = if control == SHOW_HIDE_KEYS {
            ShortcutSlot::ShowHide
        } else {
            ShortcutSlot::LockUnlock
        };
        self.editor
            .set_shortcut(slot, shortcut_keys(self.dialog.hotkey(control)))
    }

    fn edited_label(&mut self, control: u16) -> Change {
        LINE_ROWS
            .iter()
            .find(|row| row.label == control)
            .map_or(Change::Unchanged, |row| {
                self.editor.set_label(row.line, &self.dialog.text(control))
            })
    }

    /// Puts `keys` back in a shortcut's field and in the editor, after the shortcut could not be registered.
    pub(crate) fn restore_shortcut(&mut self, slot: ShortcutSlot, keys: ShortcutKeys) {
        let field = match slot {
            ShortcutSlot::ShowHide => SHOW_HIDE_KEYS,
            ShortcutSlot::LockUnlock => LOCK_UNLOCK_KEYS,
        };
        self.dialog.set_hotkey(field, hotkey_keys(keys));
        self.editor.set_shortcut(slot, keys);
    }

    /// Puts the start with Windows and administrator boxes and the editor back to `system`, after the task could not
    /// be changed.
    pub(crate) fn restore_startup(&mut self, system: SystemSettings) {
        self.fill_startup(system);
        self.editor.set_start_with_windows(system.start_with_windows);
        self.editor.set_run_as_administrator(system.run_as_administrator);
    }

    fn choose_gpu(&mut self) -> Change {
        let name = self
            .dialog
            .choice(GPU)
            .and_then(|index| index.checked_sub(1))
            .and_then(|index| self.gpu_names.get(index))
            .cloned();
        self.editor.set_gpu(name)
    }

    fn choose_family(&mut self) -> Change {
        let family = self
            .dialog
            .choice(FONT_FAMILY)
            .and_then(|index| self.families.get(index));
        family.map_or(Change::Unchanged, |name| self.editor.set_family(name))
    }

    fn choose_colour(&mut self, row: &ColourRow) -> Change {
        let current = colour_of(&self.editor.edited().style, row.colour);
        let Some(rgb) = (self.pick_colour)(&self.dialog, current) else {
            return Change::Unchanged;
        };
        self.dialog.set_swatch(row.swatch, rgb);
        self.editor.set_colour(row.colour, rgb)
    }

    /// A line that is off shows none of its values, so they cannot be ticked meanwhile.
    fn enable_values(&self, line: Line, on: bool) {
        for value in VALUE_BOXES.iter().filter(|value| value.line == line) {
            self.dialog.set_enabled(value.id, on);
        }
    }
}

const fn colour_of(style: &StyleSettings, which: Colour) -> u32 {
    match which {
        Colour::Text => style.text_rgb,
        Colour::Outline => style.outline_rgb,
        Colour::Background => style.background_rgb,
    }
}

/// The look Windows gives apps now, which the window takes until the user chooses one.
pub(crate) fn windows_app_theme() -> Theme {
    if apps_use_dark_theme() {
        Theme::Dark
    } else {
        Theme::Light
    }
}

/// Whether the window opens dark: as the user chose, or else as Windows shows apps, but never where Windows cannot draw
/// every control dark.
pub(crate) const fn opens_dark(chosen: Option<Theme>, windows: Theme, can_be_dark: bool) -> bool {
    let theme = match chosen {
        Some(theme) => theme,
        None => windows,
    };
    can_be_dark && matches!(theme, Theme::Dark)
}

/// Whether the window offers the Install… button: `PawnIO` is missing, too old, or did not answer. When it is there
/// but needs admin, installing again would not help.
pub(crate) const fn offers_install(status: &PawnIoStatus) -> bool {
    matches!(
        status,
        PawnIoStatus::NotInstalled | PawnIoStatus::TooOld { .. } | PawnIoStatus::Unanswered { .. }
    )
}

/// The size as its box shows it: "14", and a saved fraction such as "10.5" as it is.
pub(crate) fn size_text(size_pt: f32) -> String {
    size_pt.to_string()
}

/// The family drop-down's entries: the installed families and the saved one, sorted, each once. A saved family that is
/// not installed stays in the list, so it stays selected and visible; the overlay then falls back as it does today.
pub(crate) fn font_family_list(installed: &[String], saved: &str) -> Vec<String> {
    let mut list = installed.to_vec();
    if !list.iter().any(|name| name.to_lowercase() == saved.to_lowercase()) {
        list.push(saved.to_owned());
    }
    list.sort_by_cached_key(|name| (name.to_lowercase(), name.clone()));
    list.dedup_by(|later, earlier| later.to_lowercase() == earlier.to_lowercase());
    list
}

/// Seconds with two decimals for a quarter, one otherwise, so a whole second still reads as "1.0".
pub(crate) fn seconds_text(interval: Duration) -> String {
    let text = format!("{:.2}", interval.as_secs_f64());
    if let Some(shorter) = text.strip_suffix('0') {
        return shorter.to_owned();
    }
    text
}

/// `edited`, but shown or hidden, locked or not, and placed as the overlay is now: those change outside the window
/// while it is open, and the window must not undo them. The shortcuts, the start with Windows, and the tray icon are not
/// previews: they take effect on OK.
pub(crate) fn keep_live_view_state(edited: Settings, live: &Settings) -> Settings {
    Settings {
        visible: live.visible,
        locked: live.locked,
        show_hide: live.show_hide,
        lock_unlock: live.lock_unlock,
        system: live.system,
        position: live.position.clone(),
        settings_window: live.settings_window.clone(),
        settings_theme: live.settings_theme,
        ..edited
    }
}

/// One control; positions and sizes are dialog units, as `(x, y, width, height)`.
fn item(id: u16, kind: ItemKind, text: &str, (x, y, width, height): (i16, i16, i16, i16)) -> DialogItem {
    DialogItem {
        id,
        kind,
        text: text.to_owned(),
        x,
        y,
        width,
        height,
    }
}

fn label(text: &str, place: (i16, i16, i16, i16)) -> DialogItem {
    item(DECORATIVE_ID, ItemKind::Label, text, place)
}

const DIALOG_WIDTH: i16 = 340;
const MARGIN: i16 = 7;
const GROUP_WIDTH: i16 = DIALOG_WIDTH - 2 * MARGIN;
/// Where a group's controls start, and where its buttons end.
const INSIDE_LEFT: i16 = MARGIN + 7;
const INSIDE_RIGHT: i16 = MARGIN + GROUP_WIDTH - 8;
const BUTTON_WIDTH: i16 = 50;
const BUTTON_HEIGHT: i16 = 14;
const STYLE_TOP: i16 = 4;
const STYLE_HEIGHT: i16 = 86;
const READINGS_TOP: i16 = STYLE_TOP + STYLE_HEIGHT + 4;
const READINGS_HEIGHT: i16 = 116;
const GENERAL_TOP: i16 = READINGS_TOP + READINGS_HEIGHT + 4;
/// Room for the shortcuts, start with Windows and the tray icon, administrator, and the sensor driver's state.
const GENERAL_HEIGHT: i16 = 94;
const BUTTONS_TOP: i16 = GENERAL_TOP + GENERAL_HEIGHT + 6;
const DIALOG_HEIGHT: i16 = BUTTONS_TOP + BUTTON_HEIGHT + MARGIN;

/// The window's controls, in the mockup's order, which is also the Tab order.
pub(crate) fn settings_template() -> DialogTemplate {
    let mut items = style_items();
    items.extend(readings_items());
    items.extend(general_items());
    let cancel_left = INSIDE_RIGHT - BUTTON_WIDTH;
    let ok_left = cancel_left - BUTTON_WIDTH - 4;
    let problem_left = INSIDE_LEFT + BUTTON_WIDTH + 6;
    items.push(item(
        ABOUT,
        ItemKind::Button,
        "About\u{2026}",
        (INSIDE_LEFT, BUTTONS_TOP, BUTTON_WIDTH, BUTTON_HEIGHT),
    ));
    // Beside the buttons, two lines tall: a row of its own would stand empty whenever nothing is wrong.
    items.push(item(
        PROBLEM,
        ItemKind::Label,
        "",
        (problem_left, BUTTONS_TOP - 1, ok_left - 6 - problem_left, 16),
    ));
    items.push(item(
        OK,
        ItemKind::DefaultButton,
        "OK",
        (ok_left, BUTTONS_TOP, BUTTON_WIDTH, BUTTON_HEIGHT),
    ));
    items.push(item(
        CANCEL,
        ItemKind::Button,
        "Cancel",
        (cancel_left, BUTTONS_TOP, BUTTON_WIDTH, BUTTON_HEIGHT),
    ));
    DialogTemplate {
        title: format!("{APP_NAME} settings"),
        width: DIALOG_WIDTH,
        height: DIALOG_HEIGHT,
        items,
    }
}

/// The two shortcuts, start with Windows and the tray icon, administrator, and the sensor driver's state with its
/// Install… button.
fn general_items() -> Vec<DialogItem> {
    const FIELD_LEFT: i16 = INSIDE_LEFT + 52;
    let [show_hide, lock_unlock, start, admin, driver] = [12, 28, 44, 60, 76].map(|offset: i16| GENERAL_TOP + offset);
    vec![
        item(
            DECORATIVE_ID,
            ItemKind::GroupBox,
            "General",
            (MARGIN, GENERAL_TOP, GROUP_WIDTH, GENERAL_HEIGHT),
        ),
        label("Show/hide", (INSIDE_LEFT, show_hide + 2, 50, 8)),
        item(SHOW_HIDE_KEYS, ItemKind::HotKey, "", (FIELD_LEFT, show_hide, 110, 12)),
        label("Lock/unlock", (INSIDE_LEFT, lock_unlock + 2, 50, 8)),
        item(
            LOCK_UNLOCK_KEYS,
            ItemKind::HotKey,
            "",
            (FIELD_LEFT, lock_unlock, 110, 12),
        ),
        item(
            START_WITH_WINDOWS,
            ItemKind::CheckBox,
            "Start with Windows",
            (INSIDE_LEFT, start, 120, 10),
        ),
        item(
            SHOW_TRAY_ICON,
            ItemKind::CheckBox,
            "Show tray icon",
            (INSIDE_LEFT + 130, start, 100, 10),
        ),
        item(
            RUN_AS_ADMINISTRATOR,
            ItemKind::CheckBox,
            "Run as administrator (FPS, CPU and memory temperatures)",
            (INSIDE_LEFT, admin, 220, 10),
        ),
        item(
            DRIVER_STATUS,
            ItemKind::Label,
            "",
            (INSIDE_LEFT, driver, INSIDE_RIGHT - BUTTON_WIDTH - 6 - INSIDE_LEFT, 16),
        ),
        item(
            INSTALL_DRIVER,
            ItemKind::Button,
            "Install\u{2026}",
            (INSIDE_RIGHT - BUTTON_WIDTH, driver, BUTTON_WIDTH, BUTTON_HEIGHT),
        ),
    ]
}

/// The font row, then the three colours, each a swatch that opens its picker when clicked.
fn style_items() -> Vec<DialogItem> {
    const VALUE_LEFT: i16 = INSIDE_LEFT + 48;
    const SWATCH: (i16, i16) = (28, 12);
    const WORD_LEFT: i16 = VALUE_LEFT + SWATCH.0 + 8;
    const NUMBER_LEFT: i16 = WORD_LEFT + 30;
    const UNIT_LEFT: i16 = NUMBER_LEFT + 28;
    const FAMILY_WIDTH: i16 = 110;
    const SIZE_WORD_LEFT: i16 = VALUE_LEFT + FAMILY_WIDTH + 6;
    const SIZE_LEFT: i16 = SIZE_WORD_LEFT + 20;
    const SIZE_WIDTH: i16 = 30;
    const POINTS_LEFT: i16 = SIZE_LEFT + SIZE_WIDTH + 4;
    const BOLD_LEFT: i16 = POINTS_LEFT + 14;
    /// Square on screen: a dialog unit is narrower than it is tall.
    const FACE_BUTTON: (i16, i16) = (15, 12);
    const ITALIC_LEFT: i16 = BOLD_LEFT + FACE_BUTTON.0 + 2;
    let rows: [i16; 4] = [16, 34, 52, 70].map(|offset| STYLE_TOP + offset);
    let [font, text, outline, background] = rows;
    let swatch = |id: u16, top: i16| item(id, ItemKind::Swatch, "", (VALUE_LEFT, top + 1, SWATCH.0, SWATCH.1));
    let number = |id: u16, top: i16| item(id, ItemKind::NumberEdit, "", (NUMBER_LEFT, top + 1, 24, 12));
    vec![
        item(
            DECORATIVE_ID,
            ItemKind::GroupBox,
            "Style",
            (MARGIN, STYLE_TOP, GROUP_WIDTH, STYLE_HEIGHT),
        ),
        label("Font:", (INSIDE_LEFT, font + 3, 46, 8)),
        item(
            FONT_FAMILY,
            ItemKind::DropDownList,
            "",
            (VALUE_LEFT, font + 1, FAMILY_WIDTH, 140),
        ),
        label("Size", (SIZE_WORD_LEFT, font + 3, 18, 8)),
        item(
            FONT_SIZE,
            ItemKind::NumberEdit,
            "",
            (SIZE_LEFT, font + 1, SIZE_WIDTH, 12),
        ),
        item(
            SIZE_ARROWS,
            ItemKind::Spin {
                min: SMALLEST_FONT_PT,
                max: LARGEST_FONT_PT,
            },
            "",
            (SIZE_LEFT, font + 1, SIZE_WIDTH, 12),
        ),
        label("pt", (POINTS_LEFT, font + 3, 12, 8)),
        item(
            BOLD,
            ItemKind::Toggle(Face::Bold),
            "B",
            (BOLD_LEFT, font + 1, FACE_BUTTON.0, FACE_BUTTON.1),
        ),
        item(
            ITALIC,
            ItemKind::Toggle(Face::Italic),
            "I",
            (ITALIC_LEFT, font + 1, FACE_BUTTON.0, FACE_BUTTON.1),
        ),
        // The window's own look, in its top-right corner.
        item(
            THEME,
            ItemKind::Toggle(Face::Symbols),
            MOON,
            (INSIDE_RIGHT - FACE_BUTTON.0, font + 1, FACE_BUTTON.0, FACE_BUTTON.1),
        ),
        label("Text:", (INSIDE_LEFT, text + 3, 46, 8)),
        swatch(103, text),
        label("Outline:", (INSIDE_LEFT, outline + 3, 46, 8)),
        swatch(105, outline),
        label("width", (WORD_LEFT, outline + 3, 28, 8)),
        number(OUTLINE_WIDTH, outline),
        label("px", (UNIT_LEFT, outline + 3, 14, 8)),
        label("Background:", (INSIDE_LEFT, background + 3, 46, 8)),
        swatch(108, background),
        label("opacity", (WORD_LEFT, background + 3, 28, 8)),
        number(OPACITY, background),
        label("%", (UNIT_LEFT, background + 3, 14, 8)),
    ]
}

/// A row per line, its values after its label; then the adapter and the update interval.
fn readings_items() -> Vec<DialogItem> {
    const LABEL_EDIT_LEFT: i16 = INSIDE_LEFT + 66;
    const VALUES_LEFT: i16 = LABEL_EDIT_LEFT + 44;
    const ROW_STEP: i16 = 16;
    const FIRST_ROW: i16 = READINGS_TOP + 12;
    let adapter = FIRST_ROW + 4 * ROW_STEP + 2;
    let interval = adapter + 18;
    let mut items = vec![item(
        DECORATIVE_ID,
        ItemKind::GroupBox,
        "Readings",
        (MARGIN, READINGS_TOP, GROUP_WIDTH, READINGS_HEIGHT),
    )];
    for (row, top) in LINE_ROWS.iter().zip((0..).map(|n| FIRST_ROW + n * ROW_STEP)) {
        items.push(item(
            row.check,
            ItemKind::CheckBox,
            row.name,
            (INSIDE_LEFT, top + 1, 42, 10),
        ));
        items.push(label("label", (INSIDE_LEFT + 44, top + 2, 20, 8)));
        items.push(item(row.label, ItemKind::Edit, "", (LABEL_EDIT_LEFT, top, 40, 12)));
        let mut left = VALUES_LEFT;
        for value in VALUE_BOXES.iter().filter(|value| value.line == row.line) {
            items.push(item(
                value.id,
                ItemKind::CheckBox,
                value.text,
                (left, top + 1, value.width, 10),
            ));
            left += value.width + 4;
        }
    }
    items.extend([
        label("GPU adapter", (INSIDE_LEFT, adapter + 2, 44, 8)),
        item(
            GPU,
            ItemKind::DropDownList,
            "",
            (LABEL_EDIT_LEFT - 18, adapter, 160, 80),
        ),
        label("Update every", (INSIDE_LEFT, interval + 2, 44, 8)),
        item(INTERVAL, ItemKind::Edit, "", (LABEL_EDIT_LEFT - 18, interval, 28, 12)),
        label("s", (LABEL_EDIT_LEFT + 14, interval + 2, 10, 8)),
    ]);
    items
}

/// Closes the window, which frees the family list, the brushes, and the dialog, then trims the working set once: the
/// pages they held are idle by now, and no other point of the app's life frees this much at once.
///
/// # Errors
/// The window is closed either way; the error is the system refusing to trim.
pub(crate) fn close_settings_window(window: SettingsWindow) -> Result<(), Win32Error> {
    drop(window);
    trim_working_set()
}

#[cfg(test)]
mod tests;
