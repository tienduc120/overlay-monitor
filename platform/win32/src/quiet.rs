//! Test windows on a desktop no one sees, so a test run neither covers the screen nor takes the keyboard. Only in this
//! crate's own tests and with the `quiet-windows` feature, which only tests ask for.

use std::cell::Cell;

use windows::Win32::Foundation::GENERIC_ALL;
use windows::Win32::System::StationsAndDesktops::{CreateDesktopW, DESKTOP_CONTROL_FLAGS, SetThreadDesktop};
use windows::core::w;

thread_local! {
    /// Whether this thread has settled which desktop its windows open on.
    static SETTLED: Cell<bool> = const { Cell::new(false) };
}

/// Moves this thread to the hidden desktop before its first window, unless it chose the visible one. A thread that
/// cannot move, because it has a window already, stays where it is.
pub(crate) fn enter() {
    if SETTLED.with(|settled| settled.replace(true)) {
        return;
    }
    // SAFETY: the name is a static string and the other arguments ask for nothing more; an existing desktop of that
    // name is opened. The handle stays open for the process's life, which a desktop in use needs.
    let Ok(desktop) = (unsafe {
        CreateDesktopW(
            w!("OverlayMonitorTests"),
            None,
            None,
            DESKTOP_CONTROL_FLAGS(0),
            GENERIC_ALL.0,
            None,
        )
    }) else {
        return;
    };
    // SAFETY: the desktop was just opened; a thread with windows already is refused, which leaves it where it was.
    unsafe { SetThreadDesktop(desktop) }.ok();
}

/// Keeps this thread's windows on the visible desktop, for a test that needs the taskbar or a person's eyes. Call it
/// before the thread's first window.
pub fn stay_on_visible_desktop() {
    SETTLED.with(|settled| settled.set(true));
}

#[cfg(test)]
mod tests;
