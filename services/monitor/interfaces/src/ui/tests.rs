use std::cell::RefCell;
use std::rc::Rc;
use std::sync::mpsc::{RecvTimeoutError, TryRecvError, channel};
use std::time::{Duration, Instant};

use monitor_application::testing::{FakeDriverStatus, FakeStartupTask, FakeSystemInfo, MemoryStore};
use monitor_application::{
    Elevation, OverlayFrame, PawnIoStatus, ReadingReport, SamplerControl, Settings, ShortcutKeys, StartedAs,
    SystemFacts, SystemSettings, TaskPlan, Theme, WindowPlace, overlay_style,
};
use platform_win32::dialog::{Dialog, DialogChange};
use platform_win32::hotkey::{Hotkey, HotkeyError};
use platform_win32::icon::Icon;
use platform_win32::overlay::OverlayWindow;
use platform_win32::placement::monitors;
use platform_win32::quiet::stay_on_visible_desktop;
use platform_win32::tray::TrayIcon;
use platform_win32::ui::{Flow, MessageWindow, UiEvent};

use crate::{OverlayView, hotkey_keys};

use super::{
    ABOUT, Action, AdminEntry, COPY_DIAGNOSTICS, ErrorLog, LOCK_HOTKEY, SETTINGS, SHOW_HIDE_HOTKEY, Ui, UiParts,
    UiState, frames_stalled, menu_items, readings_or_silence, restore_focus_after,
};

const SIGN_IN: TaskPlan = TaskPlan {
    at_sign_in: true,
    highest: false,
};
const ADMIN: TaskPlan = TaskPlan {
    at_sign_in: false,
    highest: true,
};

#[test]
fn a_tray_click_toggles_and_saves() {
    let mut s = UiState {
        visible: true,
        locked: false,
    };
    assert_eq!(
        s.on_event(UiEvent::TrayClick),
        vec![Action::HideOverlay, Action::SaveSettings]
    );
    assert_eq!(
        s.on_event(UiEvent::TrayClick),
        vec![Action::ShowOverlay, Action::DrawLatest, Action::SaveSettings]
    );
}

#[test]
fn a_finished_drag_asks_to_remember_the_position() {
    let mut s = UiState {
        visible: true,
        locked: false,
    };
    assert_eq!(s.on_event(UiEvent::OverlayMoved), vec![Action::RememberPosition]);
}

#[test]
fn both_menus_open_at_the_pointer() {
    let mut s = UiState {
        visible: true,
        locked: false,
    };
    assert_eq!(
        s.on_event(UiEvent::TrayMenu { x: 5, y: 6 }),
        vec![Action::ShowMenu { x: 5, y: 6 }]
    );
    assert_eq!(
        s.on_event(UiEvent::OverlayMenu { x: 7, y: 8 }),
        vec![Action::ShowMenu { x: 7, y: 8 }]
    );
}

#[test]
fn the_menu_offers_settings() {
    let items = menu_items(
        &UiState {
            visible: true,
            locked: false,
        },
        AdminEntry {
            on: false,
            changeable: true,
        },
    );
    assert_eq!(
        items
            .iter()
            .map(|i| (i.id, i.text.as_str(), i.checked))
            .collect::<Vec<_>>(),
        vec![
            (1, "Show overlay", true),
            (3, "Lock position", false),
            (6, "Run as administrator", false),
            (4, "Settings\u{2026}", false),
            (5, "Copy diagnostics", false),
            (7, "About\u{2026}", false),
            (2, "Exit", false)
        ]
    );
}

#[test]
fn menu_commands_toggle_and_exit() {
    let mut s = UiState {
        visible: false,
        locked: false,
    };
    assert_eq!(
        s.on_command(1),
        vec![Action::ShowOverlay, Action::DrawLatest, Action::SaveSettings]
    );
    assert_eq!(s.on_command(2), vec![Action::Exit]);
}

#[test]
fn a_wake_draws_only_while_visible() {
    assert_eq!(
        UiState {
            visible: true,
            locked: false
        }
        .on_event(UiEvent::Wake),
        vec![Action::DrawLatest]
    );
    assert_eq!(
        UiState {
            visible: false,
            locked: false
        }
        .on_event(UiEvent::Wake),
        Vec::<Action>::new()
    );
}

#[test]
fn the_tray_icon_comes_back_after_explorer_restarts() {
    assert_eq!(
        UiState {
            visible: true,
            locked: false
        }
        .on_event(UiEvent::TaskbarRestarted),
        vec![Action::ReaddTrayIcon]
    );
}

#[test]
fn a_dialog_event_without_an_open_dialog_does_nothing() {
    let event = UiEvent::Dialog {
        control: 1,
        change: DialogChange::Clicked,
    };

    assert_eq!(
        UiState {
            visible: true,
            locked: false
        }
        .on_event(event),
        Vec::<Action>::new()
    );
}

#[test]
fn an_unknown_menu_command_does_nothing() {
    assert_eq!(
        UiState {
            visible: true,
            locked: false
        }
        .on_command(99),
        Vec::<Action>::new()
    );
}

#[test]
fn the_menu_command_for_the_overlay_hides_it_while_visible() {
    let mut s = UiState {
        visible: true,
        locked: false,
    };
    assert_eq!(s.on_command(1), vec![Action::HideOverlay, Action::SaveSettings]);
    assert!(!s.visible, "the state must follow the overlay");
}

#[test]
fn a_failure_that_repeats_is_logged_once() {
    let mut log = ErrorLog::default();

    let seen = [Some(5), Some(5), Some(5)].map(|failure| log.is_new(failure));

    assert_eq!(seen, [true, false, false]);
}

