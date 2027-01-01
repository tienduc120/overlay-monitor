//! A modeless dialog built from an in-memory template, the building block of the settings window. The template is
//! plain data, encoded to the `DLGTEMPLATE` byte layout without touching Windows, and the dialog reports what the user
//! did as [`UiEvent::Dialog`].

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::fmt;
use std::ptr;
use std::rc::Rc;
use std::sync::Once;

use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    ANTIALIASED_QUALITY, COLOR_WINDOWFRAME, CreateFontIndirectW, CreateSolidBrush, DeleteObject, DrawFocusRect,
    FW_BOLD, FillRect, FrameRect, GetObjectW, GetSysColorBrush, HBRUSH, HDC, HFONT, HGDIOBJ, InvalidateRect, LOGFONTW,
    MONITOR_DEFAULTTONEAREST, MapWindowPoints, MonitorFromWindow,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::Dialogs::{CC_FULLOPEN, CC_RGBINIT, CHOOSECOLORW, ChooseColorW};
use windows::Win32::UI::Controls::{
    CDDS_PREPAINT, CDRF_SKIPDEFAULT, DRAWITEMSTRUCT, HKCOMB_NONE, HKCOMB_S, HKM_GETHOTKEY, HKM_SETHOTKEY, HKM_SETRULES,
    HOTKEYF_ALT, HOTKEYF_CONTROL, HOTKEYF_SHIFT, ICC_BAR_CLASSES, ICC_HOTKEY_CLASS, ICC_UPDOWN_CLASS,
    INITCOMMONCONTROLSEX, InitCommonControlsEx, NM_CUSTOMDRAW, NMCUSTOMDRAW, NMHDR, ODS_FOCUS, TOOLTIP_FLAGS,
    TOOLTIPS_CLASSW, TTF_IDISHWND, TTF_SUBCLASS, TTM_ADDTOOLW, TTM_GETTEXTW, TTM_NEWTOOLRECTW, TTM_SETMAXTIPWIDTH,
    TTS_ALWAYSTIP, TTS_NOPREFIX, TTTOOLINFOW, UDM_GETBUDDY, UDM_GETRANGE32, UDM_SETBUDDY, UDM_SETPOS32, UDM_SETRANGE32,
    UDS_ALIGNRIGHT, UDS_ARROWKEYS, UDS_NOTHOUSANDS, UDS_SETBUDDYINT,
};
#[cfg(test)]
use windows::Win32::UI::Controls::{TTHITTESTINFOW, TTM_HITTESTW};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::{EnableWindow, IsWindowEnabled};
use windows::Win32::UI::WindowsAndMessaging::{
    BM_GETCHECK, BM_SETCHECK, BN_CLICKED, BS_AUTOCHECKBOX, BS_DEFPUSHBUTTON, BS_GROUPBOX, BS_OWNERDRAW, BS_PUSHBUTTON,
    BS_PUSHLIKE, CB_ADDSTRING, CB_ERR, CB_GETCURSEL, CB_RESETCONTENT, CB_SETCURSEL, CBN_SELCHANGE, CBS_DROPDOWNLIST,
    CW_USEDEFAULT, CreateDialogIndirectParamW, CreateWindowExW, DS_CENTER, DS_MODALFRAME, DS_SETFONT, DestroyWindow,
    EN_CHANGE, ES_AUTOHSCROLL, ES_NUMBER, GW_CHILD, GW_HWNDNEXT, GWLP_USERDATA, GetDlgCtrlID, GetDlgItem, GetWindow,
    GetWindowLongPtrW, GetWindowRect, GetWindowTextLengthW, GetWindowTextW, IDC_HAND, IsIconic, LoadCursorW,
    PostMessageW, SW_RESTORE, SW_SHOW, SWP_NOACTIVATE, SWP_NOSIZE, SWP_NOZORDER, SendMessageW, SetCursor,
    SetForegroundWindow, SetWindowLongPtrW, SetWindowPos, SetWindowTextW, ShowWindow, WINDOW_LONG_PTR_INDEX,
    WINDOW_STYLE, WM_APP, WM_CLOSE, WM_COMMAND, WM_CTLCOLORBTN, WM_CTLCOLORDLG, WM_CTLCOLOREDIT, WM_CTLCOLORLISTBOX,
    WM_CTLCOLORSTATIC, WM_DPICHANGED, WM_DRAWITEM, WM_GETFONT, WM_INITDIALOG, WM_NOTIFY, WM_SETCURSOR, WM_SETFONT,
    WS_BORDER, WS_CAPTION, WS_CHILD, WS_EX_APPWINDOW, WS_EX_TOPMOST, WS_POPUP, WS_SYSMENU, WS_TABSTOP, WS_VISIBLE,
    WS_VSCROLL,
};
use windows::core::{PCWSTR, PWSTR, w};

use self::dark::DarkBrushes;
use crate::Win32Error;
use crate::hotkey::HotkeyKeys;
use crate::icon::WindowIcons;
use crate::placement::{MonitorPlacement, monitors, named_monitor, resolve_window_origin};
use crate::ui::{EventSink, MessageWindow, Queue, UiEvent};

/// The id decorative items (labels, group boxes) carry, which Windows treats as "no control".
pub const DECORATIVE_ID: u16 = 0xFFFF;

/// The class atoms of the built-in controls.
const CLASS_BUTTON: u16 = 0x0080;
const CLASS_EDIT: u16 = 0x0081;
const CLASS_STATIC: u16 = 0x0082;
const CLASS_COMBO_BOX: u16 = 0x0085;
const CLASS_HOTKEY: &str = "msctls_hotkey32";
const CLASS_UPDOWN: &str = "msctls_updown32";
/// `SS_NOPREFIX`: a label shows an `&` as written, where Windows would take it to mark a keyboard shortcut.
const NO_PREFIX: u32 = 0x0080;

/// What an item of the dialog is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ItemKind {
    Label,
    GroupBox,
    CheckBox,
    Edit,
    /// An edit that takes digits only.
    NumberEdit,
    Button,
    /// The button Enter presses.
    DefaultButton,
    DropDownList,
    /// A field that records a key combination.
    HotKey,
    /// A button that shows a colour set from code and reports its clicks, so Tab and Space reach it too.
    Swatch,
    /// Up and down arrows for the edit placed just before it, whole numbers from `min` to `max`; the edit shows the
    /// number and reports each change as its own.
    Spin {
        min: i16,
        max: i16,
    },
    /// A button that stays pressed while it is on, read and set like a check box, its text in `Face`.
    Toggle(Face),
    /// A label in a bigger, bold font, which names what the window is about.
    Heading,
}

/// The typeface of a toggle's text, made from the dialog's own font.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Face {
    Bold,
    Italic,
    /// Windows' own symbol font, whose letters are icons.
    Symbols,
}

