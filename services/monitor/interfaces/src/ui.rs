//! What the tray icon and the menus do to the overlay: a pure state machine, and the glue that applies its actions.

use std::fmt;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::time::{Duration, Instant};

use monitor_application::{
    DriverStatus, Elevation, OverlayFrame, OverlayStyle, ReadingReport, SamplerControl, Settings, SettingsStore,
    StartedAs, StartupTask, SystemInfo, SystemSettings, blank_frame, diagnostics_report, overlay_style,
};
use platform_win32::Win32Error;
use platform_win32::dialog::{DialogChange, can_be_dark};
use platform_win32::foreground::ForegroundWindow;
use platform_win32::menu::{MenuItem, show_popup_menu};
use platform_win32::shell::open_url;
use platform_win32::tray::TrayIcon;
use platform_win32::ui::{Flow, MessageWindow, UiEvent};

use crate::OverlayView;
use crate::about_window::{AboutOutcome, AboutWindow, about_outcome};
use crate::settings_editor::ShortcutSlot;
use crate::settings_window::{
    PAWNIO_URL, SettingsWindow, WindowOutcome, close_settings_window, keep_live_view_state, opens_dark,
    windows_app_theme,
};
use crate::shortcuts::ShortcutTaken;
use crate::shortcuts::{LOCK_HOTKEY, SHOW_HIDE_HOTKEY, Shortcuts};

const SHOW_OVERLAY: u16 = 1;
const EXIT: u16 = 2;
const LOCK: u16 = 3;
const SETTINGS: u16 = 4;
const COPY_DIAGNOSTICS: u16 = 5;
const RUN_AS_ADMINISTRATOR: u16 = 6;
const ABOUT: u16 = 7;
/// A sampler busy in a slow read still answers within this; a longer wait would freeze the menu.
const REPORT_WAIT: Duration = Duration::from_secs(2);
/// One healthy sample may wait 500 ms for each of two hardware locks, longer than three intervals of 0.25 s.
const STALL_GRACE: Duration = Duration::from_secs(1);

/// Whether the overlay is shown and whether it is locked in place, the facts the events and commands depend on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UiState {
    pub visible: bool,
    /// A locked overlay lets clicks through, so it cannot be dragged.
    pub locked: bool,
}

/// What the UI thread must do next, in order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    ShowOverlay,
    HideOverlay,
    ShowMenu {
        x: i32,
        y: i32,
    },
    DrawLatest,
    /// Store where the overlay is now in the settings, and save them.
    RememberPosition,
    /// Lock or unlock the overlay: clicks pass through while it is locked, and its style follows.
    SetLocked(bool),
    /// Store whether the overlay is shown and locked in the settings, and save them.
    SaveSettings,
    ReaddTrayIcon,
    /// Blank the overlay when the sampler has gone quiet.
    CheckStalled,
    /// Open the settings window, or bring the open one to the front.
    OpenSettings,
    /// Put the diagnostics report on the clipboard.
    CopyDiagnostics,
    /// Turn Run as administrator on or off, as the menu entry does.
    ToggleAdministrator,
    /// Open the About window, or bring the open one to the front.
    OpenAbout,
    Exit,
}

impl UiState {
    pub fn on_event(&mut self, event: UiEvent) -> Vec<Action> {
        match event {
            UiEvent::TrayClick | UiEvent::Hotkey { id: SHOW_HIDE_HOTKEY } => self.toggle(),
            UiEvent::TrayMenu { x, y } | UiEvent::OverlayMenu { x, y } => vec![Action::ShowMenu { x, y }],
            UiEvent::OverlayMoved => vec![Action::RememberPosition],
            UiEvent::Hotkey { id: LOCK_HOTKEY } => self.toggle_lock(),
            UiEvent::Wake if self.visible => vec![Action::DrawLatest],
            UiEvent::Tick if self.visible => vec![Action::CheckStalled],
            UiEvent::Hotkey { .. } | UiEvent::Wake | UiEvent::Tick | UiEvent::Dialog { .. } => Vec::new(),
            UiEvent::TaskbarRestarted => vec![Action::ReaddTrayIcon],
            UiEvent::SessionEnding => vec![Action::Exit],
        }
    }

