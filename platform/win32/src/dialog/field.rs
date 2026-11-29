//! One-line fields that line up: a drop-down list closes to the height of the edits beside it, and the text of an edit
//! or a hotkey field sits in the middle of its box. Windows draws that text at the top of the text area, so the area is
//! made one line tall and centred, and the room this frees is painted as the field's background. While the dialog is
//! dark, a field's edge is the dialog's muted border rather than the theme's bright one.

use std::ptr;

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    ExcludeClipRect, FillRect, FrameRect, GetDC, GetTextMetricsW, GetWindowDC, HBRUSH, HDC, HGDIOBJ, MapWindowPoints,
    ReleaseDC, RestoreDC, SaveDC, SelectObject, TEXTMETRICW,
};
use windows::Win32::UI::Input::KeyboardAndMouse::IsWindowEnabled;
use windows::Win32::UI::Shell::{DefSubclassProc, SetWindowSubclass};
use windows::Win32::UI::WindowsAndMessaging::{
    CB_GETITEMHEIGHT, CB_SETITEMHEIGHT, GetClientRect, GetParent, GetWindowRect, MapDialogRect, PRF_NONCLIENT,
    SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, SendMessageW, SetWindowPos,
    WM_CTLCOLOREDIT, WM_CTLCOLORSTATIC, WM_GETFONT, WM_NCCALCSIZE, WM_NCPAINT, WM_PAINT, WM_PRINT, WM_PRINTCLIENT,
    WM_SETFONT,
};

use super::{ASK_BORDER, ItemKind};

/// The height of a one-line field, in dialog units, which a drop-down list's closed box is given too.
const FIELD_HEIGHT: i32 = 12;
/// The ids of the centring and of a drop-down list's edging among the subclasses a control may have.
const CENTRED_SUBCLASS: usize = 2;
const EDGED_SUBCLASS: usize = 3;
/// `-1`: what `CB_GETITEMHEIGHT` and `CB_SETITEMHEIGHT` call a drop-down list's closed box.
const CLOSED_BOX: WPARAM = WPARAM(usize::MAX);

/// Lines up the dialog's fields: drop-down lists close to the field height, and edits and hotkey fields centre their
/// text. Safe to run again, as it is after a DPI change.
pub(super) fn line_up(dialog: HWND, controls: &[(HWND, ItemKind)]) {
    for &(control, kind) in controls {
        match kind {
            ItemKind::DropDownList => {
                close_to_field_height(dialog, control);
                // SAFETY: the control is alive and the procedure is this module's; setting it again only replaces it.
                unsafe { SetWindowSubclass(control, Some(edged_list), EDGED_SUBCLASS, 0) }.as_bool();
            }
            ItemKind::Edit | ItemKind::NumberEdit | ItemKind::HotKey => centre_text(control),
            ItemKind::Label
            | ItemKind::Heading
            | ItemKind::GroupBox
            | ItemKind::CheckBox
            | ItemKind::Button
            | ItemKind::DefaultButton
            | ItemKind::Swatch
            | ItemKind::Spin { .. }
            | ItemKind::Toggle(_) => {}
        }
    }
}

/// Sets a drop-down list's closed box, whose height Windows takes from its font, to the field height.
fn close_to_field_height(dialog: HWND, control: HWND) {
    let mut field = RECT {
        bottom: FIELD_HEIGHT,
        ..RECT::default()
    };
    let mut outer = RECT::default();
    // SAFETY: the dialog and control are alive; both rectangles are live locals.
    let measured =
        unsafe { MapDialogRect(dialog, &raw mut field).is_ok() && GetWindowRect(control, &raw mut outer).is_ok() };
    if !measured {
        return;
    }
    // SAFETY: the control is alive; the argument names its closed box.
    let item = unsafe { SendMessageW(control, CB_GETITEMHEIGHT, Some(CLOSED_BOX), None) }.0;
    let short_by = isize::try_from(field.bottom - (outer.bottom - outer.top)).unwrap_or(0);
    let wanted = item + short_by;
    if short_by != 0 && wanted > 0 {
        // SAFETY: as above; the second argument is a height in pixels.
        unsafe { SendMessageW(control, CB_SETITEMHEIGHT, Some(CLOSED_BOX), Some(LPARAM(wanted))) };
    }
}