/// One control of the dialog; the position and size are in dialog units.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DialogItem {
    /// What its events carry; [`DECORATIVE_ID`] for a label that is never read.
    pub id: u16,
    pub kind: ItemKind,
    pub text: String,
    pub x: i16,
    pub y: i16,
    pub width: i16,
    pub height: i16,
}

/// A dialog's title, size in dialog units, and controls.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DialogTemplate {
    pub title: String,
    pub width: i16,
    pub height: i16,
    pub items: Vec<DialogItem>,
}

/// What the user did to a control.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DialogChange {
    Clicked,
    Edited,
    Selected,
}

/// The dialog's own style bits, extended style, and font, as the brief of the settings window fixes them.
const DIALOG_STYLE: u32 =
    DS_SETFONT as u32 | DS_MODALFRAME as u32 | DS_CENTER as u32 | WS_POPUP.0 | WS_CAPTION.0 | WS_SYSMENU.0;
/// The id of the Cancel button, which closing the window stands for.
const CANCEL_ID: u16 = 2;
/// `DWLP_MSGRESULT`: where a dialog procedure leaves the answer to a message it handled, since its return value only
/// says it was handled.
const MESSAGE_RESULT: WINDOW_LONG_PTR_INDEX = WINDOW_LONG_PTR_INDEX(0);
/// How wide a tip grows before it wraps, in pixels at 100 % scale.
const TIP_WIDTH_AT_96_DPI: u32 = 320;
/// The longest tip text read back, in UTF-16 units.
const TIP_TEXT_LIMIT: usize = 512;
/// Posted to the dialog when its DPI changes, to arrive once Windows has rescaled it.
const AFTER_DPI_CHANGE: u32 = WM_APP + 1;
/// Sent to the dialog by a field to learn what to edge itself with: the dark border's brush while dark, none otherwise.
const ASK_BORDER: u32 = WM_APP + 2;
const FONT_POINTS: u16 = 9;
const FONT_FAMILY: &str = "Segoe UI";

enum Class {
    Atom(u16),
    Name(&'static str),
}

fn item_class_and_style(kind: ItemKind) -> (Class, u32) {
    let child = WS_CHILD.0 | WS_VISIBLE.0;
    let input = child | WS_TABSTOP.0;
    match kind {
        ItemKind::Label | ItemKind::Heading => (Class::Atom(CLASS_STATIC), child | NO_PREFIX),
        ItemKind::GroupBox => (Class::Atom(CLASS_BUTTON), child | BS_GROUPBOX as u32),
        ItemKind::CheckBox => (Class::Atom(CLASS_BUTTON), input | BS_AUTOCHECKBOX as u32),
        ItemKind::Toggle(_) => (
            Class::Atom(CLASS_BUTTON),
            input | BS_AUTOCHECKBOX as u32 | BS_PUSHLIKE as u32,
        ),
        ItemKind::Edit => (Class::Atom(CLASS_EDIT), input | WS_BORDER.0 | ES_AUTOHSCROLL as u32),
        ItemKind::NumberEdit => (
            Class::Atom(CLASS_EDIT),
            input | WS_BORDER.0 | ES_AUTOHSCROLL as u32 | ES_NUMBER as u32,
        ),
        ItemKind::Button => (Class::Atom(CLASS_BUTTON), input | BS_PUSHBUTTON as u32),
        ItemKind::DefaultButton => (Class::Atom(CLASS_BUTTON), input | BS_DEFPUSHBUTTON as u32),
        ItemKind::DropDownList => (
            Class::Atom(CLASS_COMBO_BOX),
            input | CBS_DROPDOWNLIST as u32 | WS_VSCROLL.0,
        ),
        ItemKind::HotKey => (Class::Name(CLASS_HOTKEY), input | WS_BORDER.0),
        ItemKind::Swatch => (Class::Atom(CLASS_BUTTON), input | BS_OWNERDRAW as u32),
        // Not a tab stop: its edit is, and the arrow keys work from there.
        ItemKind::Spin { .. } => (
            Class::Name(CLASS_UPDOWN),
            child | UDS_SETBUDDYINT | UDS_ALIGNRIGHT | UDS_ARROWKEYS | UDS_NOTHOUSANDS,
        ),
    }
}

/// The `DLGTEMPLATE` bytes for `template`: the header, then each item on a 4-byte boundary. The layout is Windows's,
/// so a mistake shows up as a dialog that fails to open or has the wrong controls.
pub fn encode_template(template: &DialogTemplate) -> Vec<u8> {
    let mut out = Encoder::default();
    out.u32(DIALOG_STYLE);
    out.u32(WS_EX_APPWINDOW.0);
    out.u16(u16::try_from(template.items.len()).unwrap_or(u16::MAX));
    out.i16(0);
    out.i16(0);
    out.i16(template.width);
    out.i16(template.height);
    out.u16(0); // no menu
    out.u16(0); // the default dialog class
    out.text(&template.title);
    out.u16(FONT_POINTS);
    out.text(FONT_FAMILY);
    for item in &template.items {
        out.align4();
        let (class, style) = item_class_and_style(item.kind);
        out.u32(style);
        out.u32(0);
        out.i16(item.x);
        out.i16(item.y);
        out.i16(item.width);
        out.i16(item.height);
        out.u16(item.id);
        match class {
            Class::Atom(atom) => {
                out.u16(0xFFFF);
                out.u16(atom);
            }
            Class::Name(name) => out.text(name),
        }
        out.text(&item.text);
        out.u16(0); // no creation data
    }
    out.bytes
}

#[derive(Default)]
struct Encoder {
    bytes: Vec<u8>,
}

impl Encoder {
    fn u16(&mut self, value: u16) {
        self.bytes.extend_from_slice(&value.to_le_bytes());
    }

    fn i16(&mut self, value: i16) {
        self.u16(value.cast_unsigned());
    }

    fn u32(&mut self, value: u32) {
        self.bytes.extend_from_slice(&value.to_le_bytes());
    }

    fn text(&mut self, text: &str) {
        for unit in text.encode_utf16().chain(Some(0)) {
            self.u16(unit);
        }
    }

    fn align4(&mut self) {
        let padded = self.bytes.len().next_multiple_of(4);
        self.bytes.resize(padded, 0);
    }
}

/// What the dialog procedure reads through the window's user data; it lives in a `Box` owned by [`Dialog`], so its
/// address is stable until the window is destroyed.
struct State {
    sink: EventSink,
    /// Set while code changes a control, so the notification that causes is not reported as the user's.
    quiet: Cell<bool>,
    /// The swatches' colours (as `COLORREF` values) and the brushes that paint them.
    swatches: RefCell<HashMap<u16, (u32, HBRUSH)>>,
    /// The fonts the toggles, headings, and hotkey fields draw in now, freed once replaced or once the window is gone.
    face_fonts: RefCell<Vec<HFONT>>,
    /// The window that shows the controls' tips, once one has a tip.
    tips: Cell<Option<HWND>>,
    /// The controls that have a tip, whose place in the dialog the tip window watches for when they are greyed.
    tipped: RefCell<Vec<u16>>,
    /// Every control with its kind, in the template's order, which is the order Windows made them in.
    controls: RefCell<Vec<(HWND, ItemKind)>>,
    /// Whether the dialog is drawn dark, and the brushes that paint it then.
    dark: Cell<bool>,
    dark_brushes: DarkBrushes,
}

/// An open modeless dialog; dropping it destroys the window.
pub struct Dialog {
    window: HWND,
    state: Box<State>,
    queue: Rc<Queue>,
    /// The colour picker's 16 custom colours, which Windows leaves to the caller to keep between pickers.
    custom_colours: Cell<[COLORREF; 16]>,
}

impl fmt::Debug for Dialog {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Dialog")
            .field("window", &self.window)
            .finish_non_exhaustive()
    }
}

