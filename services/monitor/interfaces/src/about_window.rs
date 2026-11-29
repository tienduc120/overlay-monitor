//! The About window: the app's name, version, author, and licence, with its website and privacy policy a click away.

use monitor_application::APP_NAME;
use platform_win32::Win32Error;
use platform_win32::dialog::{DECORATIVE_ID, Dialog, DialogChange, DialogItem, DialogTemplate, ItemKind};
use platform_win32::ui::MessageWindow;

pub(crate) const WEBSITE_URL: &str = "https://github.com/tienduc120/overlay-monitor";
pub(crate) const PRIVACY_URL: &str = "https://github.com/tienduc120/overlay-monitor/blob/main/PRIVACY.md";

const OK: u16 = 1;
const CANCEL: u16 = 2;
const WEBSITE: u16 = 610;
const PRIVACY: u16 = 611;

/// What the Ui does after an event of the About window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum AboutOutcome {
    Nothing,
    /// OK, Esc, or the close box.
    Close,
    /// Open this page in the browser.
    Open(&'static str),
}

/// The open About window; dropping it closes the window.
pub(crate) struct AboutWindow {
    dialog: Dialog,
}

impl AboutWindow {
    /// Opens the window in front, dark when `dark`, as the settings window would be.
    ///
    /// # Errors
    /// The dialog could not be created.
    pub(crate) fn open(window: &MessageWindow, dark: bool) -> Result<Self, Win32Error> {
        Ok(Self {
            dialog: Dialog::open_at(window, &about_template(), None, dark)?,
        })
    }

    pub(crate) fn bring_to_front(&self) {
        self.dialog.bring_to_front();
    }

    #[cfg(test)]
    pub(crate) const fn dialog(&self) -> &Dialog {
        &self.dialog
    }
}

/// What a click in the About window asks for: the window has no state an answer depends on.
pub(crate) const fn about_outcome(control: u16, change: DialogChange) -> AboutOutcome {
    match (control, change) {
        (OK | CANCEL, DialogChange::Clicked) => AboutOutcome::Close,
        (WEBSITE, DialogChange::Clicked) => AboutOutcome::Open(WEBSITE_URL),
        (PRIVACY, DialogChange::Clicked) => AboutOutcome::Open(PRIVACY_URL),
        (_, DialogChange::Clicked | DialogChange::Edited | DialogChange::Selected) => AboutOutcome::Nothing,
    }
}

const WIDTH: i16 = 230;
const MARGIN: i16 = 12;
const TEXT_WIDTH: i16 = WIDTH - 2 * MARGIN;
const BUTTON_HEIGHT: i16 = 14;
const BUTTONS_TOP: i16 = 94;

/// The window's text and buttons, top to bottom, which is also the Tab order.
pub(crate) fn about_template() -> DialogTemplate {
    let line = |text: &str, top: i16, height: i16| DialogItem {
        id: DECORATIVE_ID,
        kind: ItemKind::Label,
        text: text.to_owned(),
        x: MARGIN,
        y: top,
        width: TEXT_WIDTH,
        height,
    };
    let button = |id: u16, kind: ItemKind, text: &str, x: i16, width: i16| DialogItem {
        id,
        kind,
        text: text.to_owned(),
        x,
        y: BUTTONS_TOP,
        width,
        height: BUTTON_HEIGHT,
    };
    DialogTemplate {
        title: format!("About {APP_NAME}"),
        width: WIDTH,
        height: BUTTONS_TOP + BUTTON_HEIGHT + 7,
        items: vec![
            DialogItem {
                kind: ItemKind::Heading,
                ..line(APP_NAME, 10, 14)
            },
            line(&format!("Version {}", env!("CARGO_PKG_VERSION")), 28, 8),
            line("\u{a9} 2026 Tien Duc", 40, 8),
            line(
                "Shows FPS and CPU, GPU, and memory load and temperature over your desktop and games.",
                56,
                16,
            ),
            line("Free and open source under the MIT License.", 76, 8),
            button(WEBSITE, ItemKind::Button, "Website", MARGIN, 50),
            button(PRIVACY, ItemKind::Button, "Privacy policy", MARGIN + 54, 60),
            button(OK, ItemKind::DefaultButton, "OK", WIDTH - MARGIN - 50, 50),
        ],
    }
}

#[cfg(test)]
mod tests;