#[test]
fn a_different_failure_is_new_and_so_is_one_after_a_success() {
    let mut log = ErrorLog::default();

    let seen = [Some(5), Some(6), None, Some(6)].map(|failure| log.is_new(failure));

    assert_eq!(seen, [true, true, false, true]);
}

/// A UI over hidden windows, a store the test keeps a handle to, and the sampler's end of the control channel.
struct Rig {
    window: MessageWindow,
    ui: Ui,
    store: MemoryStore,
    startup: FakeStartupTask,
    frames: std::sync::mpsc::Sender<OverlayFrame>,
    controls: std::sync::mpsc::Receiver<SamplerControl>,
    /// What the UI put on its clipboard, which in a test never is the system one.
    copied: Rc<RefCell<Vec<String>>>,
}

fn rig(settings: Settings, store: MemoryStore) -> Rig {
    rig_on(MessageWindow::create().unwrap(), settings, store)
}

/// `settings` with Ctrl+Alt+F20 and Ctrl+Alt+F21 in place of the real Ctrl+Shift+O and Ctrl+Shift+L: a test must never
/// take those from the user's running app, or hold them while it starts. No other test uses these two.
fn without_the_real_shortcuts(settings: Settings) -> Settings {
    let real = Settings::default();
    let stand_in = |keys: ShortcutKeys, key: u8| {
        if keys == real.show_hide || keys == real.lock_unlock {
            plain(key)
        } else {
            keys
        }
    };
    Settings {
        show_hide: stand_in(settings.show_hide, F20),
        lock_unlock: stand_in(settings.lock_unlock, F21),
        ..settings
    }
}

#[test]
fn a_rig_never_takes_the_real_shortcuts() {
    let real = Settings::default();

    let used = without_the_real_shortcuts(real.clone());

    for keys in [used.show_hide, used.lock_unlock] {
        assert!(keys != real.show_hide && keys != real.lock_unlock, "{keys}");
    }
}

fn rig_on(window: MessageWindow, settings: Settings, store: MemoryStore) -> Rig {
    let settings = without_the_real_shortcuts(settings);
    let overlay = OverlayWindow::create(window.sink()).unwrap();
    let image = Icon::stock().unwrap();
    let tray = TrayIcon::create(&window, "Overlay Monitor test", &image);
    let (frames, received) = channel();
    let (sampler, controls) = channel();
    let startup = FakeStartupTask::default();
    let copied = Rc::new(RefCell::new(Vec::new()));
    let record = Rc::clone(&copied);
    let ui = Ui::new(
        &window,
        UiParts {
            view: OverlayView::new(overlay),
            tray,
            frames: received,
            sampler,
            settings,
            store: Box::new(store.clone()),
            gpu_names: vec!["First GPU".to_owned(), "Second GPU".to_owned()],
            startup: Box::new(startup.clone()),
            elevation: Elevation::Chosen,
            started: StartedAs {
                elevated: false,
                by_task: false,
            },
            driver: Box::new(FakeDriverStatus(PawnIoStatus::NotInstalled)),
            system: Box::new(FakeSystemInfo(facts())),
            clipboard: Box::new(move |_owner, text| {
                record.borrow_mut().push(text.to_owned());
                Ok(())
            }),
        },
    );
    Rig {
        window,
        ui,
        store,
        startup,
        frames,
        controls,
        copied,
    }
}

#[test]
fn frames_that_arrive_while_the_overlay_is_hidden_are_kept_only_as_the_newest() {
    let Rig {
        window, mut ui, frames, ..
    } = rig(
        Settings {
            visible: false,
            ..Settings::default()
        },
        MemoryStore::empty(),
    );
    for n in 0..5 {
        frames
            .send(OverlayFrame {
                lines: vec![format!("FPS: {n}")],
            })
            .unwrap();
    }

    let flow = ui.handle(&window, UiEvent::Wake);

    assert_eq!(flow, Flow::Continue);
    assert_eq!(
        ui.frames.try_recv(),
        Err(TryRecvError::Empty),
        "a hidden overlay must not let frames pile up"
    );
    assert_eq!(
        ui.latest,
        Some(OverlayFrame {
            lines: vec![String::from("FPS: 4")]
        })
    );
}

#[test]
fn the_overlay_starts_hidden_when_the_settings_say_so() {
    let hidden = rig(
        Settings {
            visible: false,
            ..Settings::default()
        },
        MemoryStore::empty(),
    );
    let shown = rig(Settings::default(), MemoryStore::empty());

    assert!(!hidden.ui.view.is_visible() && !hidden.ui.state.visible);
    assert!(shown.ui.view.is_visible() && shown.ui.state.visible);
}

#[test]
fn a_finished_drag_saves_the_monitor_and_offset() {
    let Rig {
        window, mut ui, store, ..
    } = rig(Settings::default(), MemoryStore::empty());

    ui.handle(&window, UiEvent::OverlayMoved);

    let saved = store.saved();
    let position = saved.last().and_then(|settings| settings.position.as_ref());
    assert!(
        position.is_some_and(|p| !p.monitor.is_empty()),
        "the save must name the monitor: {saved:?}"
    );
}

#[test]
fn a_tray_click_saves_whether_the_overlay_is_visible() {
    let Rig {
        window, mut ui, store, ..
    } = rig(Settings::default(), MemoryStore::empty());

    ui.handle(&window, UiEvent::TrayClick);

    assert_eq!(store.saved().last().map(|settings| settings.visible), Some(false));
}