fn init_common_controls() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        let classes = INITCOMMONCONTROLSEX {
            dwSize: u32::try_from(size_of::<INITCOMMONCONTROLSEX>()).unwrap_or(u32::MAX),
            dwICC: ICC_HOTKEY_CLASS | ICC_UPDOWN_CLASS | ICC_BAR_CLASSES,
        };
        // SAFETY: `classes` is a live local with its size set. A failure leaves the hotkey, arrow, and tip controls
        // unregistered, which the dialog's creation, or the first tip's, then reports.
        unsafe { InitCommonControlsEx(&raw const classes) }.as_bool();
    });
}

impl Dialog {
    /// Creates the dialog from `template`, shows it, and brings it to the front. The owner's loop delivers its events
    /// and passes its keys through `IsDialogMessageW`, so Tab, Enter, and Esc work.
    ///
    /// # Errors
    /// The window could not be created.
    pub fn open(owner: &MessageWindow, template: &DialogTemplate) -> Result<Self, Win32Error> {
        Self::open_at(owner, template, None, false)
    }

    /// Like [`Dialog::open`], but at `place` when its monitor is still there, the whole dialog kept on that monitor,
    /// otherwise centred as `open` does; and drawn dark from the start when `dark`, so it never shows light first.
    ///
    /// # Errors
    /// The window could not be created.
    pub fn open_at(
        owner: &MessageWindow,
        template: &DialogTemplate,
        place: Option<&MonitorPlacement>,
        dark: bool,
    ) -> Result<Self, Win32Error> {
        init_common_controls();
        // The template must be 4-byte aligned, which a `Vec<u8>` does not promise.
        let bytes = encode_template(template);
        let words: Vec<u32> = bytes
            .chunks(4)
            .map(|chunk| {
                let mut padded = [0_u8; 4];
                for (slot, byte) in padded.iter_mut().zip(chunk) {
                    *slot = *byte;
                }
                u32::from_le_bytes(padded)
            })
            .collect();
        let queue = owner.queue();
        let state = Box::new(State {
            sink: owner.sink(),
            quiet: Cell::new(false),
            swatches: RefCell::new(HashMap::new()),
            face_fonts: RefCell::new(Vec::new()),
            tips: Cell::new(None),
            tipped: RefCell::new(Vec::new()),
            controls: RefCell::new(Vec::new()),
            dark: Cell::new(false),
            dark_brushes: DarkBrushes::new(),
        });
        // SAFETY: no name asks for this executable's own module.
        let instance = unsafe { GetModuleHandleW(None) }?;
        // SAFETY: `words` is a complete, aligned template that outlives the call; the owner is alive; the state is
        // boxed and outlives the window, because `Drop` destroys the window before the box is freed.
        let window = unsafe {
            CreateDialogIndirectParamW(
                Some(instance.into()),
                words.as_ptr().cast(),
                Some(owner.handle()),
                Some(dialog_procedure),
                LPARAM(ptr::from_ref::<State>(&state).expose_provenance().cast_signed()),
            )
        }?;
        let dialog = Self {
            window,
            state,
            queue,
            // White, which is what the picker shows in an unused slot.
            custom_colours: Cell::new([COLORREF(0x00FF_FFFF); 16]),
        };
        dialog.queue.add_dialog(window);
        dialog.prepare(template, place, dark);
        // SAFETY: the window is ours; the calls have no other preconditions.
        unsafe { ShowWindow(window, SW_SHOW) }.as_bool();
        dialog.bring_to_front();
        Ok(dialog)
    }

    /// Sets up the hidden dialog's icon, controls, place, and look, before it is first shown.
    fn prepare(&self, template: &DialogTemplate, place: Option<&MonitorPlacement>, dark: bool) {
        // SAFETY: the window is alive; an invalid one would give 0, and the icon then comes out at the default size.
        if let Some(icons) = WindowIcons::of_this_exe(unsafe { GetDpiForWindow(self.window) }) {
            icons.apply(self.window);
        }
        self.state.controls.replace(children_with_kinds(self.window, template));
        field::line_up(self.window, &self.state.controls.borrow());
        apply_faces(self.window, &self.state);
        for item in template.items.iter().filter(|item| item.kind == ItemKind::HotKey) {
            self.limit_hotkey_field(item.id);
        }
        for (before, item) in template.items.iter().zip(template.items.iter().skip(1)) {
            if let ItemKind::Spin { min, max } = item.kind {
                self.attach_arrows(item.id, before.id, (i32::from(min), i32::from(max)));
            }
        }
        if place.is_some() {
            self.move_to(place);
        }
        if dark {
            self.set_dark(true);
        }
    }

    /// Moves the hidden dialog to `place` before it is shown, so it never appears centred first. A failure leaves it
    /// centred.
    fn move_to(&self, place: Option<&MonitorPlacement>) {
        let mut rect = RECT::default();
        // SAFETY: the window is alive and `rect` is a live local.
        if unsafe { GetWindowRect(self.window, &raw mut rect) }.is_err() {
            return;
        }
        let size = (
            rect.right.saturating_sub(rect.left),
            rect.bottom.saturating_sub(rect.top),
        );
        let (x, y) = resolve_window_origin(place, &monitors(), size, (rect.left, rect.top));
        // SAFETY: the window is alive; only its position changes.
        unsafe {
            SetWindowPos(
                self.window,
                None,
                x,
                y,
                0,
                0,
                SWP_NOACTIVATE | SWP_NOSIZE | SWP_NOZORDER,
            )
        }
        .ok();
    }

    /// The monitor the dialog is on and its offset from that monitor's top-left, or `None` when Windows cannot say.
    #[must_use]
    pub fn placement(&self) -> Option<MonitorPlacement> {
        let mut rect = RECT::default();
        // SAFETY: the window is alive and `rect` is a live local.
        unsafe { GetWindowRect(self.window, &raw mut rect) }.ok()?;
        // SAFETY: a handle of a live window; the nearest monitor is always found.
        let monitor = named_monitor(unsafe { MonitorFromWindow(self.window, MONITOR_DEFAULTTONEAREST) })?;
        Some(MonitorPlacement {
            monitor: monitor.name,
            x: rect.left.saturating_sub(monitor.bounds.left),
            y: rect.top.saturating_sub(monitor.bounds.top),
        })
    }

