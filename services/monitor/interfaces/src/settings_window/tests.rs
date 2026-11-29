use std::time::Duration;

use monitor_application::{
    Elevation, Field, Line, LineSettings, PawnIoStatus, Settings, ShortcutKeys, StyleSettings, SystemSettings, Theme,
    WindowPlace,
};
use platform_win32::dialog::{DECORATIVE_ID, DialogChange, Face, ItemKind, can_be_dark};
use platform_win32::text::installed_font_families;
use platform_win32::ui::{MessageWindow, pump_messages_for};

use crate::hotkey_keys;

use super::{
    PAWNIO_URL, SettingsWindow, WindowOutcome, close_settings_window, font_family_list, keep_live_view_state,
    offers_install, opens_dark, seconds_text, settings_template, size_text,
};

fn gpu_names() -> Vec<String> {
    vec!["Radeon RX 7800 XT".to_owned(), "AMD Radeon(TM) Graphics".to_owned()]
}

/// The entries the family drop-down holds for a window opened with Consolas.
fn family_names() -> Vec<String> {
    font_family_list(&installed_font_families().unwrap(), "Consolas")
}

fn open(window: &MessageWindow) -> SettingsWindow {
    open_in(window, &Settings::default(), Elevation::Chosen)
}

fn open_in(window: &MessageWindow, settings: &Settings, elevation: Elevation) -> SettingsWindow {
    SettingsWindow::open(
        window,
        settings,
        &gpu_names(),
        &PawnIoStatus::NotInstalled,
        elevation,
        Theme::Light,
    )
    .unwrap()
}

fn line_of(settings: &Settings, line: Line) -> &LineSettings {
    settings.lines.iter().find(|l| l.line == line).unwrap()
}

#[test]
fn every_control_id_appears_once() {
    let template = settings_template();

    let mut ids: Vec<u16> = template
        .items
        .iter()
        .map(|item| item.id)
        .filter(|id| *id != DECORATIVE_ID)
        .collect();
    let count = ids.len();
    ids.sort_unstable();
    ids.dedup();

    assert_eq!(ids.len(), count, "an id is used twice");
    let mut expected: Vec<u16> = vec![1, 2, 220, 221, 400, 500, 501];
    expected.extend([101, 102, 103, 105, 106, 108, 109, 111, 112, 113]);
    expected.extend(201..=204);
    expected.extend(301..=307);
    expected.extend(211..=214);
    expected.extend([231, 232, 233, 241, 242, 251, 252, 253, 254, 255, 261, 262, 263, 264]);
    expected.sort_unstable();
    assert_eq!(ids, expected, "every control the brief names, and no other");
}

#[test]
fn ok_is_the_default_button_and_cancel_is_id_2() {
    let template = settings_template();
    let find = |id: u16| template.items.iter().find(|item| item.id == id).unwrap();

    assert_eq!((find(1).kind, find(1).text.as_str()), (ItemKind::DefaultButton, "OK"));
    assert_eq!((find(2).kind, find(2).text.as_str()), (ItemKind::Button, "Cancel"));
    assert_eq!(template.title, "FPS & Temp Overlay settings");
}

#[test]
fn the_size_shows_whole_points_plainly_and_a_saved_fraction_as_it_is() {
    assert_eq!(size_text(14.0), "14");
    assert_eq!(size_text(10.5), "10.5");
}

fn names(list: &[&str]) -> Vec<String> {
    list.iter().map(|name| (*name).to_owned()).collect()
}

#[test]
fn the_family_list_is_sorted_without_duplicates() {
    let installed = names(&["Verdana", "arial", "Consolas", "Arial", "Segoe UI", "Consolas"]);

    let list = font_family_list(&installed, "Consolas");

    assert_eq!(list, ["Arial", "Consolas", "Segoe UI", "Verdana"]);
}

#[test]
fn a_saved_family_that_is_not_installed_is_listed_once_in_order() {
    let installed = names(&["Arial", "Verdana"]);

    let list = font_family_list(&installed, "Comic Mono");

    assert_eq!(list, ["Arial", "Comic Mono", "Verdana"]);
    assert_eq!(
        font_family_list(&list, "Comic Mono"),
        list,
        "listing it again adds nothing"
    );
}

