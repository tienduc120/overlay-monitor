use std::fs;
use std::path::Path;
use std::process::Command;

use monitor_application::{StartupTask, TaskPlan};

use super::*;

const SID: &str = "S-1-5-21-1-2-3-1001";
const SIGN_IN: TaskPlan = TaskPlan {
    at_sign_in: true,
    highest: false,
};
const ADMIN: TaskPlan = TaskPlan {
    at_sign_in: false,
    highest: true,
};
const ADMIN_AT_SIGN_IN: TaskPlan = TaskPlan {
    at_sign_in: true,
    highest: true,
};

fn xml(plan: TaskPlan) -> String {
    task_xml(Path::new(r"C:\Apps\overlay-monitor.exe"), SID, plan)
}

#[test]
fn a_task_at_sign_in_runs_the_program_when_the_user_signs_in_and_says_so() {
    let xml = xml(SIGN_IN);
    assert!(
        xml.contains(&format!(
            "<LogonTrigger><Enabled>true</Enabled><UserId>{SID}</UserId></LogonTrigger>"
        )),
        "{xml}"
    );
    assert!(xml.contains("<LogonType>InteractiveToken</LogonType>"), "{xml}");
    assert!(
        xml.contains(r"<Exec><Command>C:\Apps\overlay-monitor.exe</Command><Arguments>--from-task</Arguments></Exec>"),
        "the program knows the task started it: {xml}"
    );
}

#[test]
fn a_task_for_administrator_alone_is_started_only_on_demand() {
    let xml = xml(ADMIN);
    assert!(!xml.contains("<LogonTrigger>"), "{xml}");
    assert!(xml.contains("<AllowStartOnDemand>true</AllowStartOnDemand>"), "{xml}");
}

#[test]
fn only_a_task_for_administrator_runs_with_the_highest_rights() {
    assert!(xml(ADMIN_AT_SIGN_IN).contains("<RunLevel>HighestAvailable</RunLevel>"));
    assert!(xml(SIGN_IN).contains("<RunLevel>LeastPrivilege</RunLevel>"));
}

#[test]
fn the_task_says_which_app_it_starts() {
    let xml = xml(SIGN_IN);
    assert!(
        xml.contains("<Description>Starts FPS &amp; Temp Overlay.</Description>"),
        "{xml}"
    );
}

#[test]
fn the_task_is_never_stopped_after_three_days_or_on_battery() {
    let xml = xml(SIGN_IN);
    assert!(xml.contains("<ExecutionTimeLimit>PT0S</ExecutionTimeLimit>"), "{xml}");
    assert!(
        xml.contains("<DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>"),
        "{xml}"
    );
    assert!(
        xml.contains("<StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>"),
        "{xml}"
    );
}

#[test]
fn a_path_with_xml_characters_is_escaped() {
    let xml = task_xml(Path::new(r"C:\A&B\<x>.exe"), SID, SIGN_IN);
    assert!(xml.contains(r"<Command>C:\A&amp;B\&lt;x&gt;.exe</Command>"), "{xml}");
}

#[test]
fn the_file_is_utf16_with_a_byte_order_mark() {
    let bytes = utf16_with_bom("a\u{e9}");
    assert_eq!(bytes, [0xFF, 0xFE, b'a', 0x00, 0xE9, 0x00]);
}

#[test]
fn only_a_change_that_touches_an_administrator_task_needs_the_prompt() {
    assert!(!needs_prompt(None, Some(SIGN_IN), false));
    assert!(needs_prompt(None, Some(ADMIN), false));
    assert!(
        needs_prompt(Some(ADMIN), Some(SIGN_IN), false),
        "replacing the administrator task"
    );
    assert!(needs_prompt(Some(ADMIN_AT_SIGN_IN), None, false), "removing it");
    assert!(
        !needs_prompt(None, Some(ADMIN_AT_SIGN_IN), true),
        "an elevated copy changes it itself"
    );
}

#[test]
fn the_administrator_copy_is_told_the_task_and_the_user() {
    assert_eq!(
        helper_args(Some(ADMIN_AT_SIGN_IN), SID),
        ["--set-task", "admin,sign-in", "--user", SID]
    );
}

#[test]
fn every_task_survives_the_trip_through_the_command_line() {
    let on_demand = TaskPlan {
        at_sign_in: false,
        highest: false,
    };
    for plan in [
        None,
        Some(SIGN_IN),
        Some(ADMIN),
        Some(ADMIN_AT_SIGN_IN),
        Some(on_demand),
    ] {
        assert_eq!(parse_task_arg(&task_arg(plan)), Some(plan), "{plan:?}");
    }
    assert_eq!(parse_task_arg("everything"), None);
}

#[test]
fn an_administrator_copy_that_ended_badly_is_a_failure() {
    helper_outcome(0).unwrap();
    let failed = helper_outcome(1);

    assert!(matches!(failed, Err(SchtasksError::Helper(1))), "{failed:?}");
}

fn refused_delete() -> SchtasksError {
    SchtasksError::Failed {
        action: "/Delete",
        status: String::from("exit code: 1"),
        output: String::from("ERROR: Access is denied."),
    }
}

#[test]
fn a_refused_delete_of_a_task_that_is_still_listed_is_reported() {
    let outcome = removal(Err(refused_delete()), || true);

    assert!(
        matches!(outcome, Err(SchtasksError::Failed { action: "/Delete", .. })),
        "{outcome:?}"
    );
}

#[test]
fn a_refused_delete_of_a_task_that_is_not_there_is_done() {
    removal(Err(refused_delete()), || false).unwrap();
    removal(Ok(()), || panic!("a deleted task needs no look")).unwrap();
}

#[test]
fn schtasks_that_cannot_run_is_reported_whatever_the_list_says() {
    let outcome = removal(Err(SchtasksError::Run(io::Error::other("not found"))), || false);

    assert!(matches!(outcome, Err(SchtasksError::Run(_))), "{outcome:?}");
}

#[test]
#[ignore = "needs an elevated terminal"]
fn the_task_can_be_created_changed_and_removed() {
    let name = "Overlay Monitor test";
    let work = std::env::temp_dir().join(format!("overlay-monitor-startup-{}", std::process::id()));
    fs::create_dir_all(&work).expect("a work folder");
    let sid = platform_win32::account::current_user_sid().expect("a sid");
    let task = SchtasksStartup::new(name, std::env::current_exe().expect("an exe"), sid, work.clone(), true);
    let exists = || {
        Command::new("schtasks.exe")
            .args(["/Query", "/TN", name])
            .output()
            .expect("schtasks runs")
            .status
            .success()
    };

    task.set(None, Some(ADMIN_AT_SIGN_IN)).expect("registers");
    let present = exists();
    task.set(Some(ADMIN_AT_SIGN_IN), Some(SIGN_IN)).expect("replaces");
    let replaced = exists();
    task.set(Some(SIGN_IN), None).expect("removes");
    let after = exists();
    fs::remove_dir_all(&work).ok();

    assert!(present && replaced, "the task exists after it is set");
    assert!(!after, "the task is gone after it is removed");
}