    /// A bare or Shift-only key becomes Ctrl+key, so a shortcut can never be typed into a text field by accident.
    fn limit_hotkey_field(&self, id: u16) {
        let Some(control) = self.control(id) else {
            return;
        };
        let invalid = usize::try_from(HKCOMB_NONE | HKCOMB_S).unwrap_or(0);
        let fallback = isize::try_from(HOTKEYF_CONTROL).unwrap_or(0);
        // SAFETY: the control is alive; the arguments are the invalid combinations and the modifier that replaces them.
        self.quietly(|| unsafe { SendMessageW(control, HKM_SETRULES, Some(WPARAM(invalid)), Some(LPARAM(fallback))) });
    }

    /// Makes `buddy` (an edit) the number the arrows `arrows` step, within `range`; the edit keeps the number it had.
    fn attach_arrows(&self, arrows: u16, buddy: u16, (min, max): (i32, i32)) {
        let (Some(spin), Some(edit)) = (self.control(arrows), self.control(buddy)) else {
            return;
        };
        let start = self.text(buddy).trim().parse::<i32>().unwrap_or(min).clamp(min, max);
        let edit_handle = edit.0.expose_provenance();
        // SAFETY: both controls are alive; the arguments are a range, the buddy's handle, and a position. Setting the
        // buddy rewrites its text from the position, so the start is set after it.
        self.quietly(|| unsafe {
            SendMessageW(
                spin,
                UDM_SETRANGE32,
                Some(WPARAM(min.cast_unsigned() as usize)),
                Some(LPARAM(max as isize)),
            );
            SendMessageW(spin, UDM_SETBUDDY, Some(WPARAM(edit_handle)), None);
            SendMessageW(spin, UDM_SETPOS32, None, Some(LPARAM(start as isize)));
        });
    }

    /// The id of the edit these arrows step, or `None` for a control that is not arrows or has no edit.
    pub fn spin_buddy(&self, id: u16) -> Option<u16> {
        let spin = self.control(id)?;
        // SAFETY: the control is alive; UDM_GETBUDDY takes no arguments.
        let buddy = unsafe { SendMessageW(spin, UDM_GETBUDDY, None, None) }.0;
        if buddy == 0 {
            return None;
        }
        let handle = HWND(ptr::with_exposed_provenance_mut(buddy.cast_unsigned()));
        // SAFETY: the handle is the window the arrows named.
        u16::try_from(unsafe { GetDlgCtrlID(handle) }).ok()
    }

    /// The smallest and largest number these arrows step between.
    pub fn spin_range(&self, id: u16) -> Option<(i32, i32)> {
        let spin = self.control(id)?;
        let (mut min, mut max) = (0_i32, 0_i32);
        // SAFETY: the control is alive; both pointers are live locals the call fills.
        unsafe {
            SendMessageW(
                spin,
                UDM_GETRANGE32,
                Some(WPARAM(ptr::from_mut(&mut min).expose_provenance())),
                Some(LPARAM(ptr::from_mut(&mut max).expose_provenance().cast_signed())),
            )
        };
        Some((min, max))
    }

    /// The control with this id, or `None` when the dialog has none.
    fn control(&self, id: u16) -> Option<HWND> {
        // SAFETY: the dialog window is alive; a missing id only makes the call fail.
        unsafe { GetDlgItem(Some(self.window), i32::from(id)) }.ok()
    }

    fn quietly<T>(&self, change: impl FnOnce() -> T) -> T {
        let before = self.state.quiet.replace(true);
        let result = change();
        self.state.quiet.set(before);
        result
    }

    /// What an edit or label shows, or the empty string for an unknown id.
    pub fn text(&self, id: u16) -> String {
        let Some(control) = self.control(id) else {
            return String::new();
        };
        // SAFETY: the control is alive.
        let length = usize::try_from(unsafe { GetWindowTextLengthW(control) }).unwrap_or(0);
        let mut buffer = vec![0_u16; length + 1];
        // SAFETY: the buffer holds the text and its terminator.
        let copied = usize::try_from(unsafe { GetWindowTextW(control, &mut buffer) }).unwrap_or(0);
        buffer
            .get(..copied.min(length))
            .map_or_else(String::new, String::from_utf16_lossy)
    }

    pub fn set_text(&self, id: u16, text: &str) {
        let Some(control) = self.control(id) else {
            return;
        };
        let wide: Vec<u16> = text.encode_utf16().chain(Some(0)).collect();
        // SAFETY: the control is alive and `wide` is NUL-terminated and outlives the call, which copies it.
        self.quietly(|| unsafe { SetWindowTextW(control, PCWSTR(wide.as_ptr())) }.ok());
    }

    pub fn is_checked(&self, id: u16) -> bool {
        let Some(control) = self.control(id) else {
            return false;
        };
        // SAFETY: the control is alive; BM_GETCHECK takes no arguments.
        unsafe { SendMessageW(control, BM_GETCHECK, None, None) }.0 == 1
    }

    pub fn set_checked(&self, id: u16, on: bool) {
        let Some(control) = self.control(id) else {
            return;
        };
        // SAFETY: the control is alive; the argument is a check state.
        self.quietly(|| unsafe { SendMessageW(control, BM_SETCHECK, Some(WPARAM(usize::from(on))), None) });
    }

    /// Replaces the drop-down's entries and selects the one at `selected`; an index past the end selects none.
    pub fn set_choices(&self, id: u16, choices: &[String], selected: usize) {
        let Some(control) = self.control(id) else {
            return;
        };
        self.quietly(|| {
            // SAFETY: the control is alive; each string is NUL-terminated and outlives its call, which copies it.
            unsafe { SendMessageW(control, CB_RESETCONTENT, None, None) };
            for choice in choices {
                let wide: Vec<u16> = choice.encode_utf16().chain(Some(0)).collect();
                // SAFETY: as above.
                unsafe {
                    SendMessageW(
                        control,
                        CB_ADDSTRING,
                        None,
                        Some(LPARAM(wide.as_ptr().expose_provenance().cast_signed())),
                    )
                };
            }
            // SAFETY: the control is alive.
            unsafe { SendMessageW(control, CB_SETCURSEL, Some(WPARAM(selected)), None) };
        });
    }

    /// The selected entry's index, or `None` when nothing is selected.
    pub fn choice(&self, id: u16) -> Option<usize> {
        let control = self.control(id)?;
        // SAFETY: the control is alive; CB_GETCURSEL takes no arguments.
        let index = unsafe { SendMessageW(control, CB_GETCURSEL, None, None) }.0;
        if index == CB_ERR as isize {
            None
        } else {
            usize::try_from(index).ok()
        }
    }