#[test]
fn a_failed_save_does_not_stop_the_app() {
    let Rig {
        window, mut ui, store, ..
    } = rig(Settings::default(), MemoryStore::failing_saves());

    let flow = ui.handle(&window, UiEvent::OverlayMoved);

    assert_eq!(flow, Flow::Continue);
    assert_eq!(store.saved().len(), 0, "nothing was stored");
}

#[test]
fn the_ui_holds_the_samplers_control_sender_until_it_is_dropped() {
    let Rig { ui, controls, .. } = rig(Settings::default(), MemoryStore::empty());
    assert_eq!(controls.try_recv().unwrap_err(), TryRecvError::Empty);

    drop(ui);

    assert_eq!(controls.try_recv().unwrap_err(), TryRecvError::Disconnected);
}

#[test]
fn the_show_hide_shortcut_toggles_like_a_tray_click() {
    let mut by_shortcut = UiState {
        visible: true,
        locked: false,
    };
    let mut by_click = by_shortcut;

    let shortcut = by_shortcut.on_event(UiEvent::Hotkey { id: SHOW_HIDE_HOTKEY });

    assert_eq!(shortcut, by_click.on_event(UiEvent::TrayClick));
    assert!(!by_shortcut.visible);
}

#[test]
fn the_lock_command_and_shortcut_lock_and_save() {
    let mut by_command = UiState {
        visible: true,
        locked: false,
    };
    let mut by_shortcut = by_command;
    let locking = vec![Action::SetLocked(true), Action::DrawLatest, Action::SaveSettings];

    assert_eq!(by_command.on_command(3), locking);
    assert_eq!(by_shortcut.on_event(UiEvent::Hotkey { id: LOCK_HOTKEY }), locking);
    assert!(by_command.locked && by_shortcut.locked);
    assert_eq!(
        by_command.on_command(3),
        vec![Action::SetLocked(false), Action::DrawLatest, Action::SaveSettings]
    );
}

#[test]
fn an_unknown_hotkey_does_nothing() {
    let mut s = UiState {
        visible: true,
        locked: false,
    };

    assert_eq!(s.on_event(UiEvent::Hotkey { id: 99 }), Vec::<Action>::new());
    assert_eq!(
        s,
        UiState {
            visible: true,
            locked: false
        }
    );
}

#[test]
fn the_menu_shows_every_check() {
    let items = menu_items(
        &UiState {
            visible: true,
            locked: true,
        },
        AdminEntry {
            on: true,
            changeable: true,
        },
    );

    assert_eq!(
        items
            .iter()
            .map(|i| (i.id, i.text.as_str(), i.checked))
            .collect::<Vec<_>>(),
        vec![
            (1, "Show overlay", true),
            (3, "Lock position", true),
            (6, "Run as administrator", true),
            (4, "Settings\u{2026}", false),
            (5, "Copy diagnostics", false),
            (7, "About\u{2026}", false),
            (2, "Exit", false)
        ]
    );
}

#[test]
fn focus_goes_back_after_the_menu_closes() {
    assert!(restore_focus_after(None));
    assert!(restore_focus_after(Some(1)));
}

#[test]
fn opening_settings_keeps_the_focus_on_the_settings_window() {
    let mut s = UiState {
        visible: true,
        locked: false,
    };

    assert!(!restore_focus_after(Some(SETTINGS)));
    assert_eq!(s.on_command(SETTINGS), vec![Action::OpenSettings]);
}

#[test]
fn a_locked_overlay_starts_unlocked_when_its_shortcut_is_taken() {
    // Ctrl+Alt+Shift+F23, which nothing else uses.
    let taken = ShortcutKeys {
        ctrl: true,
        shift: true,
        alt: true,
        key: 0x86,
    };
    let window = MessageWindow::create().unwrap();
    let _holder = Hotkey::register(&window, 9, hotkey_keys(taken)).unwrap();
    let settings = Settings {
        locked: true,
        lock_unlock: taken,
        ..Settings::default()
    };

    let Rig { ui, store, .. } = rig_on(MessageWindow::create().unwrap(), settings, MemoryStore::empty());

    assert!(!ui.state.locked, "the overlay must be grabbable");
    assert_eq!(store.saved().last().map(|settings| settings.locked), Some(false));
}

#[test]
fn three_missed_intervals_and_a_second_count_as_stalled() {
    let last = Instant::now();
    let grace = Duration::from_secs(1);

    for interval in [Duration::from_millis(250), Duration::from_secs(1)] {
        let limit = interval * 3 + grace;
        assert!(!frames_stalled(last, last + limit, interval), "{interval:?}");
        assert!(
            frames_stalled(last, last + limit + Duration::from_millis(1), interval),
            "{interval:?}"
        );
    }
}

#[test]
fn a_tick_after_a_long_wait_draws_the_frames_that_queued_not_dashes() {
    let Rig {
        window, mut ui, frames, ..
    } = rig(Settings::default(), MemoryStore::empty());
    // A menu or a picker held the thread: the last frame taken is old, and newer ones wait in the channel.
    ui.last_frame = Instant::now().checked_sub(Duration::from_secs(10)).unwrap();
    let queued = OverlayFrame {
        lines: vec![String::from("FPS:   60 FPS")],
    };
    frames.send(queued.clone()).unwrap();

    ui.handle(&window, UiEvent::Tick);

    assert_eq!(ui.latest, Some(queued));
}

#[test]
fn a_tick_checks_only_while_visible() {
    let mut shown = UiState {
        visible: true,
        locked: false,
    };
    let mut hidden = UiState {
        visible: false,
        locked: false,
    };

    assert_eq!(shown.on_event(UiEvent::Tick), vec![Action::CheckStalled]);
    assert_eq!(hidden.on_event(UiEvent::Tick), Vec::<Action>::new());
}

