use std::ptr;
use std::time::Duration;

use windows::Win32::Foundation::{COLORREF, LPARAM, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    ANTIALIASED_QUALITY, COLOR_WINDOWFRAME, CreateCompatibleBitmap, CreateCompatibleDC, CreateFontIndirectW, DeleteDC,
    DeleteObject, GetDC, GetObjectW, GetPixel, GetSysColor, GetTextMetricsW, HGDIOBJ, LOGBRUSH, MapWindowPoints,
    PatBlt, ReleaseDC, SelectObject, TEXTMETRICW, WHITENESS,
};
use windows::Win32::UI::Controls::{CDDS_PREPAINT, NM_CUSTOMDRAW, NMCUSTOMDRAW, NMHDR};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::{VK_DOWN, VK_ESCAPE, VK_UP};
use windows::Win32::UI::WindowsAndMessaging::{
    BN_CLICKED, CB_SETITEMHEIGHT, GetClientRect, GetDlgItem, GetWindowRect, PRF_CLIENT, PRF_ERASEBKGND, PRF_NONCLIENT,
    PostMessageW, SWP_NOSIZE, SWP_NOZORDER, SendMessageW, SetWindowPos, WM_CLOSE, WM_COMMAND, WM_CTLCOLORDLG,
    WM_DPICHANGED, WM_GETFONT, WM_KEYDOWN, WM_NOTIFY, WM_PRINT, WM_PRINTCLIENT, WM_SETFONT,
};

use super::dark::is_light;
use super::{
    Dialog, DialogChange, DialogItem, DialogTemplate, Face, ItemKind, colorref_from_rgb, encode_template,
    rgb_from_colorref,
};
use crate::hotkey::HotkeyKeys;
use crate::placement::{MonitorPlacement, monitors};
use crate::ui::{Flow, MessageWindow, UiEvent, run_message_loop};

const CHECK: u16 = 10;
const EDIT: u16 = 11;
const NUMBER: u16 = 12;
const CHOICE: u16 = 13;
const KEYS: u16 = 14;
const OK: u16 = 1;
const CANCEL: u16 = 2;

fn item(id: u16, kind: ItemKind, text: &str, y: i16) -> DialogItem {
    DialogItem {
        id,
        kind,
        text: text.to_owned(),
        x: 8,
        y,
        width: 80,
        height: 12,
    }
}

fn template() -> DialogTemplate {
    DialogTemplate {
        title: "Test".to_owned(),
        width: 200,
        height: 140,
        items: vec![
            item(0xFFFF, ItemKind::Label, "Name", 4),
            item(CHECK, ItemKind::CheckBox, "On", 18),
            item(EDIT, ItemKind::Edit, "", 32),
            item(NUMBER, ItemKind::NumberEdit, "5", 46),
            item(CHOICE, ItemKind::DropDownList, "", 60),
            item(KEYS, ItemKind::HotKey, "", 74),
            item(OK, ItemKind::DefaultButton, "OK", 100),
            item(CANCEL, ItemKind::Button, "Cancel", 100),
        ],
    }
}

struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl Reader<'_> {
    fn u16(&mut self) -> u16 {
        let value = u16::from_le_bytes([self.bytes[self.at], self.bytes[self.at + 1]]);
        self.at += 2;
        value
    }

    fn i16(&mut self) -> i16 {
        self.u16().cast_signed()
    }

    fn u32(&mut self) -> u32 {
        let low = u32::from(self.u16());
        low | (u32::from(self.u16()) << 16)
    }

    fn text(&mut self) -> String {
        let mut units = Vec::new();
        loop {
            match self.u16() {
                0 => break,
                unit => units.push(unit),
            }
        }
        String::from_utf16(&units).unwrap()
    }

    fn align4(&mut self) {
        self.at = self.at.next_multiple_of(4);
    }
}

struct DecodedItem {
    start: usize,
    style: u32,
    id: u16,
    class: Class,
    text: String,
}

#[derive(Debug, PartialEq, Eq)]
enum Class {
    Atom(u16),
    Name(String),
}

fn decode_items(bytes: &[u8], count: u16) -> Vec<DecodedItem> {
    let mut reader = Reader { bytes, at: 0 };
    reader.u32();
    reader.u32();
    reader.u16();
    for _ in 0..4 {
        reader.u16();
    }
    reader.u16();
    reader.u16();
    reader.text();
    reader.u16();
    reader.text();
    let mut items = Vec::new();
    for _ in 0..count {
        reader.align4();
        let start = reader.at;
        let style = reader.u32();
        reader.u32();
        for _ in 0..4 {
            reader.u16();
        }
        let id = reader.u16();
        let class = if reader.u16() == 0xFFFF {
            Class::Atom(reader.u16())
        } else {
            reader.at -= 2;
            Class::Name(reader.text())
        };
        let text = reader.text();
        assert_eq!(reader.u16(), 0, "no creation data");
        items.push(DecodedItem {
            start,
            style,
            id,
            class,
            text,
        });
    }
    items
}

#[test]
fn the_template_starts_with_the_header_and_counts_its_items() {
    let bytes = encode_template(&template());
    let mut reader = Reader { bytes: &bytes, at: 0 };

    let style = reader.u32();
    let extended = reader.u32();
    let count = reader.u16();
    let (x, y, width, height) = (reader.i16(), reader.i16(), reader.i16(), reader.i16());
    let (menu, class) = (reader.u16(), reader.u16());
    let title = reader.text();
    let point_size = reader.u16();
    let font = reader.text();

    let expected = 0x0000_0040 // DS_SETFONT
        | 0x0000_0080 // DS_MODALFRAME
        | 0x0000_0800 // DS_CENTER
        | 0x8000_0000 // WS_POPUP
        | 0x00C0_0000 // WS_CAPTION
        | 0x0008_0000; // WS_SYSMENU
    assert_eq!(style, expected);
    assert_eq!(extended, 0x0004_0000, "WS_EX_APPWINDOW");
    assert_eq!(count, 8);
    assert_eq!((x, y, width, height), (0, 0, 200, 140));
    assert_eq!((menu, class), (0, 0));
    assert_eq!(title, "Test");
    assert_eq!(point_size, 9);
    assert_eq!(font, "Segoe UI");
}