#[test]
fn an_installed_family_saved_in_other_letters_is_not_listed_twice() {
    let list = font_family_list(&names(&["Consolas"]), "consolas");

    assert_eq!(list, ["Consolas"]);
}

#[test]
fn seconds_print_with_one_or_two_decimals() {
    assert_eq!(seconds_text(Duration::from_secs(1)), "1.0");
    assert_eq!(seconds_text(Duration::from_millis(250)), "0.25");
    assert_eq!(seconds_text(Duration::from_millis(2500)), "2.5");
}

#[test]
fn opening_fills_the_controls_from_the_settings() {
    let window = MessageWindow::create().unwrap();

    let opened = open(&window);

    let dialog = &opened.dialog;
    for line in 201..=204 {
        assert!(dialog.is_checked(line), "line {line} is on by default");
    }
    let labels: Vec<String> = (211..=214).map(|id| dialog.text(id)).collect();
    assert_eq!(labels, ["FPS", "CPU", "GPU", "DDR5"]);
    assert_eq!(dialog.text(221), "1.0");
    assert_eq!(dialog.choice(220), Some(0), "automatic");
    let families = family_names();
    assert_eq!(
        dialog
            .choice(101)
            .and_then(|index| families.get(index))
            .map(String::as_str),
        Some("Consolas"),
        "the current family is the one selected"
    );
    assert_eq!(dialog.text(102), "14");
    assert!(dialog.is_checked(112) && !dialog.is_checked(113), "bold, not italic");
    assert_eq!(dialog.spin_buddy(111), Some(102));
    assert_eq!(dialog.spin_range(111), Some((6, 72)));
    assert_eq!((dialog.text(106).as_str(), dialog.text(109).as_str()), ("2", "0"));
    let values = [231, 232, 233, 241, 242, 251, 252, 253, 254, 255, 261, 262, 263, 264];
    let ticked: Vec<u16> = values.into_iter().filter(|id| dialog.is_checked(*id)).collect();
    assert_eq!(ticked, [231, 241, 242, 251, 252, 261, 263], "only today's values");
}

#[test]
fn a_saved_gpu_shows_as_its_choice_and_an_unknown_one_as_automatic() {
    let window = MessageWindow::create().unwrap();
    let second = Settings {
        gpu: Some("AMD Radeon(TM) Graphics".to_owned()),
        ..Settings::default()
    };
    let unknown = Settings {
        gpu: Some("A card that was removed".to_owned()),
        ..Settings::default()
    };

    let known = SettingsWindow::open(
        &window,
        &second,
        &gpu_names(),
        &PawnIoStatus::NotInstalled,
        Elevation::Chosen,
        Theme::Light,
    )
    .unwrap();
    let gone = SettingsWindow::open(
        &window,
        &unknown,
        &gpu_names(),
        &PawnIoStatus::NotInstalled,
        Elevation::Chosen,
        Theme::Light,
    )
    .unwrap();

    assert_eq!(known.dialog.choice(220), Some(2));
    assert_eq!(gone.dialog.choice(220), Some(0));
}

#[test]
fn a_typed_label_previews() {
    let window = MessageWindow::create().unwrap();
    let mut opened = open(&window);

    opened.dialog.set_text(211, "Frames");
    let outcome = opened.on_event(211, DialogChange::Edited);

    let WindowOutcome::Preview(settings) = outcome else {
        panic!("expected a preview, got {outcome:?}");
    };
    assert_eq!(line_of(&settings, Line::Fps).label, "Frames");
}

#[test]
fn ticking_fan_previews_it() {
    let window = MessageWindow::create().unwrap();
    let mut opened = open(&window);

    opened.dialog.set_checked(253, true);
    let outcome = opened.on_event(253, DialogChange::Clicked);

    let WindowOutcome::Preview(settings) = outcome else {
        panic!("expected a preview, got {outcome:?}");
    };
    assert_eq!(
        line_of(&settings, Line::Gpu).fields,
        [Field::Load, Field::Temperature, Field::Fan]
    );
}