#[test]
fn an_ending_session_exits() {
    let mut s = UiState {
        visible: false,
        locked: false,
    };

    assert_eq!(s.on_event(UiEvent::SessionEnding), vec![Action::Exit]);
}

/// Settings whose shortcuts (Ctrl+Alt+Shift+F21 and F22) neither the owner's running app nor the other tests' keys
/// (Ctrl+Alt+Shift+F20, F23, F24) use.
fn settings_with_rare_shortcuts(visible: bool) -> Settings {
    let rare = |key| ShortcutKeys {
        ctrl: true,
        shift: true,
        alt: true,
        key,
    };
    Settings {
        visible,
        show_hide: rare(0x84),
        lock_unlock: rare(0x85),
        ..Settings::default()
    }
}

/// Chooses Settings… from the menu.
fn open_settings(rig: &mut Rig) {
    let actions = rig.ui.state.on_command(SETTINGS);
    rig.ui.apply(&rig.window, actions);
}

fn dialog(ui: &Ui) -> &Dialog {
    ui.settings_window
        .as_ref()
        .expect("the settings window is open")
        .dialog()
}

fn user_did(rig: &mut Rig, control: u16, change: DialogChange) {
    rig.ui.handle(&rig.window, UiEvent::Dialog { control, change });
}

/// Every set of settings the sampler was told to follow since the last call.
fn applied(rig: &Rig) -> Vec<Settings> {
    rig.controls
        .try_iter()
        .filter_map(|control| match control {
            SamplerControl::Apply(settings) => Some(settings),
            SamplerControl::Report(_) => None,
        })
        .collect()
}

#[test]
fn cancel_after_previews_restores_the_overlay_and_the_sampler() {
    let original = settings_with_rare_shortcuts(false);
    let mut rig = rig(original.clone(), MemoryStore::empty());
    let saves_before = rig.store.saved().len();
    open_settings(&mut rig);
    let choices = ["Automatic (most video memory)", "First GPU", "Second GPU"].map(str::to_owned);
    dialog(&rig.ui).set_choices(220, &choices, 1);
    user_did(&mut rig, 220, DialogChange::Selected);
    dialog(&rig.ui).set_text(221, "2");
    user_did(&mut rig, 221, DialogChange::Edited);
    dialog(&rig.ui).set_checked(201, false);
    user_did(&mut rig, 201, DialogChange::Clicked);
    let previewed = applied(&rig);
    let last_preview = previewed.last().expect("the previews reached the sampler");
    assert_eq!(
        (
            last_preview.gpu.as_deref(),
            last_preview.update_interval,
            last_preview.lines[0].enabled
        ),
        (Some("First GPU"), Duration::from_secs(2), false)
    );

    let place = settings_window_place(&rig);

    user_did(&mut rig, 2, DialogChange::Clicked);

    let restored = Settings {
        settings_window: place,
        ..original.clone()
    };
    assert_eq!(
        applied(&rig),
        std::slice::from_ref(&restored),
        "the sampler follows the original again"
    );
    assert_eq!(rig.ui.settings, restored);
    assert_eq!(rig.ui.style, overlay_style(&original), "the overlay is drawn as before");
    assert_eq!(
        rig.store.saved().get(saves_before..),
        Some(std::slice::from_ref(&restored)),
        "a cancel saves only where the window was"
    );
    assert!(rig.ui.settings_window.is_none(), "the window closed");
}

#[test]
fn ok_saves_and_closes() {
    let mut rig = rig(settings_with_rare_shortcuts(false), MemoryStore::empty());
    open_settings(&mut rig);
    dialog(&rig.ui).set_text(211, "Frames");
    user_did(&mut rig, 211, DialogChange::Edited);

    user_did(&mut rig, 1, DialogChange::Clicked);

    assert!(rig.ui.settings_window.is_none(), "the window closed");
    assert_eq!(rig.ui.settings.lines[0].label, "Frames");
    assert_eq!(
        rig.store.saved().last().map(|saved| saved.lines[0].label.clone()),
        Some("Frames".to_owned())
    );
}

#[test]
fn ok_keeps_a_visibility_change_made_while_the_window_was_open() {
    let mut rig = rig(settings_with_rare_shortcuts(true), MemoryStore::empty());
    open_settings(&mut rig);
    rig.ui.handle(&rig.window, UiEvent::TrayClick);
    let saves_before = rig.store.saved().len();

    user_did(&mut rig, 1, DialogChange::Clicked);

    let saved = rig.store.saved();
    assert_eq!(saved.len(), saves_before + 1, "OK saves");
    assert_eq!(saved.last().map(|settings| settings.visible), Some(false));
}

#[test]
fn a_save_while_the_window_is_open_keeps_the_previews_out() {
    let original = settings_with_rare_shortcuts(true);
    let mut rig = rig(original.clone(), MemoryStore::empty());
    open_settings(&mut rig);
    dialog(&rig.ui).set_text(221, "2");
    user_did(&mut rig, 221, DialogChange::Edited);

    rig.ui.handle(&rig.window, UiEvent::TrayClick);

    assert_eq!(
        rig.store
            .saved()
            .last()
            .map(|saved| (saved.update_interval, saved.visible)),
        Some((original.update_interval, false)),
        "only the visibility is saved before OK"
    );
}

#[test]
fn opening_settings_again_keeps_the_open_window() {
    let mut rig = rig(settings_with_rare_shortcuts(false), MemoryStore::empty());
    open_settings(&mut rig);
    dialog(&rig.ui).set_text(221, "2");
    user_did(&mut rig, 221, DialogChange::Edited);

    open_settings(&mut rig);

    assert_eq!(dialog(&rig.ui).text(221), "2", "a new window would show the saved 1.0");
}

