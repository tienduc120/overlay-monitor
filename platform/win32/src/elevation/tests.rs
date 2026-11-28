use windows::Win32::Foundation::{E_ACCESSDENIED, ERROR_CANCELLED};

use super::{RunAsError, command_line, is_elevated, run_as_error};

#[test]
fn whether_this_process_is_elevated_can_be_read() {
    let _elevated: bool = is_elevated().unwrap();
}

#[test]
fn a_refused_prompt_is_told_apart_from_other_failures() {
    let refused = run_as_error(windows::core::Error::from(ERROR_CANCELLED.to_hresult()));
    let other = run_as_error(windows::core::Error::from(E_ACCESSDENIED));

    assert!(matches!(refused, RunAsError::Cancelled), "{refused:?}");
    assert!(matches!(other, RunAsError::Start(_)), "{other:?}");
}

#[test]
fn the_command_line_quotes_what_needs_it() {
    let args = ["--plain", "two words", "", r#"say "hi""#, r"ends\"].map(str::to_owned);

    assert_eq!(command_line(&args), r#"--plain "two words" "" "say \"hi\"" ends\"#);
}

#[test]
fn a_trailing_backslash_is_doubled_before_the_closing_quote() {
    assert_eq!(command_line(&[r"a b\".to_owned()]), r#""a b\\""#);
}