#[test]
fn every_item_starts_on_a_four_byte_boundary() {
    let bytes = encode_template(&template());

    let items = decode_items(&bytes, 8);

    assert_eq!(items.len(), 8);
    for decoded in &items {
        assert_eq!(decoded.start % 4, 0, "item {} starts at {}", decoded.id, decoded.start);
    }
}

#[test]
fn standard_controls_use_class_atoms_and_the_hotkey_field_its_class_name() {
    let bytes = encode_template(&template());

    let items = decode_items(&bytes, 8);

    let find = |id: u16| items.iter().find(|decoded| decoded.id == id).unwrap();
    assert_eq!(find(0xFFFF).class, Class::Atom(0x0082));
    assert_eq!(find(CHECK).class, Class::Atom(0x0080));
    assert_eq!(find(EDIT).class, Class::Atom(0x0081));
    assert_eq!(find(CHOICE).class, Class::Atom(0x0085));
    assert_eq!(find(KEYS).class, Class::Name("msctls_hotkey32".to_owned()));
    assert_ne!(find(NUMBER).style & 0x2000, 0, "ES_NUMBER");
    assert_eq!(find(NUMBER).text, "5");
    for input in [CHECK, EDIT, NUMBER, CHOICE, KEYS, OK, CANCEL] {
        assert_ne!(find(input).style & 0x0001_0000, 0, "WS_TABSTOP on {input}");
    }
}

fn open_with(window: &MessageWindow) -> Dialog {
    Dialog::open(window, &template()).unwrap()
}

fn loop_events(window: &MessageWindow, exit_on: impl Fn(UiEvent) -> bool) -> Vec<UiEvent> {
    let mut seen = Vec::new();
    run_message_loop(window, &mut |event| {
        seen.push(event);
        if exit_on(event) { Flow::Exit } else { Flow::Continue }
    });
    seen
}

#[test]
fn values_set_from_code_read_back() {
    let window = MessageWindow::create().unwrap();
    let dialog = open_with(&window);
    let keys = HotkeyKeys {
        ctrl: true,
        shift: true,
        alt: false,
        key: b'O',
    };

    dialog.set_text(EDIT, "hello");
    dialog.set_checked(CHECK, true);
    dialog.set_choices(CHOICE, &["a".to_owned(), "b".to_owned(), "c".to_owned()], 1);
    dialog.set_hotkey(KEYS, keys);

    assert_eq!(dialog.text(EDIT), "hello");
    assert_eq!(dialog.text(NUMBER), "5");
    assert!(dialog.is_checked(CHECK));
    assert_eq!(dialog.choice(CHOICE), Some(1));
    assert_eq!(dialog.hotkey(KEYS), keys);
}

#[test]
fn setting_a_value_from_code_is_not_reported_as_a_change() {
    let window = MessageWindow::create().unwrap();
    let dialog = open_with(&window);

    dialog.set_text(EDIT, "typed by code");
    dialog.set_checked(CHECK, true);
    dialog.set_choices(CHOICE, &["a".to_owned(), "b".to_owned()], 0);
    window.sink().send(UiEvent::Wake);
    let seen = loop_events(&window, |event| event == UiEvent::Wake);

    assert_eq!(seen, [UiEvent::Wake]);
}

#[test]
fn a_click_reaches_the_loop() {
    let window = MessageWindow::create().unwrap();
    let dialog = open_with(&window);
    // SAFETY: the dialog is live.
    let control = unsafe { GetDlgItem(Some(dialog.window), i32::from(OK)) }.unwrap();
    let wparam = WPARAM((usize::try_from(BN_CLICKED).unwrap() << 16) | usize::from(OK));
    let lparam = LPARAM(control.0.expose_provenance().cast_signed());

    // SAFETY: the dialog is live; the message is the one a button click sends.
    unsafe { SendMessageW(dialog.window, WM_COMMAND, Some(wparam), Some(lparam)) };
    window.sink().send(UiEvent::Wake);
    let seen = loop_events(&window, |event| event == UiEvent::Wake);

    assert_eq!(
        seen,
        [
            UiEvent::Dialog {
                control: OK,
                change: DialogChange::Clicked
            },
            UiEvent::Wake
        ]
    );
}

#[test]
fn closing_the_dialog_is_a_cancel() {
    let window = MessageWindow::create().unwrap();
    let dialog = open_with(&window);

    // SAFETY: the dialog is live; WM_CLOSE carries no data.
    unsafe { SendMessageW(dialog.window, WM_CLOSE, None, None) };
    window.sink().send(UiEvent::Wake);
    let seen = loop_events(&window, |event| event == UiEvent::Wake);

    assert_eq!(
        seen,
        [
            UiEvent::Dialog {
                control: CANCEL,
                change: DialogChange::Clicked
            },
            UiEvent::Wake
        ]
    );
}

#[test]
fn escape_goes_through_the_loop_as_a_cancel() {
    let window = MessageWindow::create().unwrap();
    let dialog = open_with(&window);
    // SAFETY: the dialog is live.
    let edit = unsafe { GetDlgItem(Some(dialog.window), i32::from(EDIT)) }.unwrap();
    // SAFETY: the control is live; the message is a key press.
    unsafe { PostMessageW(Some(edit), WM_KEYDOWN, WPARAM(usize::from(VK_ESCAPE.0)), LPARAM(0)) }.unwrap();
    // A timer ends the loop if Escape never arrives, so a failure is a red test and not a hang.
    window.set_tick(Duration::from_millis(1500)).unwrap();

    let seen = loop_events(&window, |event| matches!(event, UiEvent::Dialog { .. } | UiEvent::Tick));

    assert_eq!(
        seen,
        [UiEvent::Dialog {
            control: CANCEL,
            change: DialogChange::Clicked
        }]
    );
}