/// Ctrl+Alt+Shift with a function key from F13 to F19, which no other test registers, as tests in other processes
/// run at the same time and a global hotkey is held by one window only.
fn rare(key: u8) -> ShortcutKeys {
    ShortcutKeys {
        ctrl: true,
        shift: true,
        alt: true,
        key,
    }
}

const F13: u8 = 0x7C;
const F14: u8 = 0x7D;
const F15: u8 = 0x7E;
const F16: u8 = 0x7F;
const F17: u8 = 0x80;
const F18: u8 = 0x81;
const F19: u8 = 0x82;
const F20: u8 = 0x83;
const F21: u8 = 0x84;

/// The same keys with Ctrl and Alt only, for the tests that need a second set.
fn plain(key: u8) -> ShortcutKeys {
    ShortcutKeys {
        ctrl: true,
        shift: false,
        alt: true,
        key,
    }
}

fn settings_with_shortcuts(show_hide: u8, lock_unlock: u8) -> Settings {
    Settings {
        show_hide: rare(show_hide),
        lock_unlock: rare(lock_unlock),
        ..Settings::default()
    }
}

#[test]
fn the_shortcuts_rest_while_the_settings_window_is_open() {
    let mut rig = rig(settings_with_shortcuts(F15, F19), MemoryStore::empty());
    let other = MessageWindow::create().unwrap();
    assert!(
        matches!(
            Hotkey::register(&other, 9, hotkey_keys(rare(F15))),
            Err(HotkeyError::Taken)
        ),
        "the running Ui holds it"
    );

    open_settings(&mut rig);
    let free_meanwhile = Hotkey::register(&other, 9, hotkey_keys(rare(F15))).is_ok();
    user_did(&mut rig, 2, DialogChange::Clicked);

    assert!(free_meanwhile, "the field needs the keys while the window is open");
    assert!(
        matches!(
            Hotkey::register(&other, 9, hotkey_keys(rare(F15))),
            Err(HotkeyError::Taken)
        ),
        "Cancel takes the shortcut back"
    );
}

#[test]
fn a_shortcut_another_app_holds_is_refused_and_the_old_one_kept() {
    let mut rig = rig(settings_with_shortcuts(F13, F14), MemoryStore::empty());
    let other = MessageWindow::create().unwrap();
    let _held = Hotkey::register(&other, 9, hotkey_keys(rare(F16))).unwrap();
    let saves_before = rig.store.saved().len();
    open_settings(&mut rig);
    dialog(&rig.ui).set_hotkey(301, hotkey_keys(rare(F16)));
    user_did(&mut rig, 301, DialogChange::Edited);

    user_did(&mut rig, 1, DialogChange::Clicked);

    assert!(rig.ui.settings_window.is_some(), "the window stays open");
    assert!(
        dialog(&rig.ui).text(400).contains("already used"),
        "{}",
        dialog(&rig.ui).text(400)
    );
    assert_eq!(rig.ui.settings.show_hide, rare(F13));
    assert_eq!(
        dialog(&rig.ui).hotkey(301),
        hotkey_keys(rare(F13)),
        "the field shows the old keys"
    );
    assert_eq!(rig.store.saved().len(), saves_before, "nothing was saved");
}

#[test]
fn a_taken_shortcut_can_be_replaced_by_a_free_one_on_the_next_ok() {
    let mut rig = rig(
        Settings {
            show_hide: plain(F13),
            lock_unlock: plain(F14),
            ..Settings::default()
        },
        MemoryStore::empty(),
    );
    let other = MessageWindow::create().unwrap();
    let _held = Hotkey::register(&other, 9, hotkey_keys(plain(F16))).unwrap();
    open_settings(&mut rig);
    dialog(&rig.ui).set_hotkey(301, hotkey_keys(plain(F16)));
    user_did(&mut rig, 301, DialogChange::Edited);
    user_did(&mut rig, 1, DialogChange::Clicked);
    dialog(&rig.ui).set_hotkey(301, hotkey_keys(plain(F17)));
    user_did(&mut rig, 301, DialogChange::Edited);

    user_did(&mut rig, 1, DialogChange::Clicked);

    assert!(rig.ui.settings_window.is_none());
    assert_eq!(rig.store.saved().last().map(|saved| saved.show_hide), Some(plain(F17)));
    assert!(
        matches!(
            Hotkey::register(&other, 10, hotkey_keys(plain(F17))),
            Err(HotkeyError::Taken)
        ),
        "the new shortcut is registered"
    );
    assert!(
        Hotkey::register(&other, 11, hotkey_keys(plain(F13))).is_ok(),
        "the old shortcut is free"
    );
}

#[test]
fn unchanged_shortcuts_are_back_after_ok() {
    let mut rig = rig(settings_with_shortcuts(F18, F19), MemoryStore::empty());
    let other = MessageWindow::create().unwrap();
    open_settings(&mut rig);

    user_did(&mut rig, 1, DialogChange::Clicked);

    assert!(
        matches!(
            Hotkey::register(&other, 9, hotkey_keys(rare(F18))),
            Err(HotkeyError::Taken)
        ),
        "OK gives the shortcuts back"
    );
}

#[test]
fn turning_on_start_with_windows_creates_the_task_on_ok() {
    let mut rig = rig(settings_with_rare_shortcuts(true), MemoryStore::empty());
    open_settings(&mut rig);
    dialog(&rig.ui).set_checked(303, true);
    user_did(&mut rig, 303, DialogChange::Clicked);
    assert_eq!(
        rig.startup.calls(),
        Vec::<Option<TaskPlan>>::new(),
        "nothing happens before OK"
    );

    user_did(&mut rig, 1, DialogChange::Clicked);

    assert_eq!(rig.startup.calls(), [Some(SIGN_IN)]);
    assert!(rig.ui.settings_window.is_none());
    assert_eq!(
        rig.store.saved().last().map(|saved| saved.system.start_with_windows),
        Some(true)
    );
}

