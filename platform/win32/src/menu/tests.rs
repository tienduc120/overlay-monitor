use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{MF_CHECKED, MF_GRAYED, MF_STRING, PostMessageW, WM_CANCELMODE};

use super::{MenuItem, flags, show_popup_menu};
use crate::ui::MessageWindow;

fn plain() -> MenuItem {
    MenuItem {
        id: 1,
        text: String::from("Show overlay"),
        checked: false,
        enabled: true,
    }
}

fn ticked() -> MenuItem {
    MenuItem {
        checked: true,
        ..plain()
    }
}

fn ticked_and_fixed() -> MenuItem {
    MenuItem {
        enabled: false,
        ..ticked()
    }
}

#[test]
fn a_menu_dismissed_without_a_choice_answers_none() {
    let window = MessageWindow::create().unwrap();
    let items = [ticked()];
    // SAFETY: the window is alive on this thread; the posted message carries no data. It reaches the menu's own
    // loop and dismisses it.
    unsafe { PostMessageW(Some(window.handle()), WM_CANCELMODE, WPARAM(0), LPARAM(0)) }.unwrap();

    let chosen = show_popup_menu(&window, &items, 0, 0);

    assert_eq!(chosen, None);
}

#[test]
fn an_entry_shows_its_tick_and_greys_out_when_it_cannot_be_chosen() {
    assert_eq!(flags(&plain()), MF_STRING);
    assert_eq!(flags(&ticked()), MF_STRING | MF_CHECKED);
    assert_eq!(flags(&ticked_and_fixed()), MF_STRING | MF_CHECKED | MF_GRAYED);
}