#[test]
fn colours_swap_their_red_and_blue_bytes_for_colorref() {
    assert_eq!(colorref_from_rgb(0x00FF_8000), 0x0000_80FF);
    assert_eq!(rgb_from_colorref(0x0000_80FF), 0x00FF_8000);
}

#[test]
fn a_disabled_control_reads_back_as_disabled() {
    let window = MessageWindow::create().unwrap();
    let dialog = open_with(&window);

    dialog.set_enabled(CHECK, false);

    assert!(!dialog.is_enabled(CHECK));
    assert!(dialog.is_enabled(EDIT));
}

#[test]
fn a_tooltip_reads_back_and_a_control_without_one_has_none() {
    let window = MessageWindow::create().unwrap();
    let dialog = open_with(&window);

    dialog.set_tooltip(CHECK, "Why it is on");

    assert_eq!(dialog.tooltip(CHECK).as_deref(), Some("Why it is on"));
    assert_eq!(dialog.tooltip(EDIT), None);
}

#[test]
fn a_greyed_control_keeps_its_tooltip_through_the_dialog() {
    let window = MessageWindow::create().unwrap();
    let dialog = open_with(&window);
    dialog.set_tooltip(CHECK, "Why it is greyed");

    dialog.set_enabled(CHECK, false);

    // A greyed control gets no mouse messages and the dialog gets them instead, so a tip must cover its place there.
    assert_eq!(dialog.tip_over_place_of(CHECK), Some(usize::from(CHECK)));
}

#[test]
fn a_greyed_controls_tip_follows_it_when_a_dpi_change_moves_it() {
    let window = MessageWindow::create().unwrap();
    let dialog = open_with(&window);
    dialog.set_tooltip(CHECK, "Why it is greyed");
    dialog.set_enabled(CHECK, false);
    // SAFETY: the dialog and its control are live; the control moves as a rescale would move it.
    unsafe {
        let control = GetDlgItem(Some(dialog.window), i32::from(CHECK)).unwrap();
        SetWindowPos(control, None, 20, 150, 0, 0, SWP_NOSIZE | SWP_NOZORDER).unwrap();
    }

    pretend_dpi_change(&window, &dialog);

    assert_eq!(dialog.tip_over_place_of(CHECK), Some(usize::from(CHECK)));
}

/// Sends the message Windows sends when the dialog moves to a monitor of another scale, with the window's own
/// rectangle, and waits until what it posted is handled.
fn pretend_dpi_change(window: &MessageWindow, dialog: &Dialog) {
    // SAFETY: the dialog is live; the arguments are its DPI twice and a pointer to its rectangle, a live local.
    unsafe {
        let mut rect = RECT::default();
        GetWindowRect(dialog.window, &raw mut rect).unwrap();
        let dpi = usize::try_from(GetDpiForWindow(dialog.window)).unwrap();
        SendMessageW(
            dialog.window,
            WM_DPICHANGED,
            Some(WPARAM(dpi | (dpi << 16))),
            Some(LPARAM(ptr::from_ref(&rect).expose_provenance().cast_signed())),
        );
    }
    // A timer comes only once the messages posted before it are handled.
    window.set_tick(Duration::from_millis(50)).unwrap();
    loop_events(window, |event| event == UiEvent::Tick);
}

const SIZE: u16 = 20;
const SIZE_ARROWS: u16 = 21;
const SWATCH: u16 = 22;

fn spin_template() -> DialogTemplate {
    DialogTemplate {
        title: "Test".to_owned(),
        width: 200,
        height: 80,
        items: vec![
            item(SIZE, ItemKind::NumberEdit, "14", 4),
            item(SIZE_ARROWS, ItemKind::Spin { min: 6, max: 72 }, "", 4),
            item(SWATCH, ItemKind::Swatch, "", 20),
            item(OK, ItemKind::DefaultButton, "OK", 50),
        ],
    }
}

fn press(dialog: &Dialog, id: u16, key: u16) {
    // SAFETY: the dialog is live.
    let control = unsafe { GetDlgItem(Some(dialog.window), i32::from(id)) }.unwrap();
    // SAFETY: the control is live; the message is a key press.
    unsafe { SendMessageW(control, WM_KEYDOWN, Some(WPARAM(usize::from(key))), Some(LPARAM(0))) };
}

#[test]
fn the_arrows_are_the_size_boxes_buddy_with_their_range() {
    let window = MessageWindow::create().unwrap();
    let dialog = Dialog::open(&window, &spin_template()).unwrap();

    assert_eq!(dialog.spin_buddy(SIZE_ARROWS), Some(SIZE));
    assert_eq!(dialog.spin_range(SIZE_ARROWS), Some((6, 72)));
    assert_eq!(dialog.spin_buddy(SIZE), None, "an edit has no buddy");
    assert_eq!(dialog.text(SIZE), "14");
}

#[test]
fn the_arrow_keys_step_by_one_and_stop_at_the_range() {
    let window = MessageWindow::create().unwrap();
    let dialog = Dialog::open(&window, &spin_template()).unwrap();

    press(&dialog, SIZE, VK_UP.0);
    let up = dialog.text(SIZE);
    dialog.set_text(SIZE, "72");
    press(&dialog, SIZE, VK_UP.0);
    let at_top = dialog.text(SIZE);
    dialog.set_text(SIZE, "6");
    press(&dialog, SIZE, VK_DOWN.0);
    let at_bottom = dialog.text(SIZE);

    assert_eq!((up.as_str(), at_top.as_str(), at_bottom.as_str()), ("15", "72", "6"));
}

