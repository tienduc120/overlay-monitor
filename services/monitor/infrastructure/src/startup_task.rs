//! The Task Scheduler task that starts the app at sign-in, as administrator without a prompt, or both (ADR-0020,
//! ADR-0023). The task is registered by `schtasks.exe` from an XML definition. A change that touches a task with the
//! highest rights needs an elevated process, so an unelevated copy hands it to a copy of itself started as
//! administrator, which asks the user once.

use std::fs;
use std::io;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::time::Duration;

use monitor_application::{APP_NAME, StartupTask, StartupTaskError, TaskPlan};
use platform_win32::elevation::{RunAsError, run_as_administrator};

/// The argument the task starts the program with, so a copy it started never hands off to it again.
pub const FROM_TASK_ARG: &str = "--from-task";
/// The arguments that make the program only set the task, as `--set-task <task> --user <sid>`, and exit.
pub const SET_TASK_ARG: &str = "--set-task";
pub const USER_ARG: &str = "--user";

/// Keeps `schtasks.exe` from flashing a console window.
const CREATE_NO_WINDOW: u32 = 0x0800_0000;
/// How long the copy started as administrator may take to set the task, not counting the prompt.
const HELPER_LIMIT: Duration = Duration::from_secs(30);

/// Why the task could not be changed.
#[derive(Debug, thiserror::Error)]
enum SchtasksError {
    #[error("write the task definition")]
    WriteDefinition(#[source] io::Error),
    #[error("run schtasks.exe")]
    Run(#[source] io::Error),
    #[error("schtasks.exe {action} failed ({status}): {output}")]
    Failed {
        action: &'static str,
        status: String,
        output: String,
    },
    #[error("start a copy as administrator")]
    Administrator(#[source] RunAsError),
    #[error("the copy run as administrator could not change the task (exit code {0}); its log says why")]
    Helper(u32),
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

/// The task definition: runs `program` on demand, and when `user_sid` signs in if the plan says so, with the user's
/// own or highest rights; it is never stopped (the default limits stop a task after three days and when the power goes
/// to the battery).
pub fn task_xml(program: &Path, user_sid: &str, plan: TaskPlan) -> String {
    let sid = escape(user_sid);
    let app = escape(APP_NAME);
    let program = escape(&program.to_string_lossy());
    let triggers = if plan.at_sign_in {
        format!("<Triggers><LogonTrigger><Enabled>true</Enabled><UserId>{sid}</UserId></LogonTrigger></Triggers>")
    } else {
        String::new()
    };
    let run_level = if plan.highest {
        "HighestAvailable"
    } else {
        "LeastPrivilege"
    };
    format!(
        r#"<?xml version="1.0" encoding="UTF-16"?>
<Task version="1.2" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
  <RegistrationInfo><Description>Starts {app}.</Description></RegistrationInfo>
  {triggers}
  <Principals><Principal id="Author"><UserId>{sid}</UserId><LogonType>InteractiveToken</LogonType><RunLevel>{run_level}</RunLevel></Principal></Principals>
  <Settings>
    <MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>
    <DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>
    <StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>
    <ExecutionTimeLimit>PT0S</ExecutionTimeLimit>
    <Priority>5</Priority>
    <AllowStartOnDemand>true</AllowStartOnDemand>
    <Enabled>true</Enabled>
  </Settings>
  <Actions Context="Author"><Exec><Command>{program}</Command><Arguments>{FROM_TASK_ARG}</Arguments></Exec></Actions>
</Task>
"#
    )
}

/// `text` as a UTF-16LE file: the byte order mark `FF FE`, then the code units, as `schtasks.exe` expects.
pub fn utf16_with_bom(text: &str) -> Vec<u8> {
    let mut bytes = vec![0xFF, 0xFE];
    for unit in text.encode_utf16() {
        bytes.extend_from_slice(&unit.to_le_bytes());
    }
    bytes
}

/// Whether changing the task from `from` to `to` needs an elevated process, which this one is not unless `elevated`.
fn needs_prompt(from: Option<TaskPlan>, to: Option<TaskPlan>, elevated: bool) -> bool {
    let highest = |plan: Option<TaskPlan>| plan.is_some_and(|plan| plan.highest);
    !elevated && (highest(from) || highest(to))
}

/// The task as one word for the command line: `none`, or `admin`, `sign-in`, or both, or `on-demand` for neither.
pub fn task_arg(plan: Option<TaskPlan>) -> String {
    let Some(plan) = plan else {
        return String::from("none");
    };
    match (plan.highest, plan.at_sign_in) {
        (true, true) => String::from("admin,sign-in"),
        (true, false) => String::from("admin"),
        (false, true) => String::from("sign-in"),
        (false, false) => String::from("on-demand"),
    }
}

/// A command line that names no task `task_arg` writes.
#[derive(Debug, PartialEq, Eq, thiserror::Error)]
#[error("{0} is not a task")]
pub struct UnknownTask(String);

/// The task `task_arg` wrote.
///
/// # Errors
/// `UnknownTask` for any other text.
pub fn parse_task_arg(text: &str) -> Result<Option<TaskPlan>, UnknownTask> {
    let plan = |highest, at_sign_in| Ok(Some(TaskPlan { at_sign_in, highest }));
    match text {
        "none" => Ok(None),
        "admin,sign-in" => plan(true, true),
        "admin" => plan(true, false),
        "sign-in" => plan(false, true),
        "on-demand" => plan(false, false),
        _ => Err(UnknownTask(text.to_owned())),
    }
}

/// What the copy run as administrator is started with: the task to make and whose it is.
fn helper_args(to: Option<TaskPlan>, user_sid: &str) -> Vec<String> {
    vec![
        SET_TASK_ARG.to_owned(),
        task_arg(to),
        USER_ARG.to_owned(),
        user_sid.to_owned(),
    ]
}

fn helper_outcome(exit_code: u32) -> Result<(), SchtasksError> {
    if exit_code == 0 {
        Ok(())
    } else {
        Err(SchtasksError::Helper(exit_code))
    }
}

/// Registers, replaces, removes, and starts the task by running `schtasks.exe`.
#[derive(Debug)]
pub struct SchtasksStartup {
    task_name: String,
    /// The task this one replaces, deleted whenever the task changes; never set in a test, so a test run cannot take
    /// the owner's.
    replaces: Option<String>,
    program: PathBuf,
    user_sid: String,
    work_dir: PathBuf,
    elevated: bool,
}

impl SchtasksStartup {
    /// The task `task_name` that starts `program` for `user_sid`. `work_dir` holds the definition file for the moment
    /// `schtasks.exe` reads it; `elevated` says whether this process may change a task with the highest rights itself.
    pub fn new(task_name: &str, program: PathBuf, user_sid: String, work_dir: PathBuf, elevated: bool) -> Self {
        Self {
            task_name: task_name.to_owned(),
            replaces: None,
            program,
            user_sid,
            work_dir,
            elevated,
        }
    }

    /// Deletes the task `old_name` whenever this task changes, as it would start the app a second time.
    #[must_use]
    pub fn replacing(self, old_name: &str) -> Self {
        Self {
            replaces: Some(old_name.to_owned()),
            ..self
        }
    }

    /// Makes the task `to` in this process, which must be elevated when the old or new task has the highest rights.
    ///
    /// # Errors
    /// `StartupTaskError` when `schtasks.exe` refused or could not run.
    pub fn apply(&self, to: Option<TaskPlan>) -> Result<(), StartupTaskError> {
        let outcome = match to {
            Some(plan) => self.register(plan),
            None => self.remove(),
        };
        if let Some(old_name) = &self.replaces {
            // The old task is usually long gone, and a refusal here changes nothing the user chose.
            Self::schtasks(&["/Delete", "/TN", old_name, "/F"]).ok();
        }
        outcome.map_err(|error| StartupTaskError(Box::new(error)))
    }

    /// Starts the task now, which runs the program with the task's rights.
    ///
    /// # Errors
    /// `StartupTaskError` when there is no such task or `schtasks.exe` could not run.
    pub fn start(&self) -> Result<(), StartupTaskError> {
        Self::checked("/Run", &["/Run", "/TN", &self.task_name]).map_err(|error| StartupTaskError(Box::new(error)))
    }

    fn schtasks(args: &[&str]) -> io::Result<Output> {
        Command::new("schtasks.exe")
            .args(args)
            .creation_flags(CREATE_NO_WINDOW)
            .output()
    }

    fn checked(action: &'static str, args: &[&str]) -> Result<(), SchtasksError> {
        let output = Self::schtasks(args).map_err(SchtasksError::Run)?;
        if output.status.success() {
            return Ok(());
        }
        let text = |bytes: &[u8]| String::from_utf8_lossy(bytes).trim().to_owned();
        Err(SchtasksError::Failed {
            action,
            status: output.status.to_string(),
            output: format!("{} {}", text(&output.stdout), text(&output.stderr))
                .trim()
                .to_owned(),
        })
    }

    fn register(&self, plan: TaskPlan) -> Result<(), SchtasksError> {
        fs::create_dir_all(&self.work_dir).map_err(SchtasksError::WriteDefinition)?;
        let file = self.work_dir.join("startup-task.xml");
        let xml = task_xml(&self.program, &self.user_sid, plan);
        fs::write(&file, utf16_with_bom(&xml)).map_err(SchtasksError::WriteDefinition)?;
        let created = Self::checked(
            "/Create",
            &["/Create", "/TN", &self.task_name, "/XML", &file.to_string_lossy(), "/F"],
        );
        // The definition is only an input; a leftover copy is harmless, so a failed delete is not worth an error.
        fs::remove_file(&file).ok();
        created
    }

    fn remove(&self) -> Result<(), SchtasksError> {
        let deleted = Self::checked("/Delete", &["/Delete", "/TN", &self.task_name, "/F"]);
        removal(deleted, || {
            Self::schtasks(&["/Query", "/TN", &self.task_name]).is_ok_and(|query| query.status.success())
        })
    }

    /// Hands the change to a copy of the program started as administrator, after the system's prompt.
    fn through_administrator(&self, to: Option<TaskPlan>) -> Result<(), SchtasksError> {
        let code = run_as_administrator(&self.program, &helper_args(to, &self.user_sid), HELPER_LIMIT)
            .map_err(SchtasksError::Administrator)?;
        helper_outcome(code)
    }
}

/// Whether removing the task worked. `schtasks.exe` refuses to delete a task that is not there, so a refusal counts
/// only while `still_listed` finds the task; one that could not run at all is always reported.
fn removal(deleted: Result<(), SchtasksError>, still_listed: impl FnOnce() -> bool) -> Result<(), SchtasksError> {
    match deleted {
        Err(SchtasksError::Failed { .. }) if !still_listed() => Ok(()),
        other => other,
    }
}

impl StartupTask for SchtasksStartup {
    fn set(&self, from: Option<TaskPlan>, to: Option<TaskPlan>) -> Result<(), StartupTaskError> {
        if needs_prompt(from, to, self.elevated) {
            return self
                .through_administrator(to)
                .map_err(|error| StartupTaskError(Box::new(error)));
        }
        self.apply(to)
    }
}

#[cfg(test)]
mod tests;
