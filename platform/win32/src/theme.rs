//! Whether Windows shows apps dark, as Settings → Personalization → Colors → "Choose your app mode" says.

use crate::Win32Error;
use crate::registry::read_user_u32;

const PERSONALIZE: &str = r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize";

/// Whether the user chose dark apps; a Windows without the choice, or one that cannot say, counts as light.
pub fn apps_use_dark_theme() -> bool {
    dark_from(read_user_u32(PERSONALIZE, "AppsUseLightTheme"))
}

fn dark_from(apps_use_light: Result<u32, Win32Error>) -> bool {
    apps_use_light.is_ok_and(|light| light == 0)
}

#[cfg(test)]
mod tests;