    pub fn on_command(&mut self, id: u16) -> Vec<Action> {
        match id {
            SHOW_OVERLAY => self.toggle(),
            LOCK => self.toggle_lock(),
            SETTINGS => vec![Action::OpenSettings],
            COPY_DIAGNOSTICS => vec![Action::CopyDiagnostics],
            RUN_AS_ADMINISTRATOR => vec![Action::ToggleAdministrator],
            ABOUT => vec![Action::OpenAbout],
            EXIT => vec![Action::Exit],
            _ => Vec::new(),
        }
    }

    /// The style changes with the lock, so the newest frame is drawn again in it.
    fn toggle_lock(&mut self) -> Vec<Action> {
        self.locked = !self.locked;
        vec![Action::SetLocked(self.locked), Action::DrawLatest, Action::SaveSettings]
    }

    /// A shown overlay may be showing a stale frame, so showing it draws the newest one at once.
    fn toggle(&mut self) -> Vec<Action> {
        self.visible = !self.visible;
        if self.visible {
            vec![Action::ShowOverlay, Action::DrawLatest, Action::SaveSettings]
        } else {
            vec![Action::HideOverlay, Action::SaveSettings]
        }
    }
}

/// How the menu shows Run as administrator: ticked or not, and whether it can be changed, which a build that always
/// asks for administrator does not allow.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AdminEntry {
    pub on: bool,
    pub changeable: bool,
}

/// The menu both the tray icon and the overlay open.
pub fn menu_items(state: UiState, admin: AdminEntry) -> Vec<MenuItem> {
    let entry = |id: u16, text: &str, checked: bool| MenuItem {
        id,
        text: String::from(text),
        checked,
        enabled: true,
    };
    vec![
        entry(SHOW_OVERLAY, "Show overlay", state.visible),
        entry(LOCK, "Lock position", state.locked),
        MenuItem {
            enabled: admin.changeable,
            ..entry(RUN_AS_ADMINISTRATOR, "Run as administrator", admin.on)
        },
        entry(SETTINGS, "Settings\u{2026}", false),
        entry(COPY_DIAGNOSTICS, "Copy diagnostics", false),
        entry(ABOUT, "About\u{2026}", false),
        entry(EXIT, "Exit", false),
    ]
}

/// The sampler's readings, or the one line that says it was silent.
pub(crate) fn readings_or_silence(answer: Result<Vec<ReadingReport>, RecvTimeoutError>) -> Vec<ReadingReport> {
    answer.unwrap_or_else(|_silent| {
        vec![ReadingReport {
            reading: "Sampler",
            outcome: String::from("did not answer within 2 s"),
            details: None,
        }]
    })
}

/// Whether the window that was in front before the menu opened gets the focus back, given what was chosen (`None`
/// when the menu was dismissed). Settings… and About… keep it, for the window each opens in front.
pub fn restore_focus_after(command: Option<u16>) -> bool {
    !matches!(command, Some(SETTINGS | ABOUT))
}

/// Whether more than three update intervals and `STALL_GRACE` passed since the last frame, so the numbers on screen
/// are old.
pub(crate) fn frames_stalled(last_frame: Instant, now: Instant, interval: Duration) -> bool {
    now.saturating_duration_since(last_frame) > interval.saturating_mul(3).saturating_add(STALL_GRACE)
}

/// Whether the tray icon should show: as the settings say, except that it shows while the show/hide shortcut is not
/// available, since a hidden overlay comes back only from the tray menu or by that shortcut.
fn tray_wanted(settings: &Settings, shortcuts: &Shortcuts) -> bool {
    if settings.system.show_tray_icon {
        return true;
    }
    let forced = !shortcuts.show_hide_registered();
    if forced {
        tracing::warn!("the show/hide shortcut is not available, so the tray icon shows");
    }
    forced
}