    /// The combination a hotkey field holds; all zero when it is empty.
    pub fn hotkey(&self, id: u16) -> HotkeyKeys {
        let packed = self.control(id).map_or(0, |control| {
            // SAFETY: the control is alive; HKM_GETHOTKEY takes no arguments.
            unsafe { SendMessageW(control, HKM_GETHOTKEY, None, None) }.0
        });
        let key = u8::try_from(packed & 0xFF).unwrap_or(0);
        let modifiers = u8::try_from((packed >> 8) & 0xFF).unwrap_or(0);
        HotkeyKeys {
            ctrl: u32::from(modifiers) & HOTKEYF_CONTROL != 0,
            shift: u32::from(modifiers) & HOTKEYF_SHIFT != 0,
            alt: u32::from(modifiers) & HOTKEYF_ALT != 0,
            key,
        }
    }

    pub fn set_hotkey(&self, id: u16, keys: HotkeyKeys) {
        let Some(control) = self.control(id) else {
            return;
        };
        let modifiers = (u32::from(keys.ctrl) * HOTKEYF_CONTROL)
            | (u32::from(keys.shift) * HOTKEYF_SHIFT)
            | (u32::from(keys.alt) * HOTKEYF_ALT);
        let packed = (modifiers << 8) | u32::from(keys.key);
        // SAFETY: the control is alive; the argument is a packed key and modifiers.
        self.quietly(|| unsafe { SendMessageW(control, HKM_SETHOTKEY, Some(WPARAM(packed as usize)), None) });
    }

    /// Paints the swatch in `rgb` (`0xRRGGBB`).
    pub fn set_swatch(&self, id: u16, rgb: u32) {
        let Some(control) = self.control(id) else {
            return;
        };
        let colour = COLORREF(colorref_from_rgb(rgb));
        // SAFETY: no preconditions; the brush is kept in the state and deleted when replaced or dropped.
        let brush = unsafe { CreateSolidBrush(colour) };
        if let Some((_, old)) = self.state.swatches.borrow_mut().insert(id, (colour.0, brush)) {
            delete_brush(old);
        }
        // SAFETY: the control is alive; a null rectangle repaints all of it.
        unsafe { InvalidateRect(Some(control), None, true) }.as_bool();
    }

    pub fn set_enabled(&self, id: u16, on: bool) {
        if let Some(control) = self.control(id) {
            // SAFETY: the control is alive. The result is the previous state, which does not matter.
            unsafe { EnableWindow(control, on) }.as_bool();
        }
    }

    /// Shows the dialog above other windows and gives it the keyboard.
    pub fn bring_to_front(&self) {
        // SAFETY: the window is alive. Windows may refuse the foreground to a process that was not the last to get
        // input; the dialog is then still shown and has its taskbar button.
        unsafe {
            if IsIconic(self.window).as_bool() {
                ShowWindow(self.window, SW_RESTORE).as_bool();
            }
            SetForegroundWindow(self.window).as_bool();
        }
    }

    /// Shows `text` while the mouse rests on control `id`, enabled or greyed; once per control.
    pub fn set_tooltip(&self, id: u16, text: &str) {
        let (Some(control), Some(tips)) = (self.control(id), self.tip_window()) else {
            return;
        };
        let mut wide: Vec<u16> = text.encode_utf16().chain(Some(0)).collect();
        let text = PWSTR(wide.as_mut_ptr());
        // An enabled control takes the mouse itself; a greyed one leaves it to the dialog, so the tip is in both.
        let tools = [
            tool_info(
                self.window,
                TTF_IDISHWND | TTF_SUBCLASS,
                control.0.expose_provenance(),
                RECT::default(),
                text,
            ),
            tool_info(
                self.window,
                TTF_SUBCLASS,
                usize::from(id),
                place_in(self.window, control),
                text,
            ),
        ];
        for tool in &tools {
            // SAFETY: the tip window is alive; the description and the text it points to outlive the call, which
            // copies both.
            unsafe { SendMessageW(tips, TTM_ADDTOOLW, None, Some(tool_param(tool))) };
        }
        self.state.tipped.borrow_mut().push(id);
    }

    /// The tip control `id` shows, or `None` when it has none.
    pub fn tooltip(&self, id: u16) -> Option<String> {
        let (tips, control) = (self.state.tips.get()?, self.control(id)?);
        let mut buffer = [0_u16; TIP_TEXT_LIMIT];
        let tool = tool_info(
            self.window,
            TTF_IDISHWND,
            control.0.expose_provenance(),
            RECT::default(),
            PWSTR(buffer.as_mut_ptr()),
        );
        // SAFETY: the tip window is alive; the description and the buffer it points to are live locals, and the
        // buffer's length is passed. A control without a tip leaves the buffer empty.
        unsafe { SendMessageW(tips, TTM_GETTEXTW, Some(WPARAM(buffer.len())), Some(tool_param(&tool))) };
        let end = buffer.iter().position(|&unit| unit == 0).unwrap_or(buffer.len());
        (end > 0).then(|| String::from_utf16_lossy(buffer.get(..end).unwrap_or_default()))
    }

    /// The id of the tip the dialog shows over the middle of control `id`'s place, as the mouse would find it there
    /// while the control is greyed.
    #[cfg(test)]
    fn tip_over_place_of(&self, id: u16) -> Option<usize> {
        let (tips, control) = (self.state.tips.get()?, self.control(id)?);
        let place = place_in(self.window, control);
        let mut hit = TTHITTESTINFOW {
            hwnd: self.window,
            pt: POINT {
                x: i32::midpoint(place.left, place.right),
                y: i32::midpoint(place.top, place.bottom),
            },
            ti: tool_info(self.window, TOOLTIP_FLAGS(0), 0, RECT::default(), PWSTR::null()),
        };
        // SAFETY: the tip window is alive; `hit` is a live local the call fills.
        let found = unsafe {
            SendMessageW(
                tips,
                TTM_HITTESTW,
                None,
                Some(LPARAM(ptr::from_mut(&mut hit).expose_provenance().cast_signed())),
            )
        };
        (found.0 != 0).then_some(hit.ti.uId)
    }

    /// Draws the dialog dark, or light again: its title bar, background, text, fields, controls, and tips.
    pub fn set_dark(&self, on: bool) {
        self.state.dark.set(on);
        dark::apply(
            self.window,
            &self.state.controls.borrow(),
            self.state.tips.get(),
            &self.state.dark_brushes,
            on,
        );
        apply_faces(self.window, &self.state);
        // A new theme makes a drop-down list take its height from the font again.
        field::line_up(self.window, &self.state.controls.borrow());
    }

    pub fn is_dark(&self) -> bool {
        self.state.dark.get()
    }