#[test]
fn leaving_start_with_windows_alone_does_not_touch_the_task() {
    let mut rig = rig(settings_with_rare_shortcuts(true), MemoryStore::empty());
    open_settings(&mut rig);

    user_did(&mut rig, 1, DialogChange::Clicked);

    assert_eq!(rig.startup.calls(), Vec::<Option<TaskPlan>>::new());
}

/// Ticks Run as administrator in the open settings window and presses OK.
fn turn_on_administrator(rig: &mut Rig) -> Flow {
    open_settings(rig);
    dialog(&rig.ui).set_checked(307, true);
    user_did(rig, 307, DialogChange::Clicked);
    rig.ui.handle(
        &rig.window,
        UiEvent::Dialog {
            control: 1,
            change: DialogChange::Clicked,
        },
    )
}

#[test]
fn turning_on_administrator_makes_the_task_and_hands_off_to_it_on_ok() {
    let mut rig = rig(settings_with_rare_shortcuts(true), MemoryStore::empty());

    let flow = turn_on_administrator(&mut rig);

    assert_eq!(rig.startup.calls(), [Some(ADMIN)]);
    assert_eq!(flow, Flow::Exit);
    assert!(rig.ui.hands_off());
    assert_eq!(
        rig.store.saved().last().map(|saved| saved.system.run_as_administrator),
        Some(true)
    );
}

#[test]
fn an_elevated_copy_keeps_running_when_administrator_is_turned_on() {
    let mut rig = rig(settings_with_rare_shortcuts(true), MemoryStore::empty());
    rig.ui.started = StartedAs {
        elevated: true,
        by_task: false,
    };

    let flow = turn_on_administrator(&mut rig);

    assert_eq!(flow, Flow::Continue);
    assert!(!rig.ui.hands_off());
}

#[test]
fn a_refused_prompt_keeps_administrator_off_and_says_why() {
    let mut rig = rig(settings_with_rare_shortcuts(true), MemoryStore::empty());
    rig.ui.startup = Box::new(FakeStartupTask::failing());

    let flow = turn_on_administrator(&mut rig);

    assert_eq!(flow, Flow::Continue);
    assert!(!rig.ui.hands_off());
    assert!(!dialog(&rig.ui).is_checked(307));
    assert!(
        dialog(&rig.ui).text(400).starts_with("Run as administrator: "),
        "{}",
        dialog(&rig.ui).text(400)
    );
}

#[test]
fn hiding_the_tray_icon_takes_it_away_on_ok_and_saves_it() {
    // The taskbar is on the visible desktop only.
    stay_on_visible_desktop();
    let settings = Settings {
        show_hide: plain(F18),
        ..Settings::default()
    };
    let mut rig = rig(settings, MemoryStore::empty());
    let shown_at_start = rig.ui.tray.is_shown();
    open_settings(&mut rig);
    dialog(&rig.ui).set_checked(306, false);
    user_did(&mut rig, 306, DialogChange::Clicked);
    let shown_before_ok = rig.ui.tray.is_shown();

    user_did(&mut rig, 1, DialogChange::Clicked);

    assert_eq!(
        (shown_at_start, shown_before_ok, rig.ui.tray.is_shown()),
        (true, true, false)
    );
    assert_eq!(
        rig.store.saved().last().map(|saved| saved.system.show_tray_icon),
        Some(false)
    );
}

#[test]
fn showing_the_tray_icon_again_adds_it_on_ok() {
    stay_on_visible_desktop();
    let settings = Settings {
        show_hide: plain(F15),
        system: SystemSettings {
            show_tray_icon: false,
            ..SystemSettings::default()
        },
        ..Settings::default()
    };
    let mut rig = rig(settings, MemoryStore::empty());
    let shown_at_start = rig.ui.tray.is_shown();
    open_settings(&mut rig);
    dialog(&rig.ui).set_checked(306, true);
    user_did(&mut rig, 306, DialogChange::Clicked);

    user_did(&mut rig, 1, DialogChange::Clicked);

    assert_eq!((shown_at_start, rig.ui.tray.is_shown()), (false, true));
}

#[test]
fn a_hidden_tray_icon_stays_hidden_when_explorer_restarts() {
    let settings = Settings {
        show_hide: plain(F19),
        system: SystemSettings {
            show_tray_icon: false,
            ..SystemSettings::default()
        },
        ..Settings::default()
    };
    let mut rig = rig(settings, MemoryStore::empty());

    rig.ui.handle(&rig.window, UiEvent::TaskbarRestarted);

    assert!(!rig.ui.tray.is_shown());
}

#[test]
fn the_tray_icon_shows_anyway_when_the_show_hide_shortcut_is_taken() {
    stay_on_visible_desktop();
    let window = MessageWindow::create().unwrap();
    let _holder = Hotkey::register(&window, 9, hotkey_keys(rare(F17))).unwrap();
    let settings = Settings {
        show_hide: rare(F17),
        system: SystemSettings {
            show_tray_icon: false,
            ..SystemSettings::default()
        },
        ..Settings::default()
    };

    let Rig { ui, .. } = rig_on(MessageWindow::create().unwrap(), settings, MemoryStore::empty());

    assert!(
        ui.tray.is_shown(),
        "without the icon or the shortcut there is no way back"
    );
}

