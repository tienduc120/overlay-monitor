//! The dialog's dark look: a dark title bar, background, text, and fields, and Windows' own dark drawing for the
//! controls that have one. The title bar and the colour messages are documented; the dark drawing is the theme
//! Windows' own dark windows use, chosen by name with `SetWindowTheme`, which only recent Windows 11 has for check
//! boxes and group boxes, so [`supported`] asks for it first.

use std::ptr;

use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{DWMWA_USE_IMMERSIVE_DARK_MODE, DwmSetWindowAttribute};
use windows::Win32::Graphics::Gdi::{
    CreatePen, CreateSolidBrush, DT_CENTER, DT_SINGLELINE, DT_VCENTER, DeleteObject, DrawFocusRect, DrawTextW,
    FillRect, GetDC, HBRUSH, HDC, HGDIOBJ, InvalidateRect, PS_SOLID, PatBlt, RDW_ALLCHILDREN, RDW_ERASE, RDW_FRAME,
    RDW_INVALIDATE, ROP_CODE, RedrawWindow, ReleaseDC, RoundRect, SelectObject, SetBkColor, SetBkMode, SetTextColor,
    TRANSPARENT,
};
use windows::Win32::UI::Controls::{
    BP_CHECKBOX, CBS_UNCHECKEDNORMAL, CDIS_DISABLED, CDIS_FOCUS, CDIS_HOT, CDIS_SELECTED, CDIS_SHOWKEYBOARDCUES,
    CloseThemeData, GetThemeColor, NMCUSTOMDRAW, OpenThemeData, SetWindowTheme, TMT_TEXTCOLOR,
};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
use windows::Win32::UI::WindowsAndMessaging::{
    GetClientRect, GetWindowTextLengthW, GetWindowTextW, SendMessageW, WM_CTLCOLOREDIT, WM_CTLCOLORLISTBOX, WM_GETFONT,
    WM_PAINT, WM_PRINTCLIENT,
};
use windows::core::{BOOL, PCWSTR, w};

use super::ItemKind;

/// Windows 11's dark window background, its fields, and its text, as `COLORREF` values.
const BACKGROUND: COLORREF = COLORREF(0x0020_2020);
const FIELD: COLORREF = COLORREF(0x002B_2B2B);
const TEXT: COLORREF = COLORREF(0x00FF_FFFF);
/// The edge of fields and buttons: a step lighter than their fill, where the themes' own is a bright grey.
const BORDER: COLORREF = COLORREF(0x003F_3F3F);
/// A button's fill at rest, under the mouse, pressed, on (a toggle), and greyed, and its greyed text.
const BUTTON: COLORREF = COLORREF(0x002D_2D2D);
const BUTTON_HOT: COLORREF = COLORREF(0x0036_3636);
const BUTTON_PRESSED: COLORREF = COLORREF(0x0026_2626);
const BUTTON_ON: COLORREF = COLORREF(0x004A_4A4A);
const BUTTON_GREYED: COLORREF = COLORREF(0x0027_2727);
const TEXT_GREYED: COLORREF = COLORREF(0x0078_7878);
/// The rounding of a button's corners at 100 % scale, in pixels, as Windows 11 rounds its own.
const BUTTON_RADIUS_AT_96_DPI: u32 = 4;
/// The dark theme of push buttons, arrows, and tips.
const EXPLORER: PCWSTR = w!("DarkMode_Explorer");
/// The id of the hotkey fields' dark painting among the subclasses a control may have.
const HOTKEY_SUBCLASS: usize = 1;
/// `PDno`: the destination inverted, then the brush's colour added, which turns black text on white into light text on
/// the brush's colour.
const INVERT_ONTO_BRUSH: ROP_CODE = ROP_CODE(0x00F5_0225);

/// The brushes the dark background, fields, and edges are painted with, made once per dialog.
pub(super) struct DarkBrushes {
    background: HBRUSH,
    field: HBRUSH,
    pub(super) border: HBRUSH,
}