/// An error and each cause under it, joined as one line.
fn error_chain(error: &(dyn std::error::Error + 'static)) -> String {
    let mut texts = vec![error.to_string()];
    let mut cause = error.source();
    while let Some(next) = cause {
        texts.push(next.to_string());
        cause = next.source();
    }
    texts.join(": ")
}

/// Remembers the last failure of one kind of operation, so a failure that repeats every frame is logged once.
#[derive(Debug, Default)]
struct ErrorLog {
    last: Option<i32>,
}

impl ErrorLog {
    /// Whether this outcome is worth a log line: `failure` is the error code, or `None` for success. A different
    /// code is news, the same one again is not, and a success makes the next failure news again.
    fn is_new(&mut self, failure: Option<i32>) -> bool {
        let news = failure.is_some() && failure != self.last;
        self.last = failure;
        news
    }
}

/// Puts text on the clipboard for the window that owns it. The app passes the system clipboard; a test records the
/// text instead, so a test run never replaces what the user copied.
pub type Clipboard = Box<dyn Fn(&MessageWindow, &str) -> Result<(), Win32Error>>;

/// What the UI thread is built from: the windows, the sampler's two channels, and the settings it starts from and
/// saves into.
pub struct UiParts {
    pub view: OverlayView,
    pub tray: TrayIcon,
    pub frames: Receiver<OverlayFrame>,
    pub sampler: Sender<SamplerControl>,
    pub settings: Settings,
    pub store: Box<dyn SettingsStore>,
    /// The GPU adapters the settings window offers, in the order Windows lists them.
    pub gpu_names: Vec<String>,
    /// Creates, changes, or removes the task that starts the app at sign-in or as administrator.
    pub startup: Box<dyn StartupTask>,
    /// Whether this build asks for administrator by itself or leaves it to the user.
    pub elevation: Elevation,
    /// How this copy was started, which decides whether turning administrator on hands off to the task.
    pub started: StartedAs,
    /// Says whether `PawnIO` is installed, each time the settings window opens.
    pub driver: Box<dyn DriverStatus>,
    /// Says what this machine is, when the diagnostics are copied.
    pub system: Box<dyn SystemInfo>,
    /// Where the diagnostics are copied to.
    pub clipboard: Clipboard,
}

impl fmt::Debug for UiParts {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("UiParts")
            .field("settings", &self.settings)
            .finish_non_exhaustive()
    }
}

/// The UI thread's state: the overlay, the tray icon, the sampler's frames, and the settings.
pub struct Ui {
    state: UiState,
    // The tray icon goes before the window that owns it, and the caller drops the window after the `Ui`.
    tray: TrayIcon,
    view: OverlayView,
    frames: Receiver<OverlayFrame>,
    /// Carries settings changes to the sampler; dropping the `Ui` drops it, which tells the sampler to stop.
    sampler: Sender<SamplerControl>,
    /// Held so the shortcuts stay registered until the `Ui` is dropped; the settings window lets them rest meanwhile.
    shortcuts: Shortcuts,
    settings: Settings,
    store: Box<dyn SettingsStore>,
    style: OverlayStyle,
    /// The newest frame received, drawn again when the overlay is shown or the style changes.
    latest: Option<OverlayFrame>,
    /// When a frame last arrived, for the stall check.
    last_frame: Instant,
    draw_errors: ErrorLog,
    tray_errors: ErrorLog,
    /// Whether the tray icon should be in the notification area, so an Explorer restart brings back only a shown one.
    tray_wanted: bool,
    gpu_names: Vec<String>,
    startup: Box<dyn StartupTask>,
    elevation: Elevation,
    started: StartedAs,
    /// Set when the app should close and start its task once the loop has ended.
    hand_off: bool,
    driver: Box<dyn DriverStatus>,
    system: Box<dyn SystemInfo>,
    clipboard: Clipboard,
    settings_window: Option<SettingsWindow>,
    about_window: Option<AboutWindow>,
}

impl fmt::Debug for Ui {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Ui")
            .field("state", &self.state)
            .field("settings", &self.settings)
            .finish_non_exhaustive()
    }
}

