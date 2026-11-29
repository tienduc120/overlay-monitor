use crate::icon::Icon;
use crate::quiet::stay_on_visible_desktop;
use crate::tray::TrayIcon;
use crate::ui::MessageWindow;

#[test]
fn the_icon_can_be_added_added_again_and_removed() {
    // The taskbar is on the visible desktop only.
    stay_on_visible_desktop();
    let window = MessageWindow::create().unwrap();

    let image = Icon::stock().unwrap();
    let icon = TrayIcon::create(&window, "Overlay Monitor test", &image);
    icon.readd().unwrap();
    let again = icon.readd();
    drop(icon);

    assert!(
        again.is_ok(),
        "re-adding after an Explorer restart must work: {again:?}"
    );
}

#[test]
fn a_removed_icon_is_gone_until_it_is_added_again() {
    stay_on_visible_desktop();
    let window = MessageWindow::create().unwrap();
    let image = Icon::stock().unwrap();
    let icon = TrayIcon::create(&window, "Overlay Monitor test", &image);
    let before = icon.is_shown();
    icon.readd().unwrap();
    let added = icon.is_shown();

    icon.remove();
    let removed = icon.is_shown();
    icon.readd().unwrap();

    assert_eq!((before, added, removed, icon.is_shown()), (false, true, false, true));
}

#[test]
fn a_tray_icon_made_before_the_shell_is_ready_is_added_later() {
    stay_on_visible_desktop();
    let window = MessageWindow::create().unwrap();
    let image = Icon::stock().unwrap();

    let icon = TrayIcon::create(&window, "Overlay Monitor test", &image);
    let added = icon.readd();

    assert!(added.is_ok(), "the first add may come through readd: {added:?}");
}