#[test]
fn choosing_an_adapter_previews_its_name() {
    let window = MessageWindow::create().unwrap();
    let mut opened = open(&window);
    let mut choices = vec!["Automatic (most video memory)".to_owned()];
    choices.extend(gpu_names());

    opened.dialog.set_choices(220, &choices, 1);
    let outcome = opened.on_event(220, DialogChange::Selected);

    let WindowOutcome::Preview(settings) = outcome else {
        panic!("expected a preview, got {outcome:?}");
    };
    assert_eq!(settings.gpu.as_deref(), Some("Radeon RX 7800 XT"));
}

#[test]
fn unticking_a_line_disables_its_value_boxes() {
    let window = MessageWindow::create().unwrap();
    let mut opened = open(&window);

    opened.dialog.set_checked(201, false);
    let outcome = opened.on_event(201, DialogChange::Clicked);

    let WindowOutcome::Preview(settings) = outcome else {
        panic!("expected a preview, got {outcome:?}");
    };
    assert!(!line_of(&settings, Line::Fps).enabled);
    for value in [231, 232, 233] {
        assert!(!opened.dialog.is_enabled(value), "FPS value {value} must be disabled");
    }
    assert!(opened.dialog.is_enabled(241), "the CPU line's values stay enabled");
}

#[test]
fn a_bad_interval_shows_its_problem_and_does_not_preview() {
    let window = MessageWindow::create().unwrap();
    let mut opened = open(&window);

    opened.dialog.set_text(221, "abc");
    let outcome = opened.on_event(221, DialogChange::Edited);

    assert_eq!(outcome, WindowOutcome::Nothing);
    assert_eq!(opened.dialog.text(400), "Update every: enter seconds from 0.25 to 5.");
}

#[test]
fn fixing_the_field_clears_the_problem_shown() {
    let window = MessageWindow::create().unwrap();
    let mut opened = open(&window);
    opened.dialog.set_text(221, "abc");
    opened.on_event(221, DialogChange::Edited);

    opened.dialog.set_text(221, "1");
    opened.on_event(221, DialogChange::Edited);

    assert_eq!(opened.dialog.text(400), "");
}

#[test]
fn ok_with_a_problem_left_shows_it_and_does_not_finish() {
    let window = MessageWindow::create().unwrap();
    let mut opened = open(&window);
    opened.dialog.set_text(106, "9");
    opened.on_event(106, DialogChange::Edited);
    opened.dialog.set_text(400, "");

    let outcome = opened.on_event(1, DialogChange::Clicked);

    assert_eq!(outcome, WindowOutcome::Nothing);
    assert_eq!(
        opened.dialog.text(400),
        "Outline width: enter whole pixels from 0 to 8."
    );
}

#[test]
fn cancel_gives_back_the_settings_the_window_opened_with() {
    let window = MessageWindow::create().unwrap();
    let mut opened = open(&window);
    opened.dialog.set_text(221, "3");
    opened.on_event(221, DialogChange::Edited);

    let outcome = opened.on_event(2, DialogChange::Clicked);

    assert_eq!(outcome, WindowOutcome::Cancelled(Settings::default()));
}

#[test]
fn the_live_view_state_wins_over_the_edited_copy() {
    let live = Settings {
        visible: false,
        locked: true,
        settings_theme: Some(Theme::Dark),
        settings_window: Some(WindowPlace {
            monitor: r"\\.\DISPLAY1".to_owned(),
            x: 5,
            y: 6,
        }),
        system: SystemSettings {
            show_tray_icon: false,
            ..SystemSettings::default()
        },
        position: Some(WindowPlace {
            monitor: r"\\.\DISPLAY2".to_owned(),
            x: 10,
            y: 20,
        }),
        ..Settings::default()
    };
    let edited = Settings {
        update_interval: Duration::from_secs(2),
        ..Settings::default()
    };

    let kept = keep_live_view_state(edited, &live);

    assert_eq!(
        kept,
        Settings {
            update_interval: Duration::from_secs(2),
            ..live
        }
    );
}

