//! How the app starts: whether this build asks for administrator by itself, and the Task Scheduler task the settings
//! call for (ADR-0020, ADR-0023).

use crate::SystemSettings;

/// Whether this build asks for administrator by itself or leaves it to the user.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Elevation {
    /// The exe asks for administrator at every start (the zip).
    Always,
    /// The user turns it on in the settings (the Store package).
    Chosen,
}

/// The task that starts the app: when, and with which rights.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TaskPlan {
    /// Started when the user signs in, as well as on demand.
    pub at_sign_in: bool,
    /// Runs with the highest rights the user has, so as administrator for an administrator, with no prompt.
    pub highest: bool,
}

/// How this copy was started, which decides whether it hands off to the task.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StartedAs {
    pub elevated: bool,
    /// Started by the task, which never hands off again: on an account that cannot be elevated it would loop.
    pub by_task: bool,
}

impl Elevation {
    /// The task `system` calls for in this build, or `None` for no task. A build that always asks needs one only to
    /// start with Windows, without a prompt; a build that leaves it to the user starts as administrator through one.
    #[must_use]
    pub const fn task_plan(self, system: SystemSettings) -> Option<TaskPlan> {
        let highest = match self {
            Self::Always => true,
            Self::Chosen => system.run_as_administrator,
        };
        let on_demand = matches!(self, Self::Chosen) && system.run_as_administrator;
        if system.start_with_windows || on_demand {
            Some(TaskPlan {
                at_sign_in: system.start_with_windows,
                highest,
            })
        } else {
            None
        }
    }

    /// Whether a copy started as `started` should start the task instead, which runs it as administrator, and exit.
    #[must_use]
    pub const fn hands_off_to_task(self, system: SystemSettings, started: StartedAs) -> bool {
        matches!(self, Self::Chosen) && system.run_as_administrator && !started.elevated && !started.by_task
    }
}

#[cfg(test)]
mod tests;