#[test]
fn stepping_reports_the_size_box_as_edited() {
    let window = MessageWindow::create().unwrap();
    let dialog = Dialog::open(&window, &spin_template()).unwrap();

    press(&dialog, SIZE, VK_UP.0);
    window.sink().send(UiEvent::Wake);
    let seen = loop_events(&window, |event| event == UiEvent::Wake);

    assert!(
        seen.contains(&UiEvent::Dialog {
            control: SIZE,
            change: DialogChange::Edited
        }),
        "got {seen:?}"
    );
}

#[test]
fn the_arrows_and_swatch_are_built_for_the_keyboard_and_the_mouse() {
    let bytes = encode_template(&spin_template());

    let items = decode_items(&bytes, 4);

    let find = |id: u16| items.iter().find(|decoded| decoded.id == id).unwrap();
    let arrows = find(SIZE_ARROWS);
    assert_eq!(arrows.class, Class::Name("msctls_updown32".to_owned()));
    // UDS_SETBUDDYINT | UDS_ALIGNRIGHT | UDS_ARROWKEYS | UDS_NOTHOUSANDS
    assert_eq!(arrows.style & 0x0000_00A6, 0x0000_00A6, "style {:#x}", arrows.style);
    assert_eq!(
        arrows.style & 0x0001_0000,
        0,
        "the arrows are not a tab stop: the box is"
    );
    let swatch = find(SWATCH);
    assert_eq!(swatch.class, Class::Atom(0x0080), "a button, so Space presses it");
    assert_eq!(swatch.style & 0xF, 0xB, "BS_OWNERDRAW");
    assert_ne!(swatch.style & 0x0001_0000, 0, "WS_TABSTOP");
}

#[test]
fn a_click_on_a_swatch_reaches_the_loop() {
    let window = MessageWindow::create().unwrap();
    let dialog = Dialog::open(&window, &spin_template()).unwrap();
    dialog.set_swatch(SWATCH, 0x0012_3456);
    // SAFETY: the dialog is live.
    let control = unsafe { GetDlgItem(Some(dialog.window), i32::from(SWATCH)) }.unwrap();
    let wparam = WPARAM((usize::try_from(BN_CLICKED).unwrap() << 16) | usize::from(SWATCH));
    let lparam = LPARAM(control.0.expose_provenance().cast_signed());

    // SAFETY: the dialog is live; the message is the one a button click sends.
    unsafe { SendMessageW(dialog.window, WM_COMMAND, Some(wparam), Some(lparam)) };
    window.sink().send(UiEvent::Wake);
    let seen = loop_events(&window, |event| event == UiEvent::Wake);

    assert_eq!(
        seen,
        [
            UiEvent::Dialog {
                control: SWATCH,
                change: DialogChange::Clicked
            },
            UiEvent::Wake
        ]
    );
}

const BOLD: u16 = 30;
const ITALIC: u16 = 31;

fn toggle_template() -> DialogTemplate {
    DialogTemplate {
        title: "Test".to_owned(),
        width: 200,
        height: 60,
        items: vec![
            item(BOLD, ItemKind::Toggle(Face::Bold), "B", 4),
            item(ITALIC, ItemKind::Toggle(Face::Italic), "I", 20),
            item(OK, ItemKind::DefaultButton, "OK", 40),
        ],
    }
}

#[test]
fn a_toggle_is_a_push_like_check_box_the_keyboard_reaches() {
    let bytes = encode_template(&toggle_template());

    let items = decode_items(&bytes, 3);

    let bold = items.iter().find(|decoded| decoded.id == BOLD).unwrap();
    assert_eq!(bold.class, Class::Atom(0x0080), "a button");
    assert_eq!(bold.style & 0xF, 0x3, "BS_AUTOCHECKBOX");
    assert_ne!(bold.style & 0x1000, 0, "BS_PUSHLIKE");
    assert_ne!(bold.style & 0x0001_0000, 0, "WS_TABSTOP");
    assert_eq!(bold.text, "B");
}

#[test]
fn a_toggle_reads_and_sets_like_a_check_box_and_wears_its_face() {
    let window = MessageWindow::create().unwrap();
    let dialog = Dialog::open(&window, &toggle_template()).unwrap();

    dialog.set_checked(BOLD, true);

    assert!(dialog.is_checked(BOLD) && !dialog.is_checked(ITALIC));
    let (bold, italic, ok) = (
        dialog.font_of(BOLD).unwrap(),
        dialog.font_of(ITALIC).unwrap(),
        dialog.font_of(OK).unwrap(),
    );
    assert_eq!((bold.lfWeight, bold.lfItalic), (700, 0), "B is bold");
    assert_eq!(italic.lfItalic, 1, "I is italic");
    assert!(italic.lfWeight < 700, "I is not bold");
    assert_eq!(
        (bold.lfHeight, bold.lfFaceName),
        (ok.lfHeight, ok.lfFaceName),
        "the dialog's own font and size"
    );
}

#[test]
fn a_toggle_gets_its_face_back_after_windows_resets_the_fonts_for_a_new_dpi() {
    let window = MessageWindow::create().unwrap();
    let dialog = Dialog::open(&window, &toggle_template()).unwrap();
    // SAFETY: the dialog and its control are live; the messages are a font query and the font change Windows makes
    // to every control after a DPI change.
    unsafe {
        let control = GetDlgItem(Some(dialog.window), i32::from(BOLD)).unwrap();
        let font = SendMessageW(dialog.window, WM_GETFONT, None, None).0.cast_unsigned();
        SendMessageW(control, WM_SETFONT, Some(WPARAM(font)), Some(LPARAM(0)));
    }

    pretend_dpi_change(&window, &dialog);

    assert_eq!(dialog.font_of(BOLD).unwrap().lfWeight, 700);
}