    /// The dialog's tip window, made the first time a control asks for a tip; the dialog owns it, so it goes with it.
    fn tip_window(&self) -> Option<HWND> {
        if let Some(tips) = self.state.tips.get() {
            return Some(tips);
        }
        // SAFETY: no name asks for this executable's own module.
        let instance = unsafe { GetModuleHandleW(None) }.ok()?;
        // SAFETY: the class is the common controls' tip class, which `init_common_controls` registered; the owner is
        // the live dialog.
        let tips = unsafe {
            CreateWindowExW(
                WS_EX_TOPMOST,
                TOOLTIPS_CLASSW,
                PCWSTR::null(),
                WS_POPUP | WINDOW_STYLE(TTS_ALWAYSTIP | TTS_NOPREFIX),
                CW_USEDEFAULT,
                CW_USEDEFAULT,
                CW_USEDEFAULT,
                CW_USEDEFAULT,
                Some(self.window),
                None,
                Some(instance.into()),
                None,
            )
        }
        .ok()?;
        // SAFETY: the dialog is alive.
        let dpi = unsafe { GetDpiForWindow(self.window) };
        let width = isize::try_from(TIP_WIDTH_AT_96_DPI * dpi.max(96) / 96).unwrap_or(isize::MAX);
        // SAFETY: the tip window is alive; the argument is a width in pixels, past which a tip wraps.
        unsafe { SendMessageW(tips, TTM_SETMAXTIPWIDTH, None, Some(LPARAM(width))) };
        if self.state.dark.get() {
            dark::set_theme(tips, Some(w!("DarkMode_Explorer")));
        }
        self.state.tips.set(Some(tips));
        Some(tips)
    }

    /// The font a control draws its text in.
    #[cfg(test)]
    fn font_of(&self, id: u16) -> Option<LOGFONTW> {
        let control = self.control(id)?;
        // SAFETY: the control is alive; WM_GETFONT takes no arguments.
        let font = unsafe { SendMessageW(control, WM_GETFONT, None, None) }.0;
        font_description(HFONT(ptr::with_exposed_provenance_mut(font.cast_unsigned())))
    }

    /// Greys the whole dialog, or makes it usable again: while another window stands in front of it, as a modal one
    /// would.
    pub fn set_usable(&self, on: bool) {
        // SAFETY: the window is alive. The result is the previous state, which does not matter.
        unsafe { EnableWindow(self.window, on) }.as_bool();
    }

    pub fn is_usable(&self) -> bool {
        // SAFETY: the window is alive.
        unsafe { IsWindowEnabled(self.window) }.as_bool()
    }

    pub fn is_enabled(&self, id: u16) -> bool {
        // SAFETY: the control is alive.
        self.control(id)
            .is_some_and(|control| unsafe { IsWindowEnabled(control) }.as_bool())
    }

    /// Opens Windows' colour picker at `current` (`0xRRGGBB`), over this dialog until it closes; `None` when the user
    /// cancels it. The custom colours the user mixes are kept for the next picker this dialog opens.
    pub fn choose_color(&self, current: u32) -> Option<u32> {
        let mut custom = self.custom_colours.get();
        let mut request = CHOOSECOLORW {
            lStructSize: u32::try_from(size_of::<CHOOSECOLORW>()).unwrap_or(u32::MAX),
            hwndOwner: self.window,
            rgbResult: COLORREF(colorref_from_rgb(current)),
            lpCustColors: custom.as_mut_ptr(),
            Flags: CC_RGBINIT | CC_FULLOPEN,
            ..CHOOSECOLORW::default()
        };
        // SAFETY: `request` and the 16 custom colours it points to are live locals for the whole call, which is modal
        // and returns only once the picker is closed.
        let chosen = unsafe { ChooseColorW(&raw mut request) }.as_bool();
        self.custom_colours.set(custom);
        chosen.then(|| rgb_from_colorref(request.rgbResult.0))
    }
}

/// Red and blue swap places: the settings store `0xRRGGBB`, Windows a `COLORREF` of `0x00BBGGRR`.
const fn swap_red_and_blue(colour: u32) -> u32 {
    ((colour & 0xFF) << 16) | (colour & 0xFF00) | ((colour >> 16) & 0xFF)
}

pub const fn colorref_from_rgb(rgb: u32) -> u32 {
    swap_red_and_blue(rgb)
}

pub const fn rgb_from_colorref(colorref: u32) -> u32 {
    swap_red_and_blue(colorref)
}

/// What `font` is: its family, height, weight, and slant; `None` when Windows cannot say.
fn font_description(font: HFONT) -> Option<LOGFONTW> {
    let mut description = LOGFONTW::default();
    let size = i32::try_from(size_of::<LOGFONTW>()).unwrap_or(0);
    // SAFETY: `description` is a live local of the size passed; a handle that is no font only makes the call fail.
    let written = unsafe { GetObjectW(HGDIOBJ(font.0), size, Some(ptr::from_mut(&mut description).cast())) };
    (written == size).then_some(description)
}

fn delete_brush(brush: HBRUSH) {
    // SAFETY: the brush was created here and is deleted once; a failure leaks only the brush.
    unsafe { DeleteObject(HGDIOBJ(brush.0)) }.as_bool();
}

impl Drop for Dialog {
    fn drop(&mut self) {
        self.queue.remove_dialog(self.window);
        // SAFETY: the window was created on this thread, which owns it, and is destroyed once, here, before the
        // state its procedure reads is freed. A window already gone (its owner was destroyed first) only fails.
        unsafe { DestroyWindow(self.window) }.ok();
        for (_, (_, brush)) in self.state.swatches.borrow_mut().drain() {
            delete_brush(brush);
        }
        for font in self.state.face_fonts.borrow_mut().drain(..) {
            delete_font(font);
        }
    }
}

/// Gives each toggle and heading its face, and each hotkey field grey smoothing while the dialog is dark, in fonts made
/// from the dialog's font as it is now, and frees the fonts these replace. Windows hands every control the dialog's
/// font again after a DPI change, so this runs then too.
fn apply_faces(window: HWND, state: &State) {
    // SAFETY: the dialog is alive; WM_GETFONT takes no arguments.
    let dialog_font = unsafe { SendMessageW(window, WM_GETFONT, None, None) }.0;
    let dialog_font = HFONT(ptr::with_exposed_provenance_mut(dialog_font.cast_unsigned()));
    let Some(base) = font_description(dialog_font) else {
        return;
    };
    let dark = state.dark.get();
    let controls = state.controls.borrow();
    let mut made = Vec::new();
    for &(control, kind) in controls.iter() {
        let font = match font_for(kind, base, dark) {
            FontChoice::Leave => continue,
            FontChoice::Dialog => dialog_font,
            FontChoice::Made(description) => {
                // SAFETY: the description is a live local the call copies.
                let font = unsafe { CreateFontIndirectW(&raw const description) };
                if font.is_invalid() {
                    continue;
                }
                made.push(font);
                font
            }
        };
        // SAFETY: the control is alive; a font made here is freed only after it is replaced here or the dialog is gone.
        unsafe {
            SendMessageW(
                control,
                WM_SETFONT,
                Some(WPARAM(font.0.expose_provenance())),
                Some(LPARAM(1)),
            )
        };
    }
    for old in state.face_fonts.replace(made) {
        delete_font(old);
    }
}

