# 0025 - The gates come from rust-base by version

- **Status**: accepted
- **Date**: 2027-01-02

## Context

This repository owned a copy of rust-base's gates, agent guard, and fixtures, with their tests. A fix there did not arrive here, and every check ran the copy's tests again. rust-base now offers them as the crate `gates`, which needs Rust 1.101 (its ADR-0016).

## Decision

1. **`xtask` runs `gates::Command`** from `gates = { git = "https://github.com/tienduc120/rust-base", tag = "v0.1.0" }`. `Cargo.lock` pins the commit. `deny.toml` allows this one git source, which replaces "no git sources" in ADR-0008.
2. **The differences are settings in `architecture.toml`.** `unsafe_crate` names `platform-win32` (ADR-0012), and the shared rule takes over the id `unsafe-scope` from `source-unsafe-scope`. `[skip_fixtures]` leaves out the server rule, the async rules (ADR-0014), and `unused-result-ok`: about 50 Windows calls ignore a failure, most of them cleanup, and not all of them say why yet.
3. **What is only ours stays here.** The ban on detached threads keeps its fixture in `fixtures/violations/spawn`, and the commands `modules` and `msix` stay in `xtask`.
4. **`cargo xtask verify` is now every gate**, and `--quick` only format, the layer, manifest, and source rules, and spelling. The pre-commit hook runs `--quick`; the pre-push hook and CI run `verify`. This replaces the `--full` option of ADR-0002 and ADR-0003.
5. **Rust 1.101.0, and the tools `gates` pins**: cargo-nextest 0.9.155, cargo-deny 0.22.3, cargo-shear 1.14.1, typos 1.54.0, and zizmor 1.34.0 in CI, with every other library at its newest compatible version in `Cargo.lock`. This moves the pin of ADR-0001.
6. **The rules from published guides that the copy here did not have now apply**: domain values keep their fields private, error messages start lowercase, log values are fields, every public type implements `Debug`, and nothing is leaked or caught on purpose. The release build also keeps its overflow checks, so an overflow stops the program instead of producing a wrong value.
7. **The agent guard asks in the permission prompt** before a protected file changes, instead of refusing until the session is restarted. This replaces decision 4 of ADR-0005.

## Consequences

- Positive: a rule is fixed or added in one place, and a newer tag brings it here. The shared fixtures still run against this repository's own configuration, so a loosened rule fails by name.
- Negative: a change to a shared rule starts in rust-base. Lints and tests now run before a push and no longer before each commit. The release build does a little more work for its overflow checks.
- Neutral: new major versions are left for changes of their own: windows 0.101 and jiff 1.

## Alternatives considered

- **Keep the copy**: no dependency on another repository, and the same fix made by hand in each app.
- **Follow rust-base's `main` instead of a tag**: a new rule would arrive unannounced with the next lock update.
