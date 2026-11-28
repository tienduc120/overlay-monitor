//! Whether the process runs with administrator rights, and starting a program with them after the system's prompt.

use std::mem::size_of;
use std::path::Path;
use std::time::Duration;

use windows::Win32::Foundation::{CloseHandle, ERROR_CANCELLED, HANDLE, WAIT_OBJECT_0, WAIT_TIMEOUT};
use windows::Win32::Security::{GetTokenInformation, TOKEN_ELEVATION, TOKEN_QUERY, TokenElevation};
use windows::Win32::System::Threading::{GetCurrentProcess, GetExitCodeProcess, OpenProcessToken, WaitForSingleObject};
use windows::Win32::UI::Shell::{SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW, ShellExecuteExW};
use windows::Win32::UI::WindowsAndMessaging::SW_HIDE;
use windows::core::{HSTRING, PCWSTR, w};

use crate::Win32Error;

/// Why a program could not be run as administrator to its end.
#[derive(Debug, thiserror::Error)]
pub enum RunAsError {
    /// The user refused the administrator prompt.
    #[error("the administrator prompt was refused")]
    Cancelled,
    #[error("the program could not be started as administrator")]
    Start(#[source] Win32Error),
    #[error("the program did not finish within {0:?}")]
    TimedOut(Duration),
    #[error("the program's end could not be awaited")]
    Wait(#[source] Win32Error),
}

/// Whether this process runs with administrator rights.
///
/// # Errors
/// The process token could not be opened or read.
pub fn is_elevated() -> Result<bool, Win32Error> {
    let mut token = HANDLE::default();
    // SAFETY: the pseudo handle of the current process needs no closing, and `token` is a valid out pointer.
    unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &raw mut token) }?;
    let token = OwnedHandle(token);
    let mut elevation = TOKEN_ELEVATION::default();
    let mut returned = 0_u32;
    let size = u32::try_from(size_of::<TOKEN_ELEVATION>()).unwrap_or(0);
    // SAFETY: the token is open for querying, and `elevation` is a local of exactly `size` bytes, the structure this
    // information class fills.
    unsafe {
        GetTokenInformation(
            token.0,
            TokenElevation,
            Some((&raw mut elevation).cast()),
            size,
            &raw mut returned,
        )
    }?;
    Ok(elevation.TokenIsElevated != 0)
}

/// Starts `program` with `args` as administrator after the system's prompt, waits up to `limit` for it to end, and
/// answers its exit code.
///
/// # Errors
/// The prompt was refused, the program could not start, or it did not end in time.
pub fn run_as_administrator(program: &Path, args: &[String], limit: Duration) -> Result<u32, RunAsError> {
    let file = HSTRING::from(program.as_os_str());
    let parameters = HSTRING::from(command_line(args));
    let mut info = SHELLEXECUTEINFOW {
        cbSize: u32::try_from(size_of::<SHELLEXECUTEINFOW>()).unwrap_or(0),
        fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC,
        lpVerb: w!("runas"),
        lpFile: PCWSTR(file.as_ptr()),
        lpParameters: PCWSTR(parameters.as_ptr()),
        nShow: SW_HIDE.0,
        ..Default::default()
    };
    // SAFETY: `info` is fully set for this call, and the strings it points to outlive it.
    unsafe { ShellExecuteExW(&raw mut info) }.map_err(run_as_error)?;
    let process = OwnedHandle(info.hProcess);
    let millis = u32::try_from(limit.as_millis()).unwrap_or(u32::MAX);
    // SAFETY: the handle came from the launch above and stays open until `process` drops.
    let waited = unsafe { WaitForSingleObject(process.0, millis) };
    if waited == WAIT_TIMEOUT {
        return Err(RunAsError::TimedOut(limit));
    }
    if waited != WAIT_OBJECT_0 {
        return Err(RunAsError::Wait(Win32Error::from_thread()));
    }
    let mut code = 0_u32;
    // SAFETY: the process has ended, its handle is open, and `code` is a local the call fills.
    unsafe { GetExitCodeProcess(process.0, &raw mut code) }.map_err(RunAsError::Wait)?;
    Ok(code)
}

/// The failure of the launch call, with a refused prompt told apart.
fn run_as_error(error: Win32Error) -> RunAsError {
    if error.code() == ERROR_CANCELLED.to_hresult() {
        RunAsError::Cancelled
    } else {
        RunAsError::Start(error)
    }
}

/// `args` as one command line, each quoted as the program receiving it reads it back.
fn command_line(args: &[String]) -> String {
    args.iter().map(|arg| quote(arg)).collect::<Vec<_>>().join(" ")
}

fn quote(arg: &str) -> String {
    if !arg.is_empty() && !arg.contains([' ', '\t', '"']) {
        return arg.to_owned();
    }
    let mut quoted = String::from('"');
    let mut backslashes = 0_usize;
    for character in arg.chars() {
        match character {
            '\\' => backslashes += 1,
            '"' => {
                // Backslashes before a quote are doubled, and the quote itself is escaped.
                quoted.extend(std::iter::repeat_n('\\', backslashes * 2 + 1));
                quoted.push('"');
                backslashes = 0;
            }
            other => {
                quoted.extend(std::iter::repeat_n('\\', backslashes));
                quoted.push(other);
                backslashes = 0;
            }
        }
    }
    // Backslashes before the closing quote are doubled so they do not escape it.
    quoted.extend(std::iter::repeat_n('\\', backslashes * 2));
    quoted.push('"');
    quoted
}

/// A handle closed on drop.
struct OwnedHandle(HANDLE);

impl Drop for OwnedHandle {
    fn drop(&mut self) {
        if self.0.is_invalid() {
            return;
        }
        // SAFETY: the handle was opened for this value and is closed once, here.
        unsafe { CloseHandle(self.0) }.ok();
    }
}

#[cfg(test)]
mod tests;