impl Ui {
    /// Registers the shortcuts, places the overlay where the settings say, styles it by them, locks it and shows or
    /// hides it as they say.
    pub fn new(window: &MessageWindow, parts: UiParts) -> Self {
        let UiParts {
            view,
            tray,
            frames,
            sampler,
            mut settings,
            store,
            gpu_names,
            startup,
            elevation,
            started,
            driver,
            system,
            clipboard,
        } = parts;
        let shortcuts = Shortcuts::register(window, &settings);
        // A locked overlay can only be unlocked from the tray menu or by its shortcut; without the shortcut it starts
        // unlocked, so it can always be grabbed.
        let lock_dropped = settings.locked && !shortcuts.lock_unlock_registered();
        if lock_dropped {
            tracing::warn!("the lock shortcut is not available, so the overlay starts unlocked");
            settings.locked = false;
        }
        let tray_wanted = tray_wanted(&settings, &shortcuts);
        view.place(settings.position.as_ref());
        view.set_click_through(settings.locked);
        if settings.visible {
            view.show();
        } else {
            view.hide();
        }
        let mut ui = Self {
            state: UiState {
                visible: settings.visible,
                locked: settings.locked,
            },
            tray,
            view,
            frames,
            sampler,
            shortcuts,
            style: overlay_style(&settings),
            settings,
            store,
            latest: None,
            last_frame: Instant::now(),
            draw_errors: ErrorLog::default(),
            tray_errors: ErrorLog::default(),
            tray_wanted,
            gpu_names,
            startup,
            elevation,
            started,
            hand_off: false,
            driver,
            system,
            clipboard,
            settings_window: None,
            about_window: None,
        };
        if lock_dropped {
            ui.save_settings();
        }
        // The shell may not be ready at startup; the icon then comes with the taskbar.
        if ui.tray_wanted
            && let Err(error) = ui.tray.readd()
        {
            tracing::info!(?error, "the tray icon is not added yet; it comes with the taskbar");
        }
        if let Err(error) = window.set_tick(ui.settings.update_interval) {
            tracing::warn!(
                ?error,
                "a stalled sampler will not blank the overlay, as the timer could not be set"
            );
        }
        ui
    }

    pub fn handle(&mut self, window: &MessageWindow, event: UiEvent) -> Flow {
        // Whether or not the overlay is shown, so frames sent while it is hidden do not pile up.
        if event == UiEvent::Wake {
            self.take_frames();
        }
        if let UiEvent::Dialog { control, change } = event {
            // The settings window is greyed while About is open, so an event then is About's.
            if self.about_window.is_some() {
                self.on_about_event(control, change);
            } else {
                self.on_settings_event(window, control, change);
            }
            return if self.hand_off { Flow::Exit } else { Flow::Continue };
        }
        let actions = self.state.on_event(event);
        self.apply(window, actions)
    }

    fn apply(&mut self, window: &MessageWindow, actions: Vec<Action>) -> Flow {
        for action in actions {
            if self.apply_one(window, action) == Flow::Exit {
                return Flow::Exit;
            }
        }
        Flow::Continue
    }

    fn apply_one(&mut self, window: &MessageWindow, action: Action) -> Flow {
        match action {
            Action::ShowOverlay => self.view.show(),
            Action::HideOverlay => self.view.hide(),
            Action::DrawLatest => self.draw_latest(),
            Action::ReaddTrayIcon => self.readd_tray_icon(),
            Action::CheckStalled => self.check_stalled(),
            Action::RememberPosition => self.remember_position(),
            Action::SaveSettings => self.save_settings(),
            Action::SetLocked(locked) => self.set_locked(locked),
            Action::OpenSettings => self.open_settings(window),
            Action::CopyDiagnostics => self.copy_diagnostics(window),
            Action::ShowMenu { x, y } => return self.choose_from_menu(window, x, y),
            Action::ToggleAdministrator => return self.toggle_administrator(),
            Action::OpenAbout => self.open_about(window),
            Action::Exit => {
                self.remember_settings_window();
                return Flow::Exit;
            }
        }
        Flow::Continue
    }

    /// Shows the menu and applies the command chosen from it, if any. Whatever window the user was in goes back in
    /// front once it closes, because showing the menu made this app's hidden window the foreground.
    fn choose_from_menu(&mut self, window: &MessageWindow, x: i32, y: i32) -> Flow {
        let items = menu_items(self.state, self.admin_entry());
        let before = ForegroundWindow::current();
        let choice = show_popup_menu(window, &items, x, y);
        if restore_focus_after(choice)
            && let Some(before) = before
        {
            // A window that closed meanwhile, or a refusal, leaves the focus where Windows put it.
            before.restore();
        }
        match choice {
            Some(id) => {
                let followed = self.state.on_command(id);
                self.apply(window, followed)
            }
            None => Flow::Continue,
        }
    }

    fn set_locked(&mut self, locked: bool) {
        self.settings.locked = locked;
        self.view.set_click_through(locked);
        self.style = overlay_style(&self.settings);
    }

