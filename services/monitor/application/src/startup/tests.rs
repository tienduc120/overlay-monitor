use super::{Elevation, StartedAs, TaskPlan};
use crate::SystemSettings;

const NEITHER: SystemSettings = SystemSettings {
    start_with_windows: false,
    show_tray_icon: true,
    run_as_administrator: false,
};
const START: SystemSettings = SystemSettings {
    start_with_windows: true,
    ..NEITHER
};
const ADMIN: SystemSettings = SystemSettings {
    run_as_administrator: true,
    ..NEITHER
};
const BOTH: SystemSettings = SystemSettings {
    start_with_windows: true,
    run_as_administrator: true,
    ..NEITHER
};

const SIGN_IN_TASK: TaskPlan = TaskPlan {
    at_sign_in: true,
    highest: false,
};
const ADMIN_TASK: TaskPlan = TaskPlan {
    at_sign_in: false,
    highest: true,
};
const ADMIN_AT_SIGN_IN_TASK: TaskPlan = TaskPlan {
    at_sign_in: true,
    highest: true,
};

const STARTED_BY_HAND: StartedAs = StartedAs {
    elevated: false,
    by_task: false,
};

#[test]
fn without_either_choice_there_is_no_task() {
    assert_eq!(Elevation::Chosen.task_plan(NEITHER), None);
    assert_eq!(Elevation::Always.task_plan(NEITHER), None);
}

#[test]
fn start_with_windows_alone_starts_with_the_users_own_rights() {
    assert_eq!(Elevation::Chosen.task_plan(START), Some(SIGN_IN_TASK));
}

#[test]
fn administrator_by_choice_is_a_task_on_demand_and_at_sign_in_when_asked() {
    assert_eq!(Elevation::Chosen.task_plan(ADMIN), Some(ADMIN_TASK));
    assert_eq!(Elevation::Chosen.task_plan(BOTH), Some(ADMIN_AT_SIGN_IN_TASK));
}

#[test]
fn a_build_that_always_asks_has_a_task_only_to_start_with_windows() {
    assert_eq!(Elevation::Always.task_plan(ADMIN), None);
    assert_eq!(Elevation::Always.task_plan(START), Some(ADMIN_AT_SIGN_IN_TASK));
}

#[test]
fn a_copy_started_by_hand_hands_off_when_the_settings_ask_for_administrator() {
    assert!(Elevation::Chosen.hands_off_to_task(ADMIN, STARTED_BY_HAND));
    assert!(!Elevation::Chosen.hands_off_to_task(START, STARTED_BY_HAND));
}

#[test]
fn an_elevated_copy_or_one_the_task_started_never_hands_off() {
    let elevated = StartedAs {
        elevated: true,
        by_task: false,
    };
    let by_task = StartedAs {
        elevated: false,
        by_task: true,
    };

    assert!(!Elevation::Chosen.hands_off_to_task(ADMIN, elevated));
    assert!(
        !Elevation::Chosen.hands_off_to_task(ADMIN, by_task),
        "an account that cannot be elevated would start the task over and over"
    );
}

#[test]
fn a_build_that_always_asks_never_hands_off() {
    assert!(!Elevation::Always.hands_off_to_task(BOTH, STARTED_BY_HAND));
}