/// The font a control draws in.
enum FontChoice {
    /// As Windows set it.
    Leave,
    /// The dialog's own.
    Dialog,
    /// One made from this description.
    Made(LOGFONTW),
}

/// The font a control of `kind` draws in, made from `base`, the dialog's.
fn font_for(kind: ItemKind, base: LOGFONTW, dark: bool) -> FontChoice {
    match kind {
        ItemKind::Toggle(face) => FontChoice::Made(face_description(base, face)),
        ItemKind::Heading => FontChoice::Made(heading(base)),
        // Coloured ClearType edges would come out in other colours once a dark hotkey field is turned light on dark.
        ItemKind::HotKey if dark => FontChoice::Made(grey_smoothed(base)),
        ItemKind::HotKey => FontChoice::Dialog,
        ItemKind::Label
        | ItemKind::GroupBox
        | ItemKind::CheckBox
        | ItemKind::Edit
        | ItemKind::NumberEdit
        | ItemKind::Button
        | ItemKind::DefaultButton
        | ItemKind::DropDownList
        | ItemKind::Swatch
        | ItemKind::Spin { .. } => FontChoice::Leave,
    }
}

/// `base` a third bigger and bold.
const fn heading(mut base: LOGFONTW) -> LOGFONTW {
    base.lfHeight = base.lfHeight / 3 * 4;
    base.lfWeight = FW_BOLD.0.cast_signed();
    base
}

/// `base` smoothed in shades of grey rather than with the coloured edges of `ClearType`.
const fn grey_smoothed(mut base: LOGFONTW) -> LOGFONTW {
    base.lfQuality = ANTIALIASED_QUALITY;
    base
}

/// Whether this Windows can draw a dialog dark with every control readable.
pub fn can_be_dark() -> bool {
    dark::supported()
}

/// The dialog's controls, each with the kind its template item gave it: Windows makes them in the template's order.
fn children_with_kinds(window: HWND, template: &DialogTemplate) -> Vec<(HWND, ItemKind)> {
    // SAFETY: the dialog is alive; a dialog without controls only makes the call fail.
    let first = unsafe { GetWindow(window, GW_CHILD) }.ok();
    let children = std::iter::successors(first, |&child| {
        // SAFETY: the child is alive; the last one only makes the call fail.
        unsafe { GetWindow(child, GW_HWNDNEXT) }.ok()
    });
    children.zip(template.items.iter().map(|item| item.kind)).collect()
}

/// Moves the tip over each tipped control's place to where the control is now, after a DPI change rescaled the dialog.
fn move_tip_places(window: HWND, state: &State) {
    let Some(tips) = state.tips.get() else {
        return;
    };
    for &id in state.tipped.borrow().iter() {
        // SAFETY: the dialog is alive; a missing id only makes the call fail.
        let Ok(control) = (unsafe { GetDlgItem(Some(window), i32::from(id)) }) else {
            continue;
        };
        let tool = tool_info(
            window,
            TTF_SUBCLASS,
            usize::from(id),
            place_in(window, control),
            PWSTR::null(),
        );
        // SAFETY: the tip window is alive; the description is a live local the call reads.
        unsafe { SendMessageW(tips, TTM_NEWTOOLRECTW, None, Some(tool_param(&tool))) };
    }
}

/// A tip's description: the window it belongs to, its id there, the place it covers when it is not a whole window,
/// and its text.
fn tool_info(window: HWND, flags: TOOLTIP_FLAGS, id: usize, place: RECT, text: PWSTR) -> TTTOOLINFOW {
    TTTOOLINFOW {
        // Without the last field: version 5 of the common controls, which a program without their version 6 in its
        // manifest gets, refuses the longer size, and version 6 takes the shorter one too.
        cbSize: u32::try_from(std::mem::offset_of!(TTTOOLINFOW, lpReserved)).unwrap_or(u32::MAX),
        uFlags: flags,
        hwnd: window,
        uId: id,
        rect: place,
        lpszText: text,
        ..TTTOOLINFOW::default()
    }
}

fn tool_param(tool: &TTTOOLINFOW) -> LPARAM {
    LPARAM(ptr::from_ref(tool).expose_provenance().cast_signed())
}

/// Where `control` is, in the dialog's client coordinates; empty when Windows cannot say.
fn place_in(dialog: HWND, control: HWND) -> RECT {
    let mut rect = RECT::default();
    // SAFETY: the control is alive and `rect` is a live local.
    if unsafe { GetWindowRect(control, &raw mut rect) }.is_err() {
        return RECT::default();
    }
    let mut corners = [
        POINT {
            x: rect.left,
            y: rect.top,
        },
        POINT {
            x: rect.right,
            y: rect.bottom,
        },
    ];
    // SAFETY: the dialog is alive; the points are a live local array the call rewrites.
    unsafe { MapWindowPoints(None, Some(dialog), &mut corners) };
    let [top_left, bottom_right] = corners;
    RECT {
        left: top_left.x,
        top: top_left.y,
        right: bottom_right.x,
        bottom: bottom_right.y,
    }
}

/// `base`, the dialog's font, in `face`.
fn face_description(mut base: LOGFONTW, face: Face) -> LOGFONTW {
    match face {
        Face::Bold => base.lfWeight = FW_BOLD.0.cast_signed(),
        Face::Italic => base.lfItalic = 1,
        Face::Symbols => {
            // In Windows 10 and 11 alike.
            let name = "Segoe MDL2 Assets".encode_utf16().chain(std::iter::repeat(0));
            for (slot, unit) in base.lfFaceName.iter_mut().zip(name) {
                *slot = unit;
            }
        }
    }
    base
}

fn delete_font(font: HFONT) {
    // SAFETY: the font was created here, no control draws in it any more, and it is deleted once; a failure leaks it.
    unsafe { DeleteObject(HGDIOBJ(font.0)) }.as_bool();
}