    /// Keeps the place the overlay was dragged to. A position Windows cannot report leaves the saved one as it was.
    fn remember_position(&mut self) {
        if let Some(position) = self.view.position() {
            self.settings.position = Some(position);
        }
        self.save_settings();
    }

    /// A failed save is logged and the app carries on with what it has in memory. While the settings window is open,
    /// its previews are not kept yet, so the save holds the settings it opened with and only the overlay's own state.
    fn save_settings(&mut self) {
        self.settings.visible = self.state.visible;
        self.settings.locked = self.state.locked;
        let kept = self.settings_window.as_ref().map_or_else(
            || self.settings.clone(),
            |open| keep_live_view_state(open.original().clone(), &self.settings),
        );
        if let Err(error) = self.store.save(&kept) {
            tracing::warn!(?error, "the settings could not be saved");
        }
    }

    /// Asks the sampler for its readings, joins them with the machine's facts, and copies the text. A failure is
    /// logged; there is nothing else to do with it.
    fn copy_diagnostics(&self, window: &MessageWindow) {
        let (reply, answer) = channel();
        let readings = match self.sampler.send(SamplerControl::Report(reply)) {
            Ok(()) => readings_or_silence(answer.recv_timeout(REPORT_WAIT)),
            Err(_gone) => readings_or_silence(Err(RecvTimeoutError::Disconnected)),
        };
        let report = diagnostics_report(&self.system.facts(), &readings);
        if let Err(error) = (self.clipboard)(window, &report) {
            tracing::warn!(?error, "the diagnostics could not be copied to the clipboard");
        }
    }

    /// Opens the About window in the settings window's look, in front of it and greying it, or brings the open About
    /// window to the front.
    fn open_about(&mut self, window: &MessageWindow) {
        if let Some(open) = &self.about_window {
            open.bring_to_front();
            return;
        }
        let dark = self.settings_window.as_ref().map_or_else(
            || opens_dark(self.settings.settings_theme, windows_app_theme(), can_be_dark()),
            SettingsWindow::is_dark,
        );
        match AboutWindow::open(window, dark) {
            Ok(opened) => {
                if let Some(settings) = &self.settings_window {
                    settings.set_usable(false);
                }
                self.about_window = Some(opened);
            }
            Err(error) => tracing::warn!(?error, "the About window could not be opened"),
        }
    }

    fn on_about_event(&mut self, control: u16, change: DialogChange) {
        if self.about_window.is_none() {
            return;
        }
        match about_outcome(control, change) {
            AboutOutcome::Nothing => {}
            AboutOutcome::Close => self.close_about(),
            AboutOutcome::Open(url) => {
                if let Err(error) = open_url(url) {
                    tracing::warn!(?error, url, "a page of the About window could not be opened");
                }
            }
        }
    }

    /// Closes the About window and gives the settings window, if open, back to the user.
    fn close_about(&mut self) {
        self.about_window = None;
        if let Some(settings) = &self.settings_window {
            settings.set_usable(true);
            settings.bring_to_front();
        }
    }

    fn open_settings(&mut self, window: &MessageWindow) {
        if let Some(open) = &self.settings_window {
            open.bring_to_front();
            return;
        }
        let driver = self.driver.pawnio();
        match SettingsWindow::open(
            window,
            &self.settings,
            &self.gpu_names,
            &driver,
            self.elevation,
            windows_app_theme(),
        ) {
            Ok(opened) => {
                // The shortcut fields can only capture a combination nobody holds, this app included.
                self.shortcuts.suspend();
                self.settings_window = Some(opened);
            }
            Err(error) => tracing::warn!(?error, "the settings window could not be opened"),
        }
    }

    /// Keeps where the open settings window is, before the app exits with it open. The save holds the settings it
    /// opened with, so its previews are not kept.
    fn remember_settings_window(&mut self) {
        let Some(place) = self.settings_window.as_ref().and_then(SettingsWindow::place) else {
            return;
        };
        self.settings.settings_window = Some(place);
        self.save_settings();
    }

    /// Closes the settings window, if one is open, remembering where it was so it opens there next time, and gives its
    /// memory back.
    fn close_settings_window(&mut self) {
        let Some(open) = self.settings_window.take() else {
            return;
        };
        if let Some(place) = open.place() {
            self.settings.settings_window = Some(place);
        }
        if let Err(error) = close_settings_window(open) {
            tracing::warn!(
                ?error,
                "the working set was not trimmed after the settings window closed"
            );
        }
    }