#[test]
#[ignore = "visual check: keeps the settings window open for a screenshot"]
fn the_settings_window_stays_open_for_a_look() {
    // For a person to look at.
    platform_win32::quiet::stay_on_visible_desktop();
    let window = MessageWindow::create().unwrap();
    let _opened = open(&window);

    pump_messages_for(Duration::from_secs(8));
}

fn control(template: &platform_win32::dialog::DialogTemplate, id: u16) -> Vec<&platform_win32::dialog::DialogItem> {
    template.items.iter().filter(|item| item.id == id).collect()
}

#[test]
fn the_general_controls_are_in_the_template_once() {
    let template = settings_template();

    let kinds: Vec<_> = (301..=305)
        .map(|id| control(&template, id).iter().map(|item| item.kind).collect::<Vec<_>>())
        .collect();

    assert_eq!(
        kinds,
        [
            vec![ItemKind::HotKey],
            vec![ItemKind::HotKey],
            vec![ItemKind::CheckBox],
            vec![ItemKind::Label],
            vec![ItemKind::Button]
        ]
    );
    let texts: Vec<&str> = [303, 305].map(|id| control(&template, id)[0].text.as_str()).to_vec();
    assert_eq!(texts, ["Start with Windows", "Install\u{2026}"]);
    let captions: Vec<&str> = template
        .items
        .iter()
        .filter(|item| item.kind == ItemKind::Label)
        .map(|item| item.text.as_str())
        .collect();
    assert!(captions.contains(&"Show/hide") && captions.contains(&"Lock/unlock"));
}

#[test]
fn opening_shows_the_drivers_status() {
    let window = MessageWindow::create().unwrap();

    let opened = SettingsWindow::open(
        &window,
        &Settings::default(),
        &gpu_names(),
        &PawnIoStatus::NotInstalled,
        Elevation::Chosen,
        Theme::Light,
    )
    .unwrap();

    assert_eq!(opened.dialog.text(304), "Sensor driver (PawnIO): not installed");
    assert!(opened.dialog.is_enabled(305));
}

#[test]
fn opening_with_an_installed_driver_leaves_install_off() {
    let window = MessageWindow::create().unwrap();
    let installed = PawnIoStatus::Installed {
        version: "2.1.0".to_owned(),
    };

    let opened = SettingsWindow::open(
        &window,
        &Settings::default(),
        &gpu_names(),
        &installed,
        Elevation::Chosen,
        Theme::Light,
    )
    .unwrap();

    assert_eq!(
        opened.dialog.text(304),
        "Sensor driver (PawnIO): installed, version 2.1.0 \u{2713}"
    );
    assert!(!opened.dialog.is_enabled(305));
}

#[test]
fn the_install_button_is_offered_only_when_pawnio_is_missing_or_too_old() {
    let offered = |status: PawnIoStatus| offers_install(&status);

    assert!(offered(PawnIoStatus::NotInstalled));
    assert!(offered(PawnIoStatus::TooOld { version: None }));
    assert!(offered(PawnIoStatus::Unanswered {
        reason: "no answer".to_owned()
    }));
    assert!(!offered(PawnIoStatus::Installed {
        version: "2.1.0".to_owned()
    }));
    assert!(!offered(PawnIoStatus::NeedsAdmin));
    assert_eq!(PAWNIO_URL, "https://pawnio.eu/");
}

#[test]
fn clicking_install_asks_the_ui_to_open_the_page() {
    let window = MessageWindow::create().unwrap();
    let mut opened = open(&window);

    assert_eq!(
        opened.on_event(305, DialogChange::Clicked),
        WindowOutcome::InstallPawnio
    );
}

#[test]
fn opening_fills_the_shortcut_fields_and_the_start_box() {
    let window = MessageWindow::create().unwrap();
    let settings = Settings {
        system: SystemSettings {
            start_with_windows: true,
            ..SystemSettings::default()
        },
        ..Settings::default()
    };

    let opened = SettingsWindow::open(
        &window,
        &settings,
        &gpu_names(),
        &PawnIoStatus::NotInstalled,
        Elevation::Chosen,
        Theme::Light,
    )
    .unwrap();

    assert_eq!(opened.dialog.hotkey(301), hotkey_keys(settings.show_hide));
    assert_eq!(opened.dialog.hotkey(302), hotkey_keys(settings.lock_unlock));
    assert!(opened.dialog.is_checked(303));
}