const SYMBOL: u16 = 32;

#[test]
fn a_symbol_toggle_draws_in_windows_symbol_font() {
    let window = MessageWindow::create().unwrap();
    let template = DialogTemplate {
        title: "Test".to_owned(),
        width: 100,
        height: 40,
        items: vec![item(SYMBOL, ItemKind::Toggle(Face::Symbols), "\u{E708}", 4)],
    };

    let dialog = Dialog::open(&window, &template).unwrap();

    let font = dialog.font_of(SYMBOL).unwrap();
    let end = font.lfFaceName.iter().position(|&unit| unit == 0).unwrap();
    assert_eq!(String::from_utf16_lossy(&font.lfFaceName[..end]), "Segoe MDL2 Assets");
}

#[test]
fn a_dark_dialog_paints_its_background_dark_and_light_again() {
    let window = MessageWindow::create().unwrap();
    let dialog = open_with(&window);

    dialog.set_dark(true);
    let dark = (dialog.is_dark(), background_colour(&dialog));
    dialog.set_dark(false);
    let light = (dialog.is_dark(), background_colour(&dialog));

    assert_eq!(dark, (true, 0x0020_2020));
    assert!(!light.0);
    assert_ne!(light.1, 0x0020_2020);
}

#[test]
fn a_dialog_opened_dark_is_dark_from_the_start() {
    let window = MessageWindow::create().unwrap();

    let dialog = Dialog::open_at(&window, &template(), None, true).unwrap();

    assert_eq!((dialog.is_dark(), background_colour(&dialog)), (true, 0x0020_2020));
}

#[test]
fn a_dark_dialog_paints_its_hotkey_field_dark_and_light_again() {
    let window = MessageWindow::create().unwrap();
    let dialog = open_with(&window);

    dialog.set_dark(true);
    let dark = printed_pixel(&dialog, KEYS, (2, 2));
    dialog.set_dark(false);
    let light = printed_pixel(&dialog, KEYS, (2, 2));

    assert_eq!(
        (dark, light),
        (0x002B_2B2B, 0x00FF_FFFF),
        "the field's colour, dark then light"
    );
}

#[test]
fn a_dark_dialog_frames_its_swatches_in_grey() {
    let window = MessageWindow::create().unwrap();
    let dialog = Dialog::open(&window, &spin_template()).unwrap();
    dialog.set_swatch(SWATCH, 0x0000_0000);

    let light = printed_pixel(&dialog, SWATCH, (0, 0));
    dialog.set_dark(true);
    let dark = printed_pixel(&dialog, SWATCH, (0, 0));

    // SAFETY: reading a system colour has no preconditions.
    assert_eq!(light, unsafe { GetSysColor(COLOR_WINDOWFRAME) });
    assert_eq!(
        dark, DARK_BORDER,
        "edged like every field, which still sets a black swatch apart"
    );
}

#[test]
fn text_is_light_when_it_reads_on_a_dark_background() {
    assert!(is_light(COLORREF(0x00FF_FFFF)));
    assert!(is_light(COLORREF(0x00C0_C0C0)));
    assert!(!is_light(COLORREF(0x0000_0000)));
    assert!(!is_light(COLORREF(0x0020_2020)));
}

/// The colour of the brush the dialog paints its background with now.
fn background_colour(dialog: &Dialog) -> u32 {
    // SAFETY: the dialog is live; the device context is the screen's, released at once; the brush is the dialog's or a
    // system one, only described.
    unsafe {
        let screen = GetDC(None);
        let brush = SendMessageW(
            dialog.window,
            WM_CTLCOLORDLG,
            Some(WPARAM(screen.0.expose_provenance())),
            Some(LPARAM(dialog.window.0.expose_provenance().cast_signed())),
        )
        .0;
        ReleaseDC(None, screen);
        let mut description = LOGBRUSH::default();
        let size = i32::try_from(size_of::<LOGBRUSH>()).unwrap();
        GetObjectW(
            HGDIOBJ(ptr::with_exposed_provenance_mut(brush.cast_unsigned())),
            size,
            Some(ptr::from_mut(&mut description).cast()),
        );
        description.lbColor.0
    }
}

/// The colour control `id` paints at `(x, y)` of its client area when asked to print itself onto white.
fn printed_pixel(dialog: &Dialog, id: u16, (x, y): (i32, i32)) -> u32 {
    // SAFETY: the dialog and control are live; the device context and bitmap are made, used, and freed here.
    unsafe {
        let control = GetDlgItem(Some(dialog.window), i32::from(id)).unwrap();
        let mut area = RECT::default();
        GetClientRect(control, &raw mut area).unwrap();
        let screen = GetDC(None);
        let memory = CreateCompatibleDC(Some(screen));
        let bitmap = CreateCompatibleBitmap(screen, area.right, area.bottom);
        ReleaseDC(None, screen);
        let before = SelectObject(memory, bitmap.into());
        PatBlt(memory, 0, 0, area.right, area.bottom, WHITENESS).unwrap();
        SendMessageW(
            control,
            WM_PRINTCLIENT,
            Some(WPARAM(memory.0.expose_provenance())),
            Some(LPARAM((PRF_CLIENT | PRF_ERASEBKGND) as isize)),
        );
        let colour = GetPixel(memory, x, y).0;
        SelectObject(memory, before);
        DeleteObject(bitmap.into()).unwrap();
        DeleteDC(memory).unwrap();
        colour
    }
}