fn centre_text(control: HWND) {
    // SAFETY: the control is alive and the procedure is this module's; setting it again only replaces it.
    unsafe { SetWindowSubclass(control, Some(centred_field), CENTRED_SUBCLASS, 0) }.as_bool();
    reframe(control);
}

/// Makes Windows work out the control's text area again.
fn reframe(control: HWND) {
    // SAFETY: the control is alive; only its frame is recalculated.
    unsafe {
        SetWindowPos(
            control,
            None,
            0,
            0,
            0,
            0,
            SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
        )
    }
    .ok();
}

/// A field's messages: Windows handles each first, then the text area is centred, worked out again for a new font, or
/// the room around it painted.
unsafe extern "system" fn centred_field(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    _subclass: usize,
    _data: usize,
) -> LRESULT {
    // SAFETY: the arguments are the message Windows passed, handed on unchanged.
    let answer = unsafe { DefSubclassProc(window, message, wparam, lparam) };
    match message {
        WM_NCCALCSIZE => {
            // The text area is the first rectangle `lparam` points to, alone or as the first of three.
            let area = ptr::with_exposed_provenance_mut::<RECT>(lparam.0.cast_unsigned());
            // SAFETY: for this message `lparam` points to that rectangle, which Windows reads once this returns.
            if let Some(area) = unsafe { area.as_mut() } {
                centre_line(window, area);
            }
        }
        WM_SETFONT => reframe(window),
        WM_NCPAINT => {
            // SAFETY: the device context is the whole window's own, released once painted.
            unsafe {
                let dc = GetWindowDC(Some(window));
                paint_frame(window, dc);
                ReleaseDC(Some(window), dc);
            }
        }
        WM_PRINT if lparam.0 & isize::try_from(PRF_NONCLIENT).unwrap_or(0) != 0 => {
            paint_frame(window, HDC(ptr::with_exposed_provenance_mut(wparam.0)));
        }
        _ => {}
    }
    answer
}

/// A drop-down list's messages: Windows paints or prints it, then its edge is the dialog's dark border while dark.
unsafe extern "system" fn edged_list(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    _subclass: usize,
    _data: usize,
) -> LRESULT {
    // SAFETY: the arguments are the message Windows passed, handed on unchanged.
    let answer = unsafe { DefSubclassProc(window, message, wparam, lparam) };
    match message {
        // SAFETY: the device context is the list's own, released once edged.
        WM_PAINT => unsafe {
            let dc = GetDC(Some(window));
            edge(window, dc);
            ReleaseDC(Some(window), dc);
        },
        WM_PRINTCLIENT => edge(window, HDC(ptr::with_exposed_provenance_mut(wparam.0))),
        _ => {}
    }
    answer
}

/// Frames the control's whole client area in the dialog's dark border, when the dialog is dark.
fn edge(window: HWND, dc: HDC) {
    let Some(border) = dark_border(window) else {
        return;
    };
    let mut area = RECT::default();
    // SAFETY: the window is alive; the device context is one it paints or prints into, live for the call.
    unsafe {
        if GetClientRect(window, &raw mut area).is_ok() {
            FrameRect(dc, &raw const area, border);
        }
    }
}

/// The brush the dialog edges its fields with: its dark border while dark, none otherwise.
fn dark_border(window: HWND) -> Option<HBRUSH> {
    // SAFETY: the parent is the live dialog; the question carries nothing.
    let brush = unsafe { GetParent(window).map(|dialog| SendMessageW(dialog, ASK_BORDER, None, None).0) }.ok()?;
    (brush != 0).then(|| HBRUSH(ptr::with_exposed_provenance_mut(brush.cast_unsigned())))
}

/// Makes `area` one line of the field's text tall, in the middle of where it was; a line taller than the area leaves
/// it as it is.
fn centre_line(window: HWND, area: &mut RECT) {
    let line = line_height(window);
    let spare = area.bottom - area.top - line;
    if line <= 0 || spare <= 0 {
        return;
    }
    area.top += spare / 2;
    area.bottom = area.top + line;
}