#[test]
fn a_new_shortcut_in_a_field_previews_and_a_clash_is_refused() {
    let window = MessageWindow::create().unwrap();
    let mut opened = open(&window);
    let keys = |key| {
        hotkey_keys(ShortcutKeys {
            ctrl: true,
            shift: false,
            alt: true,
            key,
        })
    };

    opened.dialog.set_hotkey(301, keys(b'K'));
    let changed = opened.on_event(301, DialogChange::Edited);
    opened.dialog.set_hotkey(302, keys(b'K'));
    let clash = opened.on_event(302, DialogChange::Edited);

    let WindowOutcome::Preview(settings) = changed else {
        panic!("expected a preview, got {changed:?}");
    };
    assert_eq!(settings.show_hide.key, b'K');
    assert_eq!(clash, WindowOutcome::Nothing);
    assert_eq!(
        opened.dialog.text(400),
        "Show/hide and lock/unlock need different shortcuts."
    );
}

#[test]
fn a_ticked_start_box_reaches_the_finished_settings() {
    let window = MessageWindow::create().unwrap();
    let mut opened = open(&window);

    opened.dialog.set_checked(303, true);
    opened.on_event(303, DialogChange::Clicked);
    let outcome = opened.on_event(1, DialogChange::Clicked);

    let WindowOutcome::Finished(settings) = outcome else {
        panic!("expected the end of the edit, got {outcome:?}");
    };
    assert!(settings.system.start_with_windows);
}

#[test]
fn the_tray_box_opens_ticked_and_unticking_it_reaches_the_finished_settings() {
    let window = MessageWindow::create().unwrap();
    let mut opened = open(&window);
    let ticked = opened.dialog.is_checked(306);

    opened.dialog.set_checked(306, false);
    opened.on_event(306, DialogChange::Clicked);
    let outcome = opened.on_event(1, DialogChange::Clicked);

    let WindowOutcome::Finished(settings) = outcome else {
        panic!("expected the end of the edit, got {outcome:?}");
    };
    assert!(ticked);
    assert!(!settings.system.show_tray_icon);
}

#[test]
fn the_admin_box_opens_as_saved_and_ticking_it_reaches_the_finished_settings() {
    let window = MessageWindow::create().unwrap();
    let mut opened = open(&window);
    let ticked = opened.dialog.is_checked(307);

    opened.dialog.set_checked(307, true);
    opened.on_event(307, DialogChange::Clicked);
    let outcome = opened.on_event(1, DialogChange::Clicked);

    let WindowOutcome::Finished(settings) = outcome else {
        panic!("expected the end of the edit, got {outcome:?}");
    };
    assert!(!ticked);
    assert!(settings.system.run_as_administrator);
}

#[test]
fn a_build_that_always_asks_shows_the_admin_box_ticked_and_fixed() {
    let window = MessageWindow::create().unwrap();

    let opened = SettingsWindow::open(
        &window,
        &Settings::default(),
        &gpu_names(),
        &PawnIoStatus::NotInstalled,
        Elevation::Always,
        Theme::Light,
    )
    .unwrap();

    assert!(opened.dialog.is_checked(307));
    assert!(!opened.dialog.is_enabled(307));
}

#[test]
fn the_fixed_admin_box_says_why_in_a_tip_and_the_choosable_one_needs_none() {
    let window = MessageWindow::create().unwrap();
    let always = SettingsWindow::open(
        &window,
        &Settings::default(),
        &gpu_names(),
        &PawnIoStatus::NotInstalled,
        Elevation::Always,
        Theme::Light,
    )
    .unwrap();
    let tip = always.dialog.tooltip(307).unwrap();
    drop(always);

    let chosen = open(&window);

    assert!(tip.contains("always runs as administrator"), "{tip}");
    assert!(tip.contains("Microsoft Store"), "{tip}");
    assert_eq!(chosen.dialog.tooltip(307), None);
}