#[test]
fn a_dialog_opens_at_a_saved_place_and_says_where_it_is() {
    let window = MessageWindow::create().unwrap();
    let first = monitors().into_iter().next().expect("a monitor");
    let place = MonitorPlacement {
        monitor: first.name,
        x: 40,
        y: 30,
    };

    let dialog = Dialog::open_at(&window, &template(), Some(&place), false).unwrap();

    assert_eq!(dialog.placement(), Some(place));
}

#[test]
fn a_dialog_whose_saved_monitor_is_gone_opens_where_windows_centres_it() {
    let window = MessageWindow::create().unwrap();
    let gone = MonitorPlacement {
        monitor: String::from(r"\.\DISPLAY99"),
        x: 40,
        y: 30,
    };

    let centred = Dialog::open(&window, &template()).unwrap().placement();
    let fallen_back = Dialog::open_at(&window, &template(), Some(&gone), false)
        .unwrap()
        .placement();

    assert!(centred.is_some());
    assert_eq!(fallen_back, centred);
}

const FIELD_CHOICE: u16 = 60;
const FIELD_EDIT: u16 = 61;
const FIELD_KEYS: u16 = 62;

/// A drop-down list and two fields on one row, as the settings window's font row has them.
fn field_row_template() -> DialogTemplate {
    let at = |id: u16, kind: ItemKind, x: i16, height: i16| DialogItem {
        id,
        kind,
        text: String::new(),
        x,
        y: 5,
        width: 60,
        height,
    };
    DialogTemplate {
        title: "Test".to_owned(),
        width: 220,
        height: 40,
        items: vec![
            at(FIELD_CHOICE, ItemKind::DropDownList, 4, 80),
            at(FIELD_EDIT, ItemKind::Edit, 70, 12),
            at(FIELD_KEYS, ItemKind::HotKey, 140, 12),
        ],
    }
}

/// Control `id`'s outer rectangle, in screen pixels.
fn outer_rect(dialog: &Dialog, id: u16) -> RECT {
    let mut rect = RECT::default();
    // SAFETY: the dialog and control are live; `rect` is a live local.
    unsafe {
        let control = GetDlgItem(Some(dialog.window), i32::from(id)).unwrap();
        GetWindowRect(control, &raw mut rect).unwrap();
    }
    rect
}

/// The space above and below control `id`'s text area, in pixels.
fn gaps_around_text(dialog: &Dialog, id: u16) -> (i32, i32) {
    let outer = outer_rect(dialog, id);
    // SAFETY: the dialog and control are live; the rectangle and point are live locals.
    unsafe {
        let control = GetDlgItem(Some(dialog.window), i32::from(id)).unwrap();
        let mut client = RECT::default();
        GetClientRect(control, &raw mut client).unwrap();
        let mut origin = [POINT::default()];
        MapWindowPoints(Some(control), None, &mut origin);
        let top = origin[0].y - outer.top;
        (top, outer.bottom - (origin[0].y + client.bottom))
    }
}

#[test]
fn a_drop_down_list_closes_to_the_height_of_the_fields_beside_it() {
    let window = MessageWindow::create().unwrap();

    let dialog = Dialog::open(&window, &field_row_template()).unwrap();

    let (choice, edit) = (outer_rect(&dialog, FIELD_CHOICE), outer_rect(&dialog, FIELD_EDIT));
    assert_eq!(
        (choice.top, choice.bottom),
        (edit.top, edit.bottom),
        "one row, one height"
    );
}

/// A field's text is drawn at the top of its text area, so the line sits in the middle only when that area is one
/// line tall, with as much room above it as below.
fn assert_text_in_the_middle(dialog: &Dialog, id: u16) {
    let (above, below) = gaps_around_text(dialog, id);
    let line = line_height(dialog, id);
    let outer = outer_rect(dialog, id);
    let text_area = outer.bottom - outer.top - above - below;
    assert_eq!(text_area, line, "field {id}: the text area is one line tall");
    assert!(
        (above - below).abs() <= 1,
        "field {id}: {above} px above the text, {below} px below"
    );
}

/// How tall a line of text is in control `id`'s font, in pixels.
fn line_height(dialog: &Dialog, id: u16) -> i32 {
    // SAFETY: the dialog and control are live; the device context is the control's, released at once, with its font
    // put back first.
    unsafe {
        let control = GetDlgItem(Some(dialog.window), i32::from(id)).unwrap();
        let font = SendMessageW(control, WM_GETFONT, None, None).0;
        let dc = GetDC(Some(control));
        let before = SelectObject(dc, HGDIOBJ(ptr::with_exposed_provenance_mut(font.cast_unsigned())));
        let mut metrics = TEXTMETRICW::default();
        GetTextMetricsW(dc, &raw mut metrics).unwrap();
        SelectObject(dc, before);
        ReleaseDC(Some(control), dc);
        metrics.tmHeight
    }
}

#[test]
fn a_fields_text_line_sits_in_the_middle_of_its_box() {
    let window = MessageWindow::create().unwrap();

    let dialog = Dialog::open(&window, &field_row_template()).unwrap();

    assert_text_in_the_middle(&dialog, FIELD_EDIT);
    assert_text_in_the_middle(&dialog, FIELD_KEYS);
}

#[test]
fn a_fields_text_stays_in_the_middle_in_a_new_font() {
    let window = MessageWindow::create().unwrap();
    let dialog = Dialog::open(&window, &field_row_template()).unwrap();
    let mut smaller = dialog.font_of(FIELD_EDIT).unwrap();
    smaller.lfHeight = smaller.lfHeight * 2 / 3;

    // SAFETY: the description is a live local; the control is live; the font outlives the dialog, deleted at the end.
    let font = unsafe { CreateFontIndirectW(&raw const smaller) };
    // SAFETY: as above.
    unsafe {
        let control = GetDlgItem(Some(dialog.window), i32::from(FIELD_EDIT)).unwrap();
        SendMessageW(
            control,
            WM_SETFONT,
            Some(WPARAM(font.0.expose_provenance())),
            Some(LPARAM(1)),
        );
    }

    assert_text_in_the_middle(&dialog, FIELD_EDIT);
    drop(dialog);
    // SAFETY: the font was made above and its control is gone.
    unsafe { DeleteObject(font.into()) }.unwrap();
}