/// Turns the user's actions on the dialog into events; everything else is left to the default dialog handling.
///
/// # Safety
/// Only Windows calls this, with the arguments of a message for a dialog created by [`Dialog::open`].
unsafe extern "system" fn dialog_procedure(window: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> isize {
    if message == WM_INITDIALOG {
        // SAFETY: `lparam` is the state pointer `open` passed, which outlives the window.
        unsafe { SetWindowLongPtrW(window, GWLP_USERDATA, lparam.0) };
        return 1;
    }
    // SAFETY: reading a window's user data has no preconditions.
    let data = unsafe { GetWindowLongPtrW(window, GWLP_USERDATA) };
    let state = ptr::with_exposed_provenance::<State>(data.cast_unsigned());
    // SAFETY: non-zero data is the pointer `WM_INITDIALOG` stored; `Dialog` keeps the state alive until it has
    // destroyed the window, and only shared references are made from it. Messages sent while the controls are created
    // come first and find 0.
    let Some(state) = (unsafe { state.as_ref() }) else {
        return 0;
    };
    match message {
        WM_COMMAND => {
            command(state, wparam);
            1
        }
        WM_CLOSE => {
            report(state, CANCEL_ID, DialogChange::Clicked);
            // Handled: the dialog is closed by dropping it, not by Windows.
            1
        }
        WM_DRAWITEM => {
            // SAFETY: for this message `lparam` points to the `DRAWITEMSTRUCT` Windows built for the paint.
            let drawn = unsafe { ptr::with_exposed_provenance::<DRAWITEMSTRUCT>(lparam.0.cast_unsigned()).as_ref() };
            drawn.map_or(0, |item| {
                draw_swatch(state, item);
                1
            })
        }
        WM_SETCURSOR => isize::from(hand_over_swatch(state, window, wparam)),
        WM_CTLCOLORDLG | WM_CTLCOLORSTATIC | WM_CTLCOLORBTN | WM_CTLCOLOREDIT | WM_CTLCOLORLISTBOX
            if state.dark.get() =>
        {
            dark::colour(
                &state.dark_brushes,
                message,
                HDC(ptr::with_exposed_provenance_mut(wparam.0)),
            )
        }
        WM_DPICHANGED => {
            // Windows rescales the dialog and resets every control's font once this returns, so the faces follow.
            // SAFETY: the window is alive; the message carries nothing.
            unsafe { PostMessageW(Some(window), AFTER_DPI_CHANGE, WPARAM(0), LPARAM(0)) }.ok();
            0
        }
        AFTER_DPI_CHANGE => {
            field::line_up(window, &state.controls.borrow());
            apply_faces(window, state);
            move_tip_places(window, state);
            1
        }
        WM_NOTIFY if state.dark.get() => isize::from(draw_dark_button(state, window, lparam)),
        ASK_BORDER => {
            let brush = if state.dark.get() {
                state.dark_brushes.border.0.expose_provenance().cast_signed()
            } else {
                0
            };
            // SAFETY: the window is alive; the answer is the brush, or none.
            unsafe { SetWindowLongPtrW(window, MESSAGE_RESULT, brush) };
            1
        }
        _ => 0,
    }
}

/// Draws a button or a toggle dark when Windows asks how to draw it. True when it was drawn and Windows' own drawing is
/// to be skipped.
fn draw_dark_button(state: &State, window: HWND, lparam: LPARAM) -> bool {
    // SAFETY: for WM_NOTIFY `lparam` points to the header Windows filled for the notice.
    let Some(header) = (unsafe { ptr::with_exposed_provenance::<NMHDR>(lparam.0.cast_unsigned()).as_ref() }) else {
        return false;
    };
    let is_button = header.code == NM_CUSTOMDRAW
        && state.controls.borrow().iter().any(|&(control, kind)| {
            control == header.hwndFrom
                && matches!(kind, ItemKind::Button | ItemKind::DefaultButton | ItemKind::Toggle(_))
        });
    if !is_button {
        return false;
    }
    // SAFETY: a button's custom-draw notice is a whole `NMCUSTOMDRAW`, which starts with the header.
    let Some(request) = (unsafe { ptr::with_exposed_provenance::<NMCUSTOMDRAW>(lparam.0.cast_unsigned()).as_ref() })
    else {
        return false;
    };
    if request.dwDrawStage != CDDS_PREPAINT {
        return false;
    }
    // SAFETY: the button is alive; BM_GETCHECK takes no arguments.
    let on = unsafe { SendMessageW(header.hwndFrom, BM_GETCHECK, None, None) }.0 == 1;
    dark::draw_button(request, on);
    // SAFETY: the window is alive; the answer tells Windows the button is drawn.
    unsafe { SetWindowLongPtrW(window, MESSAGE_RESULT, isize::try_from(CDRF_SKIPDEFAULT).unwrap_or(4)) };
    true
}

fn command(state: &State, wparam: WPARAM) {
    let id = u16::try_from(wparam.0 & 0xFFFF).unwrap_or(0);
    let code = u32::try_from((wparam.0 >> 16) & 0xFFFF).unwrap_or(0);
    let change = match code {
        BN_CLICKED => DialogChange::Clicked,
        EN_CHANGE => DialogChange::Edited,
        CBN_SELCHANGE => DialogChange::Selected,
        _ => return,
    };
    report(state, id, change);
}

fn report(state: &State, control: u16, change: DialogChange) {
    if !state.quiet.get() {
        state.sink.send(UiEvent::Dialog { control, change });
    }
}

/// The swatch a `WM_SETCURSOR` or draw message is about, by its control handle.
fn swatch_id(state: &State, control: HWND) -> Option<u16> {
    // SAFETY: the handle is the control Windows named in the message; a handle that is not a control gives 0.
    let id = u16::try_from(unsafe { GetDlgCtrlID(control) }).ok()?;
    state.swatches.borrow().contains_key(&id).then_some(id)
}

/// A swatch under the mouse shows the pointing hand, so it reads as clickable. True when the cursor was set.
fn hand_over_swatch(state: &State, window: HWND, wparam: WPARAM) -> bool {
    let control = HWND(ptr::with_exposed_provenance_mut(wparam.0));
    if swatch_id(state, control).is_none() {
        return false;
    }
    // SAFETY: the stock hand cursor is shared and needs no release; setting the cursor and the dialog's message result
    // have no other preconditions.
    unsafe {
        if let Ok(hand) = LoadCursorW(None, IDC_HAND) {
            SetCursor(Some(hand));
        }
        SetWindowLongPtrW(window, MESSAGE_RESULT, 1);
    }
    true
}

/// Paints a swatch: its colour filled, a frame, and a dotted rectangle while it has the keyboard.
fn draw_swatch(state: &State, item: &DRAWITEMSTRUCT) {
    let Ok(id) = u16::try_from(item.CtlID) else {
        return;
    };
    let Some(brush) = state.swatches.borrow().get(&id).map(|&(_, brush)| brush) else {
        return;
    };
    let inner = RECT {
        left: item.rcItem.left + 2,
        top: item.rcItem.top + 2,
        right: item.rcItem.right - 2,
        bottom: item.rcItem.bottom - 2,
    };
    // SAFETY: the device context and rectangle are the ones Windows passed for this paint, live for the call; the
    // frame's brush is a system colour brush, which is never freed, or the dialog's own dark one, which outlives it.
    unsafe {
        // The usual black frame would vanish on the dark background, around a black swatch most of all.
        let frame = if state.dark.get() {
            state.dark_brushes.border
        } else {
            GetSysColorBrush(COLOR_WINDOWFRAME)
        };
        FillRect(item.hDC, &raw const item.rcItem, brush);
        FrameRect(item.hDC, &raw const item.rcItem, frame);
        if item.itemState.0 & ODS_FOCUS.0 != 0 {
            DrawFocusRect(item.hDC, &raw const inner).as_bool();
        }
    }
}

mod dark;
mod field;
#[cfg(test)]
mod tests;