#[test]
fn b_and_i_name_themselves_in_a_tip() {
    let window = MessageWindow::create().unwrap();

    let opened = open(&window);

    assert_eq!(opened.dialog.tooltip(112).as_deref(), Some("Bold"));
    assert_eq!(opened.dialog.tooltip(113).as_deref(), Some("Italic"));
}

#[test]
fn the_admin_box_is_in_the_general_group_above_the_driver() {
    let template = settings_template();

    let admin = control(&template, 307);
    let driver = control(&template, 304);

    assert_eq!(admin.len(), 1);
    assert_eq!(
        (admin[0].kind, admin[0].text.as_str()),
        (
            ItemKind::CheckBox,
            "Run as administrator (FPS, CPU and memory temperatures)"
        )
    );
    assert!(admin[0].y < driver[0].y);
}

#[test]
fn the_tray_box_is_in_the_general_group_beside_start_with_windows() {
    let template = settings_template();

    let tray = control(&template, 306);
    let start = control(&template, 303);

    assert_eq!(tray.len(), 1);
    assert_eq!(
        (tray[0].kind, tray[0].text.as_str()),
        (ItemKind::CheckBox, "Show tray icon")
    );
    assert_eq!(tray[0].y, start[0].y, "on the same row");
    assert!(tray[0].x >= start[0].x + start[0].width, "after the start box");
}

#[test]
fn an_uninstalled_saved_family_stays_selected_and_visible() {
    let window = MessageWindow::create().unwrap();
    let settings = Settings {
        style: StyleSettings {
            font_family: "A Font Nobody Installed".to_owned(),
            ..Settings::default().style
        },
        ..Settings::default()
    };

    let opened = SettingsWindow::open(
        &window,
        &settings,
        &gpu_names(),
        &PawnIoStatus::NotInstalled,
        Elevation::Chosen,
        Theme::Light,
    )
    .unwrap();

    let list = font_family_list(&installed_font_families().unwrap(), "A Font Nobody Installed");
    let at = opened.dialog.choice(101).unwrap();
    assert_eq!(list.get(at).map(String::as_str), Some("A Font Nobody Installed"));
}

#[test]
fn choosing_a_family_previews_it() {
    let window = MessageWindow::create().unwrap();
    let mut opened = open(&window);
    let list = family_names();
    let segoe = list.iter().position(|name| name == "Segoe UI").unwrap();

    opened.dialog.set_choices(101, &list, segoe);
    let outcome = opened.on_event(101, DialogChange::Selected);

    let WindowOutcome::Preview(settings) = outcome else {
        panic!("expected a preview, got {outcome:?}");
    };
    assert_eq!(settings.style.font_family, "Segoe UI");
}

#[test]
fn a_typed_size_previews_when_valid_and_shows_the_problem_when_not() {
    let window = MessageWindow::create().unwrap();
    let mut opened = open(&window);

    opened.dialog.set_text(102, "20");
    let good = opened.on_event(102, DialogChange::Edited);
    opened.dialog.set_text(102, "99");
    let bad = opened.on_event(102, DialogChange::Edited);

    let WindowOutcome::Preview(settings) = good else {
        panic!("expected a preview, got {good:?}");
    };
    assert_eq!(settings.style.size_pt.to_bits(), 20.0_f32.to_bits());
    assert_eq!(bad, WindowOutcome::Nothing);
    assert_eq!(opened.dialog.text(400), "Font size: enter whole points from 6 to 72.");
    assert_eq!(opened.dialog.text(102), "99", "the typed value is not clamped");
}

#[test]
fn bold_and_italic_boxes_preview_at_once() {
    let window = MessageWindow::create().unwrap();
    let mut opened = open(&window);

    opened.dialog.set_checked(112, false);
    let plain = opened.on_event(112, DialogChange::Clicked);
    opened.dialog.set_checked(113, true);
    let slanted = opened.on_event(113, DialogChange::Clicked);

    let (WindowOutcome::Preview(first), WindowOutcome::Preview(second)) = (&plain, &slanted) else {
        panic!("expected two previews, got {plain:?} and {slanted:?}");
    };
    assert!(!first.style.bold && !first.style.italic);
    assert!(!second.style.bold && second.style.italic);
}