#[test]
fn a_drop_down_list_closes_to_the_fields_height_again_after_a_dpi_change() {
    let window = MessageWindow::create().unwrap();
    let dialog = Dialog::open(&window, &field_row_template()).unwrap();
    // SAFETY: the dialog and control are live; the arguments are the closed box's id (-1) and a height in pixels.
    unsafe {
        let control = GetDlgItem(Some(dialog.window), i32::from(FIELD_CHOICE)).unwrap();
        SendMessageW(control, CB_SETITEMHEIGHT, Some(WPARAM(usize::MAX)), Some(LPARAM(6)));
    }

    pretend_dpi_change(&window, &dialog);

    let (choice, edit) = (outer_rect(&dialog, FIELD_CHOICE), outer_rect(&dialog, FIELD_EDIT));
    assert_eq!((choice.top, choice.bottom), (edit.top, edit.bottom));
}

#[test]
fn a_drop_down_list_keeps_the_fields_height_through_a_theme_change() {
    // At the monitor's own scale: at 100 % Windows' own height happens to be the field's.
    crate::dpi::enable_per_monitor_awareness().ok();
    let window = MessageWindow::create().unwrap();
    let dialog = Dialog::open(&window, &field_row_template()).unwrap();

    dialog.set_dark(true);
    let dark = (outer_rect(&dialog, FIELD_CHOICE), outer_rect(&dialog, FIELD_EDIT));
    dialog.set_dark(false);
    let light = (outer_rect(&dialog, FIELD_CHOICE), outer_rect(&dialog, FIELD_EDIT));

    for (choice, edit) in [dark, light] {
        assert_eq!((choice.top, choice.bottom), (edit.top, edit.bottom));
    }
}

/// The dark border every field and button gets, as a `COLORREF`.
const DARK_BORDER: u32 = 0x003F_3F3F;
const DARK_FIELD: u32 = 0x002B_2B2B;

/// The colour control `id` paints at `(x, y)` of its whole window, frame included, when asked to print itself.
fn printed_frame_pixel(dialog: &Dialog, id: u16, (x, y): (i32, i32)) -> u32 {
    let outer = outer_rect(dialog, id);
    // SAFETY: the dialog and control are live; the device context and bitmap are made, used, and freed here.
    unsafe {
        let control = GetDlgItem(Some(dialog.window), i32::from(id)).unwrap();
        let screen = GetDC(None);
        let memory = CreateCompatibleDC(Some(screen));
        let bitmap = CreateCompatibleBitmap(screen, outer.right - outer.left, outer.bottom - outer.top);
        ReleaseDC(None, screen);
        let before = SelectObject(memory, bitmap.into());
        PatBlt(
            memory,
            0,
            0,
            outer.right - outer.left,
            outer.bottom - outer.top,
            WHITENESS,
        )
        .unwrap();
        SendMessageW(
            control,
            WM_PRINT,
            Some(WPARAM(memory.0.expose_provenance())),
            Some(LPARAM((PRF_NONCLIENT | PRF_CLIENT | PRF_ERASEBKGND) as isize)),
        );
        let colour = GetPixel(memory, x, y).0;
        SelectObject(memory, before);
        DeleteObject(bitmap.into()).unwrap();
        DeleteDC(memory).unwrap();
        colour
    }
}

#[test]
fn a_dark_field_has_a_muted_border_around_the_field_colour() {
    let window = MessageWindow::create().unwrap();
    let dialog = Dialog::open(&window, &field_row_template()).unwrap();
    let middle = (outer_rect(&dialog, FIELD_EDIT).right - outer_rect(&dialog, FIELD_EDIT).left) / 2;

    let light = printed_frame_pixel(&dialog, FIELD_EDIT, (middle, 0));
    dialog.set_dark(true);

    for id in [FIELD_EDIT, FIELD_KEYS] {
        assert_eq!(
            printed_frame_pixel(&dialog, id, (middle, 0)),
            DARK_BORDER,
            "field {id}'s border"
        );
        assert_eq!(
            printed_frame_pixel(&dialog, id, (middle, 2)),
            DARK_FIELD,
            "field {id}'s room above its text"
        );
    }
    assert_ne!(light, DARK_BORDER, "a light field keeps Windows' border");
}

#[test]
fn a_dark_drop_down_list_has_the_same_muted_border() {
    let window = MessageWindow::create().unwrap();
    let dialog = Dialog::open(&window, &field_row_template()).unwrap();

    let light = printed_pixel(&dialog, FIELD_CHOICE, (20, 0));
    dialog.set_dark(true);
    let dark = printed_pixel(&dialog, FIELD_CHOICE, (20, 0));

    assert_eq!(dark, DARK_BORDER);
    assert_ne!(light, DARK_BORDER);
}

