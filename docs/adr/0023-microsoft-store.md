# 0023 - Releases through the Microsoft Store, with administrator by choice

- **Status**: accepted; amends 0020
- **Date**: 2026-11-28

## Context

The release exe is not code-signed, so SmartScreen warns about the download and Smart App Control blocks it outright. An individual developer outside the US and Canada cannot get Azure Artifact Signing, and a purchased certificate costs money every year. The Microsoft Store registers individual developers for free and signs the MSIX package it delivers, which SmartScreen and Smart App Control both trust.

A Store package may run as administrator only when it declares the restricted capability `allowElevation`, which Microsoft says is "subject to approval under strict criteria" and advises against for apps that need elevation to work at all. FPS (the kernel's frame events) and the CPU and memory temperatures (PawnIO) need administrator; the loads, the memory use, and every GPU reading do not.

A packaged app also runs differently: its writes under `%APPDATA%` and `HKCU` go to a private per-package copy, and the folder it is installed in changes with every update, so nothing outside the package can name the exe by its path.

## Decision

1. **The app is published in the Store as "FPS & Temp Overlay"**, an MSIX package from the maintainer's individual Partner Center account. The manifest carries the identity Partner Center assigned (`TienDuc.FPSTempOverlay`), and the package version is the workspace version with a fourth part of 0, as the Store requires.
2. **The Store build starts as the user.** It is built without the `elevated` feature, so its manifest says `asInvoker` and no prompt appears. A **Run as administrator** setting, off by default, adds FPS and the CPU and memory temperatures. The zip keeps the `elevated` build, which asks for administrator at every start; its setting shows ticked and cannot be changed.
3. **One Task Scheduler task, `FPS & Temp Overlay`, carries both start-up choices.** Without administrator and without start with Windows there is no task. Start with Windows alone is a task at sign-in with the user's normal rights. Run as administrator is a task with the highest privileges, started on demand, and also at sign-in when start with Windows is on. In the zip the task exists only for start with Windows, as before.
4. **Turning administrator on asks once.** Changing a task with the highest privileges needs an elevated process, so an unelevated copy starts itself through `runas` with the task it wants (one UAC prompt), and that copy only registers the task and exits. Then the app closes and starts the task, which runs it elevated with no prompt.
5. **Every later start goes through the task.** An unelevated copy whose settings ask for administrator starts the task and exits; the task passes `--from-task`, so a copy it started never hands off again, even when the account cannot be elevated. When the task does not start, the copy runs on unelevated and logs why.
6. **The program the task and `runas` start is the app execution alias** `%LOCALAPPDATA%\Microsoft\WindowsApps\overlay-monitor.exe` when the app runs from its package (`GetCurrentPackageFullName`), which survives updates; outside a package it is the exe's own path.
7. **The task named `Overlay Monitor`**, which the zip registered before the app was renamed, is deleted whenever the task is changed, so an old copy is never started at sign-in.
8. **The release workflow builds both**: the zip from the `elevated` build, published as a release asset, and the package from the other build with the PawnIO modules beside the exe, kept as a workflow artifact for the maintainer to upload. Nothing is signed in CI; an unsigned package installs nowhere but through the Store.
9. **The privacy policy the Store asks for is `PRIVACY.md`**: nothing leaves the PC.

## Consequences

- Positive: free, trusted by SmartScreen and Smart App Control, updated by the Store, and installable with `winget install --source msstore`. The Store version shows the GPU, the loads, and the memory use with no prompt at all, and with the setting on it never prompts after the first time.
- Negative: certification may refuse `allowElevation`; the Store version then ships without the setting, and FPS and the CPU and memory temperatures stay a zip feature. The packaged paths (the alias, the task through the alias, the elevated helper) run only in an installed package, so the tests cover which path is chosen and the maintainer checks the rest by registering the package by hand. Uninstalling the Store app leaves the task behind, pointing at an alias that is gone, so it fails silently at sign-in until the user deletes it. On an account that cannot be elevated the task runs the app unelevated.
- Neutral: Partner Center (the identity, the listing, certification) is outside this repository, and no tool here checks it.

## Alternatives considered

- **Always administrator in the Store too**: one model for both builds, but the packaging guide says such apps "won't be accepted", and every start from the Start menu would prompt.
- **A prompt at every start**, as HWiNFO and RTSS do: less code, but the user chose one prompt at turn-on.
- **A packaged Windows service doing the privileged reads**: no prompt ever, but a SYSTEM service reachable from the user's session is a larger attack surface, needs its own restricted capability, and splits the app in two.
- **The Store's MSI/EXE route**: accepts an app that needs administrator, but the installer must be signed with a purchased certificate.