#[test]
fn the_style_section_has_no_change_buttons() {
    let template = settings_template();

    assert!(template.items.iter().all(|item| item.text != "Change\u{2026}"));
    let kind = |id: u16| control(&template, id)[0].kind;
    assert_eq!(kind(101), ItemKind::DropDownList);
    assert_eq!(kind(102), ItemKind::NumberEdit);
    assert_eq!(kind(111), ItemKind::Spin { min: 6, max: 72 });
    for swatch in [103, 105, 108] {
        assert_eq!(kind(swatch), ItemKind::Swatch, "the swatch itself opens its picker");
    }
}

#[test]
fn the_font_row_lines_up_and_its_buttons_are_square_on_screen() {
    let template = settings_template();
    let find = |id: u16| control(&template, id)[0];

    let tops: Vec<i16> = [101, 102, 111, 112, 113, 500].map(|id| find(id).y).to_vec();
    assert!(tops.iter().all(|&top| top == tops[0]), "one top for the row: {tops:?}");
    for id in [102, 111, 112, 113, 500] {
        assert_eq!(find(id).height, 12, "control {id} is a field's height");
    }
    // A dialog unit is about 2 pixels wide and 2.5 tall in Segoe UI, so 15 by 12 units is square.
    for id in [112, 113, 500] {
        assert_eq!((find(id).width, find(id).height), (15, 12), "control {id}");
    }
}

#[test]
fn the_theme_button_is_a_moon_at_the_top_right() {
    let template = settings_template();
    let find = |id: u16| control(&template, id)[0];
    let (theme, bold, cancel) = (find(500), find(112), find(2));

    assert_eq!(
        (theme.kind, theme.text.as_str()),
        (ItemKind::Toggle(Face::Symbols), "\u{E708}")
    );
    assert_eq!(theme.y, bold.y, "on the first row");
    assert_eq!(
        theme.x + theme.width,
        cancel.x + cancel.width,
        "right-aligned with Cancel"
    );
}

#[test]
fn the_window_opens_dark_as_chosen_or_else_as_windows_shows_apps() {
    assert!(opens_dark(Some(Theme::Dark), Theme::Light, true));
    assert!(!opens_dark(Some(Theme::Light), Theme::Dark, true));
    assert!(opens_dark(None, Theme::Dark, true));
    assert!(!opens_dark(None, Theme::Light, true));
    assert!(
        !opens_dark(Some(Theme::Dark), Theme::Dark, false),
        "never dark where Windows cannot draw every control so"
    );
}

#[test]
fn opening_shows_the_look_on_the_window_and_on_its_button() {
    let window = MessageWindow::create().unwrap();
    let chosen = Settings {
        settings_theme: Some(Theme::Dark),
        ..Settings::default()
    };

    let opened = open_in(&window, &chosen, Elevation::Chosen);

    let can = can_be_dark();
    assert_eq!(
        (
            opened.dialog.is_dark(),
            opened.dialog.is_checked(500),
            opened.dialog.is_enabled(500)
        ),
        (can, can, can)
    );
    let tip = opened.dialog.tooltip(500).unwrap();
    assert!(tip.contains(if can { "Dark" } else { "cannot" }), "{tip}");
}

#[test]
fn clicking_the_theme_button_switches_the_window_and_reports_the_choice() {
    let window = MessageWindow::create().unwrap();
    let mut opened = open(&window);

    opened.dialog.set_checked(500, true);
    let dark = (opened.on_event(500, DialogChange::Clicked), opened.dialog.is_dark());
    opened.dialog.set_checked(500, false);
    let light = (opened.on_event(500, DialogChange::Clicked), opened.dialog.is_dark());

    assert_eq!(dark, (WindowOutcome::Theme(Theme::Dark), true));
    assert_eq!(light, (WindowOutcome::Theme(Theme::Light), false));
}