impl DarkBrushes {
    pub(super) fn new() -> Self {
        // SAFETY: no preconditions; the brushes are deleted when this is dropped.
        unsafe {
            Self {
                background: CreateSolidBrush(BACKGROUND),
                field: CreateSolidBrush(FIELD),
                border: CreateSolidBrush(BORDER),
            }
        }
    }
}

impl Drop for DarkBrushes {
    fn drop(&mut self) {
        for brush in [self.background, self.field, self.border] {
            // SAFETY: the brush was made in `new`, is deleted once, here, after the dialog that painted with it is gone.
            unsafe { DeleteObject(HGDIOBJ(brush.0)) }.as_bool();
        }
    }
}

/// Whether Windows draws check boxes and group boxes dark with light text. Its dark theme has them only in recent
/// Windows 11; elsewhere they would keep dark text on the dark background.
pub(super) fn supported() -> bool {
    // SAFETY: the class list is a static string, and no window is needed to read a theme; no match gives an invalid
    // handle.
    let theme = unsafe { OpenThemeData(None, w!("DarkMode_DarkTheme::Button")) };
    if theme.is_invalid() {
        return false;
    }
    // SAFETY: the theme was just opened and is closed once, below.
    let text = unsafe { GetThemeColor(theme, BP_CHECKBOX.0, CBS_UNCHECKEDNORMAL.0, TMT_TEXTCOLOR) };
    // SAFETY: as above.
    unsafe { CloseThemeData(theme) }.ok();
    text.is_ok_and(is_light)
}

/// Whether text in `colour` reads on a dark background: its brightness is past the middle.
pub(super) const fn is_light(colour: COLORREF) -> bool {
    let (red, green, blue) = (colour.0 & 0xFF, (colour.0 >> 8) & 0xFF, (colour.0 >> 16) & 0xFF);
    red * 299 + green * 587 + blue * 114 > 128 * 1000
}

/// The answer to a `WM_CTLCOLOR…` message while the dialog is dark: light text on the dark background, or on the darker
/// field colour for edits and lists, and the brush that paints the rest.
pub(super) fn colour(brushes: &DarkBrushes, message: u32, dc: HDC) -> isize {
    let (back, brush) = if matches!(message, WM_CTLCOLOREDIT | WM_CTLCOLORLISTBOX) {
        (FIELD, brushes.field)
    } else {
        (BACKGROUND, brushes.background)
    };
    // SAFETY: the device context is the one Windows passed with the message, live for it.
    unsafe {
        SetTextColor(dc, TEXT);
        SetBkColor(dc, back);
    }
    brush.0.expose_provenance().cast_signed()
}

/// Turns the dialog's title bar, its controls, and its tip window dark or back, and repaints it all.
pub(super) fn apply(
    window: HWND,
    controls: &[(HWND, ItemKind)],
    tips: Option<HWND>,
    brushes: &DarkBrushes,
    dark: bool,
) {
    let on = BOOL::from(dark);
    let size = u32::try_from(size_of::<BOOL>()).unwrap_or(0);
    // SAFETY: the window is alive; the attribute is a `BOOL`, a live local of the size passed. A Windows without a dark
    // title bar refuses it, which leaves the title bar as it was.
    unsafe { DwmSetWindowAttribute(window, DWMWA_USE_IMMERSIVE_DARK_MODE, ptr::from_ref(&on).cast(), size) }.ok();
    for &(control, kind) in controls {
        set_theme(control, if dark { dark_theme(kind) } else { None });
        if kind == ItemKind::HotKey {
            paint_hotkey_dark(control, dark.then_some(brushes.field));
        }
    }
    if let Some(tips) = tips {
        set_theme(tips, dark.then_some(EXPLORER));
    }
    // SAFETY: the window is alive; no rectangle or region means all of it.
    unsafe {
        RedrawWindow(
            Some(window),
            None,
            None,
            RDW_INVALIDATE | RDW_ERASE | RDW_FRAME | RDW_ALLCHILDREN,
        )
    }
    .as_bool();
}

