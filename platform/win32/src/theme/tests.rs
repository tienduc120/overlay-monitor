use super::*;

#[test]
fn apps_are_dark_only_when_windows_says_they_are_not_light() {
    assert!(dark_from(Ok(0)));
    assert!(!dark_from(Ok(1)));
}

#[test]
fn a_windows_without_the_choice_counts_as_light() {
    assert!(!dark_from(Err(Win32Error::empty())));
}