/// How tall a line of text is in the field's font, in pixels; 0 when Windows cannot say.
fn line_height(window: HWND) -> i32 {
    // SAFETY: the window is alive; the device context is its own, with its font put back before it is released.
    unsafe {
        let font = SendMessageW(window, WM_GETFONT, None, None).0;
        let dc = GetDC(Some(window));
        let before =
            (font != 0).then(|| SelectObject(dc, HGDIOBJ(ptr::with_exposed_provenance_mut(font.cast_unsigned()))));
        let mut metrics = TEXTMETRICW::default();
        let measured = GetTextMetricsW(dc, &raw mut metrics).as_bool();
        if let Some(before) = before {
            SelectObject(dc, before);
        }
        ReleaseDC(Some(window), dc);
        if measured { metrics.tmHeight } else { 0 }
    }
}

/// Paints, into `dc` laid out as the whole window, the room between the border and the text area in the field's
/// background, which Windows leaves unpainted, and, while the dialog is dark, the border in its muted colour.
fn paint_frame(window: HWND, dc: HDC) {
    let (Some(outer), Some(text)) = (outer_size(window), text_area_in_frame(window)) else {
        return;
    };
    let whole = RECT {
        right: outer.0,
        bottom: outer.1,
        ..RECT::default()
    };
    // Inside the one-pixel border.
    let room = RECT {
        left: 1,
        top: 1,
        right: outer.0 - 1,
        bottom: outer.1 - 1,
    };
    // SAFETY: the device context is live for the call and its state is put back before this returns; the brushes are
    // the dialog's answers, which outlive the paint.
    unsafe {
        let saved = SaveDC(dc);
        let background = field_brush(window, dc);
        ExcludeClipRect(dc, text.left, text.top, text.right, text.bottom);
        FillRect(dc, &raw const room, background);
        if let Some(border) = dark_border(window) {
            FrameRect(dc, &raw const whole, border);
        }
        RestoreDC(dc, saved).as_bool();
    }
}

/// The brush the dialog paints this field's background with, as it answers the field itself.
fn field_brush(window: HWND, dc: HDC) -> HBRUSH {
    // SAFETY: the window is alive; a greyed field asks as Windows' own greyed edits do.
    let message = if unsafe { IsWindowEnabled(window) }.as_bool() {
        WM_CTLCOLOREDIT
    } else {
        WM_CTLCOLORSTATIC
    };
    // SAFETY: the parent is the live dialog; the arguments are the device context and the field, as Windows sends them.
    unsafe {
        let Ok(dialog) = GetParent(window) else {
            return HBRUSH::default();
        };
        let brush = SendMessageW(
            dialog,
            message,
            Some(WPARAM(dc.0.expose_provenance())),
            Some(LPARAM(window.0.expose_provenance().cast_signed())),
        );
        HBRUSH(ptr::with_exposed_provenance_mut(brush.0.cast_unsigned()))
    }
}

/// The window's width and height in pixels.
fn outer_size(window: HWND) -> Option<(i32, i32)> {
    let mut outer = RECT::default();
    // SAFETY: the window is alive and `outer` is a live local.
    unsafe { GetWindowRect(window, &raw mut outer) }.ok()?;
    Some((outer.right - outer.left, outer.bottom - outer.top))
}

/// The text area in coordinates from the window's own top-left, as a whole-window device context draws.
fn text_area_in_frame(window: HWND) -> Option<RECT> {
    let (mut outer, mut client) = (RECT::default(), RECT::default());
    // SAFETY: the window is alive; the rectangles and point are live locals.
    unsafe {
        GetWindowRect(window, &raw mut outer).ok()?;
        GetClientRect(window, &raw mut client).ok()?;
        let mut corner = [POINT::default()];
        MapWindowPoints(Some(window), None, &mut corner);
        let [origin] = corner;
        let (left, top) = (origin.x - outer.left, origin.y - outer.top);
        Some(RECT {
            left,
            top,
            right: left + client.right,
            bottom: top + client.bottom,
        })
    }
}