/// What the dialog answers when Windows asks how to draw button `id`, and the colours it drew at the top edge and just
/// inside the left edge.
fn custom_drawn(dialog: &Dialog, id: u16) -> (isize, u32, u32) {
    let outer = outer_rect(dialog, id);
    let (width, height) = (outer.right - outer.left, outer.bottom - outer.top);
    // SAFETY: the dialog and control are live; the device context and bitmap are made, used, and freed here; the
    // request is a live local for the call.
    unsafe {
        let control = GetDlgItem(Some(dialog.window), i32::from(id)).unwrap();
        let screen = GetDC(None);
        let memory = CreateCompatibleDC(Some(screen));
        let bitmap = CreateCompatibleBitmap(screen, width, height);
        ReleaseDC(None, screen);
        let before = SelectObject(memory, bitmap.into());
        PatBlt(memory, 0, 0, width, height, WHITENESS).unwrap();
        let request = NMCUSTOMDRAW {
            hdr: NMHDR {
                hwndFrom: control,
                idFrom: usize::from(id),
                code: NM_CUSTOMDRAW,
            },
            dwDrawStage: CDDS_PREPAINT,
            hdc: memory,
            rc: RECT {
                left: 0,
                top: 0,
                right: width,
                bottom: height,
            },
            ..NMCUSTOMDRAW::default()
        };
        let answer = SendMessageW(
            dialog.window,
            WM_NOTIFY,
            Some(WPARAM(usize::from(id))),
            Some(LPARAM(ptr::from_ref(&request).expose_provenance().cast_signed())),
        )
        .0;
        let (edge, fill) = (GetPixel(memory, width / 2, 0).0, GetPixel(memory, 3, height / 2).0);
        SelectObject(memory, before);
        DeleteObject(bitmap.into()).unwrap();
        DeleteDC(memory).unwrap();
        (answer, edge, fill)
    }
}

#[test]
fn a_dark_dialog_draws_its_buttons_with_a_muted_border_and_shows_a_toggle_that_is_on() {
    let window = MessageWindow::create().unwrap();
    let dialog = Dialog::open(&window, &toggle_template()).unwrap();

    let light = custom_drawn(&dialog, OK);
    dialog.set_dark(true);
    dialog.set_checked(BOLD, true);
    let (ok, bold, italic) = (
        custom_drawn(&dialog, OK),
        custom_drawn(&dialog, BOLD),
        custom_drawn(&dialog, ITALIC),
    );

    assert_eq!(light.0, 0, "Windows draws a light button");
    assert_eq!((ok.0, ok.1), (4, DARK_BORDER), "skip Windows' drawing; a muted border");
    assert_eq!((bold.1, italic.1), (DARK_BORDER, DARK_BORDER));
    assert_ne!(bold.2, italic.2, "B is on, I is not");
}

#[test]
fn a_dark_hotkey_field_draws_its_text_with_grey_smoothing() {
    let window = MessageWindow::create().unwrap();
    let dialog = open_with(&window);

    let light = dialog.font_of(KEYS).unwrap().lfQuality;
    dialog.set_dark(true);
    let dark = dialog.font_of(KEYS).unwrap().lfQuality;
    dialog.set_dark(false);
    let light_again = dialog.font_of(KEYS).unwrap().lfQuality;

    // Coloured edges of ClearType text would come out in other colours once the field is turned light on dark.
    assert_eq!(dark, ANTIALIASED_QUALITY);
    assert_ne!(light, ANTIALIASED_QUALITY);
    assert_eq!(light_again, light);
}

#[test]
fn the_newest_dialog_takes_the_keys_and_gives_them_back_when_it_closes() {
    let window = MessageWindow::create().unwrap();
    let first = open_with(&window);
    let second = open_with(&window);
    drop(second);
    // SAFETY: the dialog is live.
    let edit = unsafe { GetDlgItem(Some(first.window), i32::from(EDIT)) }.unwrap();
    // SAFETY: the control is live; the message is a key press.
    unsafe { PostMessageW(Some(edit), WM_KEYDOWN, WPARAM(usize::from(VK_ESCAPE.0)), LPARAM(0)) }.unwrap();
    // A timer ends the loop if Escape never arrives, so a failure is a red test and not a hang.
    window.set_tick(Duration::from_millis(1500)).unwrap();

    let seen = loop_events(&window, |event| matches!(event, UiEvent::Dialog { .. } | UiEvent::Tick));

    assert_eq!(
        seen,
        [UiEvent::Dialog {
            control: CANCEL,
            change: DialogChange::Clicked
        }],
        "the first dialog has the keys again"
    );
}

#[test]
fn a_dialog_can_be_greyed_while_another_is_in_front_of_it() {
    let window = MessageWindow::create().unwrap();
    let dialog = open_with(&window);

    dialog.set_usable(false);
    let greyed = dialog.is_usable();
    dialog.set_usable(true);

    assert_eq!((greyed, dialog.is_usable()), (false, true));
}

#[test]
fn a_heading_is_a_label_in_a_bigger_bold_font() {
    let window = MessageWindow::create().unwrap();
    let template = DialogTemplate {
        title: "Test".to_owned(),
        width: 120,
        height: 40,
        items: vec![
            item(HEADING, ItemKind::Heading, "Name", 4),
            item(OK, ItemKind::DefaultButton, "OK", 20),
        ],
    };

    let dialog = Dialog::open(&window, &template).unwrap();

    let (heading, ok) = (dialog.font_of(HEADING).unwrap(), dialog.font_of(OK).unwrap());
    assert_eq!(heading.lfWeight, 700);
    assert!(
        heading.lfHeight.abs() > ok.lfHeight.abs(),
        "{} against {}",
        heading.lfHeight,
        ok.lfHeight
    );
    assert_eq!(dialog.text(HEADING), "Name");
}

const HEADING: u16 = 40;

#[test]
fn a_label_shows_an_ampersand_as_written() {
    let template = DialogTemplate {
        title: "Test".to_owned(),
        width: 120,
        height: 40,
        items: vec![
            item(0xFFFF, ItemKind::Label, "FPS & Temp", 4),
            item(HEADING, ItemKind::Heading, "FPS & Temp", 16),
        ],
    };

    let items = decode_items(&encode_template(&template), 2);

    for decoded in &items {
        assert_ne!(decoded.style & 0x80, 0, "SS_NOPREFIX on {}", decoded.id);
    }
}