#[test]
fn bold_and_italic_are_b_and_i_buttons_in_their_own_faces() {
    let template = settings_template();
    let find = |id: u16| control(&template, id)[0];
    let (bold, italic) = (find(112), find(113));

    assert_eq!((bold.kind, bold.text.as_str()), (ItemKind::Toggle(Face::Bold), "B"));
    assert_eq!(
        (italic.kind, italic.text.as_str()),
        (ItemKind::Toggle(Face::Italic), "I")
    );
    assert_eq!(bold.y, italic.y, "side by side");
    assert!(bold.x + bold.width < italic.x, "B, then I");
}

#[test]
fn clicking_a_swatch_asks_for_that_colour_and_previews_the_answer() {
    let window = MessageWindow::create().unwrap();
    let mut opened = open(&window);
    // The real picker is modal and would block the test, so a stand-in answers.
    opened.pick_colour = |_, current| {
        assert_eq!(current, 0x0000_FF00, "the picker starts at the text colour");
        Some(0x0012_3456)
    };

    let outcome = opened.on_event(103, DialogChange::Clicked);

    let WindowOutcome::Preview(settings) = outcome else {
        panic!("expected a preview, got {outcome:?}");
    };
    assert_eq!(settings.style.text_rgb, 0x0012_3456);
}

#[test]
fn a_cancelled_colour_picker_changes_nothing_and_each_swatch_has_its_own_colour() {
    let window = MessageWindow::create().unwrap();
    let mut opened = open(&window);
    opened.pick_colour = |_, _| None;

    let cancelled = opened.on_event(105, DialogChange::Clicked);
    opened.pick_colour = |_, current| {
        assert_eq!(current, 0x0000_0000);
        Some(0x00AB_CDEF)
    };
    let background = opened.on_event(108, DialogChange::Clicked);

    assert_eq!(cancelled, WindowOutcome::Nothing);
    let WindowOutcome::Preview(settings) = background else {
        panic!("expected a preview, got {background:?}");
    };
    assert_eq!(settings.style.background_rgb, 0x00AB_CDEF);
    assert_eq!(settings.style.outline_rgb, 0, "the outline swatch was cancelled");
}

#[test]
fn the_problem_line_shares_the_row_of_ok_and_cancel() {
    let template = settings_template();
    let find = |id: u16| template.items.iter().find(|item| item.id == id).unwrap();
    let (problem, ok) = (find(400), find(1));
    let general = template
        .items
        .iter()
        .find(|item| item.kind == ItemKind::GroupBox && item.text == "General")
        .unwrap();

    assert!(problem.x + problem.width <= ok.x, "the problem line ends left of OK");
    assert!(
        problem.y <= ok.y && problem.y + problem.height >= ok.y + ok.height,
        "the problem line spans the buttons' row"
    );
    assert!(problem.height >= 16, "a problem has room for two lines");
    assert!(
        ok.y - (general.y + general.height) <= 6,
        "no empty row between the General group and the buttons"
    );
}

#[test]
fn every_control_fits_inside_the_window() {
    let template = settings_template();

    for item in &template.items {
        assert!(
            item.x >= 0
                && item.y >= 0
                && item.x + item.width <= template.width
                && item.y + item.height <= template.height,
            "{:?} {:?} at ({}, {}) reaches outside the window",
            item.kind,
            item.text,
            item.x,
            item.y
        );
    }
}

#[test]
fn closing_the_window_frees_it_and_trims_the_working_set() {
    let window = MessageWindow::create().unwrap();
    let opened = open(&window);

    close_settings_window(opened).unwrap();
}

#[test]
fn the_about_button_sits_at_the_bottom_left_and_asks_for_the_about_window() {
    let template = settings_template();
    let find = |id: u16| control(&template, id)[0];
    let (about, problem, ok) = (find(501), find(400), find(1));
    let window = MessageWindow::create().unwrap();
    let mut opened = open(&window);

    let outcome = opened.on_event(501, DialogChange::Clicked);

    assert_eq!((about.kind, about.text.as_str()), (ItemKind::Button, "About\u{2026}"));
    assert_eq!(about.y, ok.y, "on the row of OK and Cancel");
    assert!(
        about.x + about.width < problem.x,
        "the problem line sits between About and OK"
    );
    assert_eq!(outcome, WindowOutcome::About);
}
