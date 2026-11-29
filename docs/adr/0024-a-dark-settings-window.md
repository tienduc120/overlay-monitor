# 0024 - A dark settings window

- **Status**: accepted
- **Date**: 2026-11-29

## Context

The settings window is a classic Win32 dialog. Windows documents a dark title bar (`DWMWA_USE_IMMERSIVE_DARK_MODE`) and lets a dialog colour its background, text, and fields through the `WM_CTLCOLOR…` messages, but it documents no dark drawing for the controls themselves. Its own dark windows use visual-style classes chosen by name with `SetWindowTheme`: `DarkMode_Explorer` for buttons, arrows, and tips, `DarkMode_CFD` for edits and drop-down lists, and, only in recent Windows 11, `DarkMode_DarkTheme` for check boxes and group boxes. Without that last one, a check box or group box keeps dark text on the dark background. The hotkey field takes neither a theme nor the colour messages. Dark menus would need `SetPreferredAppMode`, an export of `uxtheme.dll` with no name, only an ordinal.

## Decision

1. **A moon button at the top right switches the settings window between light and dark.** Until it is used the window follows Windows' app mode (`AppsUseLightTheme` under `HKCU`); once used, the choice is saved as `settings_theme` (ADR-0018) and kept whether the window then ends with OK or Cancel.
2. **Dark drawing uses the documented calls and the named classes, and only where it is readable.** Before offering dark, the app asks the `DarkMode_DarkTheme` check-box theme for its text colour; a missing theme or dark text means no dark window, and the button is greyed with the reason. The hotkey field is painted as usual and then turned to light text on the field colour.
3. **The menus stay as Windows draws them.** An ordinal can change meaning in any Windows update; the menus are brief and the settings window is where time is spent.

## Consequences

- A Windows update that drops or renames a class falls back to Windows' usual drawing for that control, and the readability check keeps the window light where check boxes would not read.
- Windows 10 and early Windows 11 get a light settings window and a greyed moon button.
- The right-click and tray menus stay light in dark mode.