#[test]
fn a_failed_startup_task_keeps_the_window_open_with_the_reason() {
    let mut rig = rig(settings_with_rare_shortcuts(true), MemoryStore::empty());
    let failing = FakeStartupTask::failing();
    rig.ui.startup = Box::new(failing.clone());
    let saves_before = rig.store.saved().len();
    open_settings(&mut rig);
    dialog(&rig.ui).set_checked(303, true);
    user_did(&mut rig, 303, DialogChange::Clicked);

    user_did(&mut rig, 1, DialogChange::Clicked);

    assert_eq!(failing.calls(), [Some(SIGN_IN)]);
    assert!(rig.ui.settings_window.is_some(), "the window stays open");
    let shown = dialog(&rig.ui).text(400);
    assert!(
        shown.starts_with("Start with Windows: ") && shown.contains("access denied"),
        "{shown}"
    );
    assert!(!dialog(&rig.ui).is_checked(303), "the box goes back to unticked");
    assert_eq!(rig.store.saved().len(), saves_before, "nothing was saved");
}

fn facts() -> SystemFacts {
    SystemFacts {
        app_version: String::from("0.1.0"),
        windows: String::from("Windows 11 Pro"),
        cpu: String::from("A CPU"),
        memory: String::from("DDR5 x2"),
        pawnio: PawnIoStatus::NotInstalled,
        gpus: Vec::new(),
    }
}

#[test]
fn the_menu_command_copies_the_diagnostics() {
    let mut state = UiState {
        visible: true,
        locked: false,
    };

    assert_eq!(state.on_command(COPY_DIAGNOSTICS), vec![Action::CopyDiagnostics]);
}

#[test]
fn the_readings_the_sampler_sent_are_used() {
    let sent = vec![ReadingReport {
        reading: "FPS",
        outcome: String::from("30.0"),
        details: None,
    }];

    assert_eq!(readings_or_silence(Ok(sent.clone())), sent);
}

#[test]
fn a_sampler_that_does_not_answer_becomes_one_reading() {
    for silence in [RecvTimeoutError::Timeout, RecvTimeoutError::Disconnected] {
        let readings = readings_or_silence(Err(silence));

        assert_eq!(
            readings,
            vec![ReadingReport {
                reading: "Sampler",
                outcome: String::from("did not answer within 2 s"),
                details: None,
            }]
        );
    }
}

#[test]
fn copying_the_diagnostics_asks_the_sampler_and_does_not_hang_on_silence() {
    let Rig {
        window,
        mut ui,
        controls,
        copied,
        ..
    } = rig(Settings::default(), MemoryStore::empty());
    // A sampler that already ended: nobody can answer, so the copy must carry on at once.
    drop(controls);

    let actions = ui.state.on_command(COPY_DIAGNOSTICS);
    let started = Instant::now();
    ui.apply(&window, actions);

    assert!(started.elapsed() < Duration::from_secs(1));
    let copied = copied.borrow();
    let [report] = copied.as_slice() else {
        panic!("one report must be copied: {copied:?}");
    };
    assert!(report.starts_with("FPS & Temp Overlay 0.1.0\r\n"), "{report}");
    assert!(report.contains("  Sampler: did not answer within 2 s\r\n"), "{report}");
}

#[test]
fn a_build_that_always_asks_shows_administrator_ticked_and_greyed() {
    let items = menu_items(
        &UiState {
            visible: true,
            locked: false,
        },
        AdminEntry {
            on: true,
            changeable: false,
        },
    );

    let greyed: Vec<(u16, bool)> = items
        .iter()
        .filter(|item| !item.enabled)
        .map(|item| (item.id, item.checked))
        .collect();
    assert_eq!(greyed, [(6, true)]);
}

#[test]
fn the_menu_command_for_administrator_asks_to_toggle_it() {
    let mut s = UiState {
        visible: true,
        locked: false,
    };

    assert_eq!(s.on_command(6), vec![Action::ToggleAdministrator]);
}

fn administrator_on(settings: Settings) -> Settings {
    Settings {
        system: SystemSettings {
            run_as_administrator: true,
            ..settings.system
        },
        ..settings
    }
}

#[test]
fn the_menu_turns_administrator_on_and_hands_off_to_the_task() {
    let mut rig = rig(settings_with_rare_shortcuts(true), MemoryStore::empty());

    let flow = rig.ui.apply(&rig.window, vec![Action::ToggleAdministrator]);

    assert_eq!(rig.startup.calls(), [Some(ADMIN)]);
    assert_eq!(flow, Flow::Exit);
    assert!(rig.ui.hands_off());
    assert_eq!(
        rig.store.saved().last().map(|saved| saved.system.run_as_administrator),
        Some(true)
    );
}

#[test]
fn the_menu_turns_administrator_off_and_the_app_runs_on() {
    let mut rig = rig(
        administrator_on(settings_with_rare_shortcuts(true)),
        MemoryStore::empty(),
    );
    rig.ui.started = StartedAs {
        elevated: true,
        by_task: true,
    };

    let flow = rig.ui.apply(&rig.window, vec![Action::ToggleAdministrator]);

    assert_eq!(rig.startup.calls(), [None]);
    assert_eq!(flow, Flow::Continue);
    assert_eq!(
        rig.store.saved().last().map(|saved| saved.system.run_as_administrator),
        Some(false)
    );
}

#[test]
fn a_refused_prompt_from_the_menu_changes_nothing() {
    let mut rig = rig(settings_with_rare_shortcuts(true), MemoryStore::empty());
    rig.ui.startup = Box::new(FakeStartupTask::failing());

    let flow = rig.ui.apply(&rig.window, vec![Action::ToggleAdministrator]);

    assert_eq!(flow, Flow::Continue);
    assert!(!rig.ui.hands_off());
    assert!(!rig.ui.settings.system.run_as_administrator);
}

