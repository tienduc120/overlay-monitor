# Privacy policy

This policy covers FPS & Temp Overlay, the Windows app in this repository, whether it is installed from the Microsoft Store or from the zip on the Releases page.

## What the app reads

- **When the app in front draws a frame.** To count FPS it listens to the DirectX kernel's present events (Event Tracing for Windows) and counts those of the process whose window is in front. It reads nothing a window shows and never touches the game.
- **The hardware's sensors**: CPU, GPU, and memory load and temperature, through Windows and, when you have installed it, the PawnIO driver. It also reads the CPU model, the GPU names, and the installed memory type to label the readings.

## What the app keeps

Its settings, in `%APPDATA%\OverlayMonitor\settings.toml`, and a log of what it did and which hardware it found, in `%LOCALAPPDATA%\OverlayMonitor\logs`, both on your PC. The log names no other app and holds no personal data beyond your hardware and Windows version. With the Store app, Windows keeps both in the app's own folder and deletes them when you uninstall it, unless those folders were already there from the zip: then the two share them, and they stay until you delete them.

When **Start with Windows** or **Run as administrator** is on, the app registers a task named `FPS & Temp Overlay` in Task Scheduler, which starts it.

## What the app sends

Nothing. The app has no network code, no telemetry, no ads, and no accounts. **Copy diagnostics** puts a report of your hardware and the readings on your clipboard only when you choose it, and you decide where to paste it. The **Install…** button opens the PawnIO website in your browser only when you click it.

## Changes and contact

Changes to this policy are made in this file, in the project's public repository, and its history shows each one. For questions, open an issue at <https://github.com/tienduc120/overlay-monitor/issues>.
