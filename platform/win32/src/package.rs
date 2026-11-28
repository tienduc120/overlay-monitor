//! Whether this process runs from its Microsoft Store package, and where a package's execution alias lives.

use std::path::{Path, PathBuf};

use windows::Win32::Foundation::{APPMODEL_ERROR_NO_PACKAGE, WIN32_ERROR};
use windows::Win32::Storage::Packaging::Appx::GetCurrentPackageFullName;

/// Whether the process was started from an MSIX package, which decides how anything else must name it to start it.
#[must_use]
pub fn is_packaged() -> bool {
    let mut length = 0_u32;
    // SAFETY: `length` is a local the call fills, and no buffer means the call only reports the length it needs.
    let answer = unsafe { GetCurrentPackageFullName(&raw mut length, None) };
    packaged_from(answer)
}

/// What asking for the package's name with no room for it says: a process without a package is told so, and one with
/// a package is told the name needs room.
fn packaged_from(answer: WIN32_ERROR) -> bool {
    answer != APPMODEL_ERROR_NO_PACKAGE
}

/// The execution alias `alias` in the user's local application data folder `local_app_data`. Windows keeps every alias
/// a package declares there; it outlives updates and starts the program inside its package.
#[must_use]
pub fn execution_alias(local_app_data: &Path, alias: &str) -> PathBuf {
    local_app_data.join("Microsoft").join("WindowsApps").join(alias)
}

#[cfg(test)]
mod tests;