/// The theme Windows draws a control of `kind` with in its dark windows; `None` for one painted another way.
const fn dark_theme(kind: ItemKind) -> Option<PCWSTR> {
    match kind {
        ItemKind::Button | ItemKind::DefaultButton | ItemKind::Toggle(_) | ItemKind::Spin { .. } => Some(EXPLORER),
        ItemKind::CheckBox | ItemKind::GroupBox => Some(w!("DarkMode_DarkTheme")),
        ItemKind::Edit | ItemKind::NumberEdit | ItemKind::DropDownList => Some(w!("DarkMode_CFD")),
        ItemKind::Label | ItemKind::Heading | ItemKind::Swatch | ItemKind::HotKey => None,
    }
}

/// Draws `control` with the theme `name`, or with its usual one for `None`.
pub(super) fn set_theme(control: HWND, name: Option<PCWSTR>) {
    // SAFETY: the control is alive; the name is a static string or none.
    unsafe { SetWindowTheme(control, name.unwrap_or(PCWSTR::null()), PCWSTR::null()) }.ok();
}

/// Paints a hotkey field on `field`, or as Windows does for `None`. Windows paints it white with black text whatever
/// the theme, so the dark painting turns that around once Windows is done.
fn paint_hotkey_dark(control: HWND, field: Option<HBRUSH>) {
    match field {
        // SAFETY: the control is alive; the procedure is this module's, and the brush it is handed outlives the
        // control, since the dialog deletes its brushes only after its window is gone.
        Some(brush) => unsafe {
            SetWindowSubclass(control, Some(dark_hotkey), HOTKEY_SUBCLASS, brush.0.expose_provenance())
        },
        // SAFETY: the control is alive; removing a subclass it does not have only fails.
        None => unsafe { RemoveWindowSubclass(control, Some(dark_hotkey), HOTKEY_SUBCLASS) },
    }
    .as_bool();
}

/// A hotkey field's messages while it is dark: all of it is painted, or printed, as Windows does, then turned light on
/// dark.
unsafe extern "system" fn dark_hotkey(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    _subclass: usize,
    brush: usize,
) -> LRESULT {
    let brush = HBRUSH(ptr::with_exposed_provenance_mut(brush));
    match message {
        WM_PAINT => {
            // SAFETY: the window is the live field; painting all of it means the turn below meets only fresh pixels.
            unsafe { InvalidateRect(Some(window), None, false) }.as_bool();
            // SAFETY: the arguments are the message Windows passed, handed on unchanged.
            let answer = unsafe { DefSubclassProc(window, message, wparam, lparam) };
            // SAFETY: the device context is the field's own, released once turned.
            unsafe {
                let dc = GetDC(Some(window));
                turn_dark(window, dc, brush);
                ReleaseDC(Some(window), dc);
            }
            answer
        }
        WM_PRINTCLIENT => {
            // SAFETY: as above.
            let answer = unsafe { DefSubclassProc(window, message, wparam, lparam) };
            turn_dark(window, HDC(ptr::with_exposed_provenance_mut(wparam.0)), brush);
            answer
        }
        // SAFETY: as above.
        _ => unsafe { DefSubclassProc(window, message, wparam, lparam) },
    }
}

/// Turns the field's black text on white, as `dc` holds it, into light text on `brush`'s colour.
fn turn_dark(window: HWND, dc: HDC, brush: HBRUSH) {
    let mut area = RECT::default();
    // SAFETY: the window is alive and `area` is a live local.
    if unsafe { GetClientRect(window, &raw mut area) }.is_err() {
        return;
    }
    // SAFETY: the device context is the field's or the one it is printed into, live for the call; the brush is the
    // dialog's field brush, put back out of the context before this returns.
    unsafe {
        let before = SelectObject(dc, HGDIOBJ(brush.0));
        PatBlt(
            dc,
            area.left,
            area.top,
            area.right - area.left,
            area.bottom - area.top,
            INVERT_ONTO_BRUSH,
        )
        .as_bool();
        SelectObject(dc, before);
    }
}

