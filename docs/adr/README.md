# Architecture decisions

One file per decision, numbered, never edited after acceptance (supersede it with a new record instead).

| # | Title | Status |
| --- | --- | --- |
| [0001](0001-foundations.md) | Foundations | accepted; decision 2 in part superseded by 0025 |
| [0002](0002-gates-proven-by-fixtures.md) | Gates, proven by fixtures | accepted; decisions 1 and 4 in part superseded by 0025 |
| [0003](0003-git-hooks.md) | Git hooks | accepted; decisions 2 and 4 superseded by 0025 |
| [0004](0004-lint-policy.md) | Lint policy: deny everything, suppress one item with a reason | accepted |
| [0005](0005-agent-guard.md) | Agent guard | accepted; decision 4 superseded by 0025 |
| [0006](0006-the-domain-is-no-std.md) | The domain is no_std | accepted |
| [0007](0007-ports-use-cases-and-aggregates.md) | Ports, use cases, and aggregates | superseded in part by 0014 |
| [0008](0008-supply-chain.md) | Supply chain | accepted; decisions 1 and 3 in part superseded by 0025 |
| [0009](0009-supervised-tasks-clock-and-http.md) | Supervised tasks, the clock port, and the HTTP server | superseded in part by 0017 |
| [0010](0010-the-service-generator-copies-the-witness.md) | The service generator copies the witness | superseded by 0017 |
| [0011](0011-errors-are-values-owned-by-the-layer-that-raises-them.md) | Errors are values owned by the layer that raises them | accepted |
| [0012](0012-unsafe-only-in-platform-win32.md) | Unsafe code lives only in platform-win32 | accepted |
| [0013](0013-the-windows-crate.md) | The windows crate | accepted |
| [0014](0014-sync-ports-and-scoped-threads.md) | Sync ports and scoped threads | accepted |
| [0015](0015-ci-runs-on-windows.md) | CI runs on Windows | accepted |
| [0016](0016-overlay-presentation.md) | Overlay presentation | accepted |
| [0017](0017-remove-the-backend-template-parts.md) | Remove the backend template parts | accepted |
| [0018](0018-the-settings-file.md) | The settings file | accepted |
| [0019](0019-extra-readings.md) | Extra readings come only from calls already made | accepted |
| [0020](0020-start-with-windows.md) | Start with Windows through a scheduled task | accepted; amended by 0023 |
| [0021](0021-the-log-file.md) | The log file | accepted |
| [0022](0022-a-lean-runtime.md) | A lean runtime | accepted |
| [0023](0023-microsoft-store.md) | Releases through the Microsoft Store, with administrator by choice | accepted |
| [0024](0024-a-dark-settings-window.md) | A dark settings window | accepted |
| [0025](0025-the-gates-come-from-rust-base-by-version.md) | The gates come from rust-base by version | accepted |

Needs an ADR first: a new external dependency, a hosted service, the toolchain pin or a pinned tool moving, a change to a published contract, or a gate added, loosened, or removed.
