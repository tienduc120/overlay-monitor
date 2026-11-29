//! The dialog's dark look: a dark title bar, background, text, and fields, and Windows' own dark drawing for the
//! controls that have one. The title bar and the colour messages are documented; the dark drawing is the theme
//! Windows' own dark windows use, chosen by name with `SetWindowTheme`, which only recent Windows 11 has for check
//! boxes and group boxes, so [`supported`] asks for it first.

use std::ptr;

use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{DWMWA_USE_IMMERSIVE_DARK_MODE, DwmSetWindowAttribute};
use windows::Win32::Graphics::Gdi::{
    CreateSolidBrush, DeleteObject, GetDC, HBRUSH, HDC, HGDIOBJ, InvalidateRect, PatBlt, RDW_ALLCHILDREN, RDW_ERASE,
    RDW_FRAME, RDW_INVALIDATE, ROP_CODE, RedrawWindow, ReleaseDC, SelectObject, SetBkColor, SetTextColor,
};
use windows::Win32::UI::Controls::{
    BP_CHECKBOX, CBS_UNCHECKEDNORMAL, CloseThemeData, GetThemeColor, OpenThemeData, SetWindowTheme, TMT_TEXTCOLOR,
};
use windows::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
use windows::Win32::UI::WindowsAndMessaging::{
    GetClientRect, WM_CTLCOLOREDIT, WM_CTLCOLORLISTBOX, WM_PAINT, WM_PRINTCLIENT,
};
use windows::core::{BOOL, PCWSTR, w};

use super::ItemKind;

/// Windows 11's dark window background, its fields, its text, and a frame that shows on both, as `COLORREF` values.
const BACKGROUND: COLORREF = COLORREF(0x0020_2020);
const FIELD: COLORREF = COLORREF(0x002B_2B2B);
const TEXT: COLORREF = COLORREF(0x00FF_FFFF);
const FRAME: COLORREF = COLORREF(0x00A0_A0A0);
/// The dark theme of push buttons, arrows, and tips.
const EXPLORER: PCWSTR = w!("DarkMode_Explorer");
/// The id of the hotkey fields' dark painting among the subclasses a control may have.
const HOTKEY_SUBCLASS: usize = 1;
/// `PDno`: the destination inverted, then the brush's colour added, which turns black text on white into light text on
/// the brush's colour.
const INVERT_ONTO_BRUSH: ROP_CODE = ROP_CODE(0x00F5_0225);

/// The brushes the dark background, fields, and swatch frames are painted with, made once per dialog.
pub(super) struct DarkBrushes {
    background: HBRUSH,
    field: HBRUSH,
    pub(super) frame: HBRUSH,
}

impl DarkBrushes {
    pub(super) fn new() -> Self {
        // SAFETY: no preconditions; the brushes are deleted when this is dropped.
        unsafe {
            Self {
                background: CreateSolidBrush(BACKGROUND),
                field: CreateSolidBrush(FIELD),
                frame: CreateSolidBrush(FRAME),
            }
        }
    }
}

impl Drop for DarkBrushes {
    fn drop(&mut self) {
        for brush in [self.background, self.field, self.frame] {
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
        ItemKind::Label | ItemKind::Swatch | ItemKind::HotKey => None,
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