/// Draws a push button or a toggle dark, in place of its theme, whose edge is a bright grey: rounded, a muted edge, a
/// fill for its state, its text in the middle, and the focus rectangle while the keyboard is in use.
pub(super) fn draw_button(request: &NMCUSTOMDRAW, on: bool) {
    let (button, dc, area, state) = (request.hdr.hwndFrom, request.hdc, request.rc, request.uItemState.0);
    let greyed = state & CDIS_DISABLED.0 != 0;
    let fill = if greyed {
        BUTTON_GREYED
    } else if state & CDIS_SELECTED.0 != 0 {
        BUTTON_PRESSED
    } else if on {
        BUTTON_ON
    } else if state & CDIS_HOT.0 != 0 {
        BUTTON_HOT
    } else {
        BUTTON
    };
    // SAFETY: the window is the live button Windows asked about.
    let round =
        i32::try_from(BUTTON_RADIUS_AT_96_DPI * 2 * unsafe { GetDpiForWindow(button) }.max(96) / 96).unwrap_or(8);
    // SAFETY: the device context and rectangle are the ones Windows passed for this paint, live for the call; the pen
    // and brush made here are put back out of it and deleted before this returns.
    unsafe {
        let (pen, brush) = (CreatePen(PS_SOLID, 1, BORDER), CreateSolidBrush(fill));
        let background = CreateSolidBrush(BACKGROUND);
        FillRect(dc, &raw const area, background);
        let (old_pen, old_brush) = (SelectObject(dc, pen.into()), SelectObject(dc, brush.into()));
        RoundRect(dc, area.left, area.top, area.right, area.bottom, round, round).as_bool();
        SelectObject(dc, old_pen);
        SelectObject(dc, old_brush);
        for made in [HGDIOBJ(pen.0), HGDIOBJ(brush.0), HGDIOBJ(background.0)] {
            DeleteObject(made).as_bool();
        }
    }
    draw_button_text(button, dc, area, if greyed { TEXT_GREYED } else { TEXT });
    if state & CDIS_FOCUS.0 != 0 && state & CDIS_SHOWKEYBOARDCUES.0 != 0 {
        let inner = RECT {
            left: area.left + 3,
            top: area.top + 3,
            right: area.right - 3,
            bottom: area.bottom - 3,
        };
        // SAFETY: as above.
        unsafe { DrawFocusRect(dc, &raw const inner) }.as_bool();
    }
}

/// The button's text, in its own font, in the middle of `area`.
fn draw_button_text(button: HWND, dc: HDC, area: RECT, colour: COLORREF) {
    // SAFETY: the button is alive; the buffer holds its text and the terminator.
    let mut text = unsafe {
        let length = usize::try_from(GetWindowTextLengthW(button)).unwrap_or(0);
        let mut buffer = vec![0_u16; length + 1];
        let copied = usize::try_from(GetWindowTextW(button, &mut buffer)).unwrap_or(0);
        buffer.truncate(copied);
        buffer
    };
    let mut place = area;
    // SAFETY: the device context is the paint's; the button's font is put back out of it before this returns.
    unsafe {
        let font = SendMessageW(button, WM_GETFONT, None, None).0;
        let before =
            (font != 0).then(|| SelectObject(dc, HGDIOBJ(ptr::with_exposed_provenance_mut(font.cast_unsigned()))));
        SetBkMode(dc, TRANSPARENT);
        SetTextColor(dc, colour);
        DrawTextW(dc, &mut text, &raw mut place, DT_CENTER | DT_VCENTER | DT_SINGLELINE);
        if let Some(before) = before {
            SelectObject(dc, before);
        }
    }
}
