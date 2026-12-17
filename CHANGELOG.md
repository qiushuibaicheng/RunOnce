# RunOnce v0.10.0 (2026-12-17)

- CLI first. Start the local service on demand. Use `--no-start` to prevent waking scheduled work. Check compatibility with `doctor`.
- `describe` exposes the pinned interface. `run` waits for one round even on looping presets.
- Filter the latest runs with `history` via CLI or MCP. Keep write evidence when trimming large diagnostic logs.
- Install and verify the bundled Skill offline with `skill install` and `skill status`. MCP and desktop remain optional.
- Use `smp skill show` to read the guide without installing any files. The Windows CLI ZIP includes the CLI and service without the MCP server or desktop.
- Review the [validation report](https://github.com/qiushuibaicheng/RunOnce/blob/v0.10.0/benchmarks/README.md) for task outcomes, token measurements and limitations.

# RunOnce v0.9.0

Use an existing non-interactive command from your own project directory. Drag scripts into the desktop or register a command with `smp add`. The Rust SDK remains available for deeper instrumentation.

- **0.4** added process execution, original file references, bounded logs, cancellation and entry-change detection.
- **0.5** added directory previews and atomic registration, argument placeholders, schemas, environment overrides and interpreter selection.
- **0.6** added aliases and opt-in MCP registration and management.
- **0.7** added persistent single deadlines, intervals and file watches, conditional steps and parallel groups.
- **0.8** added restricted MCP execution, pinned file checks, task disabling, configuration rollback and reviewed retries.
- **0.9** added portable command recipes, custom interpreter mappings and cross-target checks.

Upgrade by stopping active work and shutting down the old service before installing. Windows x64 MSI builds are unsigned. Reuse your existing data directory. Linux and macOS builds remain experimental.

## Previous versions

### RunOnce v0.3.0

**Write a task once. Let RunOnce repeat it.** This first public release includes the 0.2 discovery work and 0.3 MCP integration.

- Find pinned presets by purpose in Chinese or English with `smp search`. Inspect concise run receipts with `--brief`.
- Connect an agent with the included RunOnce Skill or ten stdio MCP tools. A read-only profile omits start and stop.
- Run trusted Rust scripts and ordered flows. Check prerequisites, repeat, stop after a round or cancel, inspect source-level evidence and verify artifacts.
- Install the Windows x64 MSI and open RunOnce from the Start menu. The included example runs without Rust.

**Windows x64 only.** The installer is unsigned. Verify its SHA-256 against the attached checksum. Close existing clients and shut down the idle service before upgrading. The `smp` commands and data location are retained. Uninstall leaves data in place. Scripts have your account's permissions.

[中文说明](https://github.com/qiushuibaicheng/RunOnce/blob/v0.3.0/README.zh-CN.md) · [MCP setup](https://github.com/qiushuibaicheng/RunOnce/blob/v0.3.0/README.md)