    /// OK keeps and saves the edited settings; Cancel goes back to the ones the window opened with and saves only where
    /// the window was. Either closes the window first, so the save sees no window open.
    fn on_settings_event(&mut self, window: &MessageWindow, control: u16, change: DialogChange) {
        let Some(open) = self.settings_window.as_mut() else {
            return;
        };
        match open.on_event(control, change) {
            WindowOutcome::Nothing => {}
            WindowOutcome::Preview(edited) => self.follow(window, edited),
            WindowOutcome::Finished(edited) => self.finish_settings(window, &edited),
            WindowOutcome::Cancelled(original) => {
                self.close_settings_window();
                self.restore_shortcuts(window);
                self.follow(window, original);
                self.save_settings();
            }
            WindowOutcome::InstallPawnio => {
                if let Err(error) = open_url(PAWNIO_URL) {
                    tracing::warn!(?error, "the PawnIO page could not be opened");
                }
            }
            WindowOutcome::Theme(theme) => {
                // A look of the window, not an edit: kept at once, whether the window then ends with OK or Cancel.
                self.settings.settings_theme = Some(theme);
                self.save_settings();
            }
            WindowOutcome::About => self.open_about(window),
        }
    }

    /// OK: the shortcuts and the start with Windows must be accepted before the window closes and the settings are
    /// kept. A refusal is shown in the window, which stays open with the old value back in place.
    fn finish_settings(&mut self, window: &MessageWindow, edited: &Settings) {
        let Some(original) = self.settings_window.as_ref().map(|open| open.original().clone()) else {
            return;
        };
        let shortcuts_changed = edited.show_hide != original.show_hide || edited.lock_unlock != original.lock_unlock;
        if shortcuts_changed && let Err(taken) = self.shortcuts.replace(window, edited) {
            self.refuse_shortcut(taken, &original);
            return;
        }
        if let Err(problem) = self.change_startup_task(original.system, edited.system) {
            // The window stays open, so the shortcuts rest again.
            self.shortcuts.suspend();
            if let Some(open) = self.settings_window.as_mut() {
                open.restore_startup(original.system);
                open.show_problem(&problem);
            }
            return;
        }
        // Administrator just turned on in a copy that is not elevated: the task now runs the app as administrator.
        self.hand_off =
            !original.system.run_as_administrator && self.elevation.hands_off_to_task(edited.system, self.started);
        self.close_settings_window();
        if !shortcuts_changed {
            self.restore_shortcuts(window);
        }
        self.settings.show_hide = edited.show_hide;
        self.settings.lock_unlock = edited.lock_unlock;
        let tray_changed = self.settings.system.show_tray_icon != edited.system.show_tray_icon;
        self.settings.system = edited.system;
        if tray_changed {
            self.place_tray_icon();
        }
        self.follow(window, edited.clone());
        self.save_settings();
    }

    /// How the menu shows Run as administrator: always ticked and fixed in a build that always asks for it.
    fn admin_entry(&self) -> AdminEntry {
        let chosen = self.elevation == Elevation::Chosen;
        AdminEntry {
            on: !chosen || self.settings.system.run_as_administrator,
            changeable: chosen,
        }
    }

    /// The menu's Run as administrator: changes the task as the settings window's OK would, with one prompt when it
    /// needs one, and asks to hand off to the task when it was just turned on. While the settings window is open it is
    /// brought to the front instead, since it holds its own copy of the choice.
    fn toggle_administrator(&mut self) -> Flow {
        if self.elevation == Elevation::Always {
            return Flow::Continue;
        }
        if let Some(open) = &self.settings_window {
            open.bring_to_front();
            return Flow::Continue;
        }
        let original = self.settings.system;
        let edited = SystemSettings {
            run_as_administrator: !original.run_as_administrator,
            ..original
        };
        if let Err(problem) = self.change_startup_task(original, edited) {
            tracing::warn!(problem, "run as administrator was not changed");
            return Flow::Continue;
        }
        self.settings.system = edited;
        self.save_settings();
        self.hand_off = edited.run_as_administrator && self.elevation.hands_off_to_task(edited, self.started);
        if self.hand_off { Flow::Exit } else { Flow::Continue }
    }