#[test]
fn a_build_that_always_asks_ignores_the_administrator_command() {
    let mut rig = rig(settings_with_rare_shortcuts(true), MemoryStore::empty());
    rig.ui.elevation = Elevation::Always;

    let flow = rig.ui.apply(&rig.window, vec![Action::ToggleAdministrator]);

    assert_eq!(flow, Flow::Continue);
    assert_eq!(rig.startup.calls(), Vec::<Option<TaskPlan>>::new());
}

/// Where the open settings window is now, as the settings keep it.
fn settings_window_place(rig: &Rig) -> Option<WindowPlace> {
    dialog(&rig.ui).placement().map(|place| WindowPlace {
        monitor: place.monitor,
        x: place.x,
        y: place.y,
    })
}

#[test]
fn ok_remembers_where_the_settings_window_was() {
    let mut rig = rig(settings_with_rare_shortcuts(true), MemoryStore::empty());
    open_settings(&mut rig);
    let place = settings_window_place(&rig);

    user_did(&mut rig, 1, DialogChange::Clicked);

    assert!(place.is_some());
    assert_eq!(
        rig.store.saved().last().map(|saved| saved.settings_window.clone()),
        Some(place)
    );
}

#[test]
fn cancel_remembers_where_the_settings_window_was_too() {
    let mut rig = rig(settings_with_rare_shortcuts(true), MemoryStore::empty());
    open_settings(&mut rig);
    let place = settings_window_place(&rig);

    user_did(&mut rig, 2, DialogChange::Clicked);

    assert!(place.is_some());
    assert_eq!(
        rig.store.saved().last().map(|saved| saved.settings_window.clone()),
        Some(place)
    );
}

#[test]
fn a_theme_chosen_in_the_settings_window_is_saved_at_once_and_kept_through_ok() {
    let mut rig = rig(settings_with_rare_shortcuts(true), MemoryStore::empty());
    open_settings(&mut rig);
    dialog(&rig.ui).set_checked(500, true);

    user_did(&mut rig, 500, DialogChange::Clicked);
    let at_once = rig.store.saved().last().map(|saved| saved.settings_theme);
    user_did(&mut rig, 1, DialogChange::Clicked);
    let after_ok = rig.store.saved().last().map(|saved| saved.settings_theme);

    assert_eq!(at_once, Some(Some(Theme::Dark)));
    assert_eq!(after_ok, Some(Some(Theme::Dark)));
}

#[test]
fn the_settings_window_opens_where_it_was_closed() {
    let first = monitors().into_iter().next().expect("a monitor");
    let place = WindowPlace {
        monitor: first.name,
        x: 40,
        y: 30,
    };
    let settings = Settings {
        settings_window: Some(place.clone()),
        ..settings_with_rare_shortcuts(true)
    };
    let mut rig = rig(settings, MemoryStore::empty());

    open_settings(&mut rig);

    assert_eq!(settings_window_place(&rig), Some(place));
}

#[test]
fn exiting_with_the_settings_window_open_keeps_its_place_but_not_its_previews() {
    let original = settings_with_rare_shortcuts(true);
    let mut rig = rig(original.clone(), MemoryStore::empty());
    open_settings(&mut rig);
    dialog(&rig.ui).set_text(221, "2");
    user_did(&mut rig, 221, DialogChange::Edited);
    let place = settings_window_place(&rig);

    let flow = rig.ui.apply(&rig.window, vec![Action::Exit]);

    assert_eq!(flow, Flow::Exit);
    assert!(place.is_some());
    assert_eq!(
        rig.store
            .saved()
            .last()
            .map(|saved| (saved.settings_window.clone(), saved.update_interval)),
        Some((place, original.update_interval))
    );
}

#[test]
fn about_from_the_menu_opens_its_window_and_keeps_the_focus_there() {
    let mut rig = rig(settings_with_rare_shortcuts(true), MemoryStore::empty());

    let actions = rig.ui.state.on_command(ABOUT);
    rig.ui.apply(&rig.window, actions.clone());

    assert_eq!(actions, vec![Action::OpenAbout]);
    assert!(!restore_focus_after(Some(ABOUT)));
    assert!(rig.ui.about_window.is_some());
}

#[test]
fn about_greys_the_settings_window_until_it_closes() {
    let mut rig = rig(settings_with_rare_shortcuts(true), MemoryStore::empty());
    open_settings(&mut rig);
    let actions = rig.ui.state.on_command(ABOUT);
    rig.ui.apply(&rig.window, actions);
    let while_open = dialog(&rig.ui).is_usable();

    // OK, which both windows have: the About window takes it.
    user_did(&mut rig, 1, DialogChange::Clicked);

    assert!(!while_open, "the settings window is greyed behind About");
    assert!(rig.ui.about_window.is_none(), "About closed");
    assert!(rig.ui.settings_window.is_some(), "the settings window stays open");
    assert!(dialog(&rig.ui).is_usable());
}

#[test]
fn about_opens_in_the_settings_windows_look() {
    let settings = Settings {
        settings_theme: Some(Theme::Dark),
        ..settings_with_rare_shortcuts(true)
    };
    let mut rig = rig(settings, MemoryStore::empty());

    rig.ui.apply(&rig.window, vec![Action::OpenAbout]);

    let about = rig.ui.about_window.as_ref().unwrap();
    assert_eq!(about.dialog().is_dark(), platform_win32::dialog::can_be_dark());
}
