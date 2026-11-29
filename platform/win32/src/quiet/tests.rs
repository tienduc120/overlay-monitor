use windows::Win32::Foundation::HANDLE;
use windows::Win32::System::StationsAndDesktops::{GetThreadDesktop, GetUserObjectInformationW, UOI_NAME};
use windows::Win32::System::Threading::GetCurrentThreadId;

use super::stay_on_visible_desktop;
use crate::ui::MessageWindow;

/// The name of the desktop this thread's windows open on.
fn this_threads_desktop() -> String {
    let mut name = [0_u16; 128];
    // SAFETY: the desktop is this thread's own, which needs no closing; the buffer's size in bytes is passed.
    unsafe {
        let desktop = GetThreadDesktop(GetCurrentThreadId()).unwrap();
        GetUserObjectInformationW(
            HANDLE(desktop.0),
            UOI_NAME,
            Some(name.as_mut_ptr().cast()),
            u32::try_from(size_of_val(&name)).unwrap(),
            None,
        )
        .unwrap();
    }
    let end = name.iter().position(|&unit| unit == 0).unwrap();
    String::from_utf16_lossy(&name[..end])
}

#[test]
fn a_test_window_opens_on_a_desktop_no_one_sees() {
    let _window = MessageWindow::create().unwrap();

    assert_eq!(this_threads_desktop(), "OverlayMonitorTests");
}

#[test]
fn a_test_that_needs_the_visible_desktop_stays_there() {
    stay_on_visible_desktop();

    let _window = MessageWindow::create().unwrap();

    assert_eq!(this_threads_desktop(), "Default");
}