    /// Changes the Task Scheduler task when the start-up choices call for a different one, or says why it could not,
    /// in words for the settings window.
    fn change_startup_task(&self, original: SystemSettings, edited: SystemSettings) -> Result<(), String> {
        let from = self.elevation.task_plan(original);
        let to = self.elevation.task_plan(edited);
        if from == to {
            return Ok(());
        }
        self.startup.set(from, to).map_err(|error| {
            let choice = if original.run_as_administrator == edited.run_as_administrator {
                "Start with Windows"
            } else {
                "Run as administrator"
            };
            format!("{choice}: {}", error_chain(error.0.as_ref()))
        })
    }

    /// Whether the app should close and start its task, which runs it as administrator, once the loop has ended.
    pub const fn hands_off(&self) -> bool {
        self.hand_off
    }

    /// Adds or removes the tray icon as the settings and the shortcuts now say.
    fn place_tray_icon(&mut self) {
        self.tray_wanted = tray_wanted(&self.settings, &self.shortcuts);
        if self.tray_wanted {
            self.readd_tray_icon();
        } else {
            self.tray.remove();
        }
    }

    fn refuse_shortcut(&mut self, taken: ShortcutTaken, original: &Settings) {
        let old = match taken.slot {
            ShortcutSlot::ShowHide => original.show_hide,
            ShortcutSlot::LockUnlock => original.lock_unlock,
        };
        if let Some(open) = self.settings_window.as_mut() {
            open.restore_shortcut(taken.slot, old);
            open.show_problem(&format!(
                "{} is already used by another app; keeping {old}.",
                taken.keys
            ));
        }
    }

    /// Registers the shortcuts the settings name, once nothing holds them.
    fn restore_shortcuts(&mut self, window: &MessageWindow) {
        self.shortcuts.suspend();
        self.shortcuts = Shortcuts::register(window, &self.settings);
    }

    /// Draws, samples, and checks for a stall by `settings`, keeping the overlay where and as it is now.
    fn follow(&mut self, window: &MessageWindow, settings: Settings) {
        let next = keep_live_view_state(settings, &self.settings);
        if next == self.settings {
            return;
        }
        self.settings = next;
        self.style = overlay_style(&self.settings);
        if self.sampler.send(SamplerControl::Apply(self.settings.clone())).is_err() {
            tracing::warn!("the sampler has stopped, so the overlay keeps its last lines");
        }
        if let Err(error) = window.set_tick(self.settings.update_interval) {
            tracing::warn!(?error, "the stall check keeps its old interval");
        }
        self.draw_latest();
    }

    fn readd_tray_icon(&mut self) {
        if !self.tray_wanted {
            return;
        }
        // The icon may still be there, or the shell not ready yet; the next restart notice tries again.
        let failure = self.tray.readd().err();
        if self.tray_errors.is_new(failure.as_ref().map(|e| e.code().0)) {
            tracing::warn!(error = ?failure, "the tray icon could not be added again");
        }
    }

    /// Moves what the sampler sent into `latest`, keeping only the newest so the channel never grows.
    fn take_frames(&mut self) {
        if let Some(newest) = self.frames.try_iter().last() {
            self.latest = Some(newest);
            self.last_frame = Instant::now();
        }
    }

    /// A sampler that stopped delivering must not leave old numbers looking current. The dashes stay as the latest
    /// frame until a real one arrives, so a redraw (lock, show) keeps them.
    fn check_stalled(&mut self) {
        // After a menu, a picker, or the diagnostics wait, frames may be queued that no wake has taken yet.
        self.take_frames();
        if !frames_stalled(self.last_frame, Instant::now(), self.settings.update_interval) {
            return;
        }
        let blank = blank_frame(&self.settings);
        if self.latest.as_ref() != Some(&blank) {
            self.latest = Some(blank);
            self.draw_latest();
        }
    }

    fn draw_latest(&mut self) {
        self.take_frames();
        let Some(frame) = &self.latest else { return };
        // A missing font or a failed present keeps the old picture; the next frame tries again.
        let failure = self.view.show_frame(frame, &self.style).err();
        if self.draw_errors.is_new(failure.as_ref().map(|e| e.code().0)) {
            tracing::warn!(error = ?failure, "the overlay could not draw its frame");
        }
    }
}

#[cfg(test)]
mod tests;
