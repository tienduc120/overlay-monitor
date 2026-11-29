use monitor_application::APP_NAME;
use platform_win32::dialog::{DialogChange, ItemKind};
use platform_win32::ui::MessageWindow;

use super::{AboutOutcome, AboutWindow, PRIVACY_URL, WEBSITE_URL, about_outcome, about_template};

#[test]
fn the_about_window_names_the_app_its_version_its_author_and_its_licence() {
    let template = about_template();
    let texts: Vec<&str> = template.items.iter().map(|item| item.text.as_str()).collect();

    let heading = template
        .items
        .iter()
        .find(|item| item.kind == ItemKind::Heading)
        .unwrap();
    assert_eq!(heading.text, APP_NAME);
    assert!(
        texts.contains(&format!("Version {}", env!("CARGO_PKG_VERSION")).as_str()),
        "{texts:?}"
    );
    assert!(texts.iter().any(|text| text.contains("Tien Duc")), "{texts:?}");
    assert!(texts.iter().any(|text| text.contains("MIT License")), "{texts:?}");
    assert_eq!(template.title, format!("About {APP_NAME}"));
    let ok = template.items.iter().find(|item| item.id == 1).unwrap();
    assert_eq!((ok.kind, ok.text.as_str()), (ItemKind::DefaultButton, "OK"));
}

#[test]
fn its_buttons_ask_for_the_website_the_privacy_policy_or_to_close() {
    let website = about_template()
        .items
        .iter()
        .find(|item| item.text == "Website")
        .unwrap()
        .id;
    let privacy = about_template()
        .items
        .iter()
        .find(|item| item.text == "Privacy policy")
        .unwrap()
        .id;

    assert_eq!(
        about_outcome(website, DialogChange::Clicked),
        AboutOutcome::Open(WEBSITE_URL)
    );
    assert_eq!(
        about_outcome(privacy, DialogChange::Clicked),
        AboutOutcome::Open(PRIVACY_URL)
    );
    assert_eq!(about_outcome(1, DialogChange::Clicked), AboutOutcome::Close);
    assert_eq!(
        about_outcome(2, DialogChange::Clicked),
        AboutOutcome::Close,
        "Esc or the close box"
    );
}

#[test]
fn it_opens_in_the_look_it_is_given() {
    let window = MessageWindow::create().unwrap();

    let about = AboutWindow::open(&window, true).unwrap();

    assert!(about.dialog().is_dark());
}

#[test]
fn its_links_go_to_the_projects_own_pages() {
    assert_eq!(WEBSITE_URL, "https://github.com/tienduc120/overlay-monitor");
    assert_eq!(
        PRIVACY_URL,
        "https://github.com/tienduc120/overlay-monitor/blob/main/PRIVACY.md"
    );
}
