use std::ffi::OsStr;
use std::path::Path;

use windows::Win32::Foundation::{APPMODEL_ERROR_NO_PACKAGE, ERROR_INSUFFICIENT_BUFFER};

use super::{execution_alias, is_packaged, packaged_from};

#[test]
fn an_alias_lives_in_the_users_windows_apps_folder() {
    let local = Path::new(r"C:\Users\someone\AppData\Local");

    let alias = execution_alias(local, "overlay-monitor.exe");

    let below_local: Vec<&OsStr> = alias.strip_prefix(local).unwrap().iter().collect();
    assert_eq!(below_local, ["Microsoft", "WindowsApps", "overlay-monitor.exe"]);
}

#[test]
fn only_the_no_package_answer_means_no_package() {
    assert!(!packaged_from(APPMODEL_ERROR_NO_PACKAGE));
    assert!(
        packaged_from(ERROR_INSUFFICIENT_BUFFER),
        "a process with a package is told its name needs room"
    );
}

#[test]
fn a_test_runs_outside_a_package() {
    assert!(!is_packaged(), "a test runs from the build folder");
}
