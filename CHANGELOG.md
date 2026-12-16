# RunOnce v0.3.0

**Write a task once. Let RunOnce repeat it.** This first public release includes the 0.2 discovery work and 0.3 MCP integration.

- Find pinned presets by purpose in Chinese or English with `smp search`. Inspect concise run receipts with `--brief`.
- Connect an agent with the included RunOnce Skill or ten stdio MCP tools. A read-only profile omits start and stop.
- Run trusted Rust scripts and ordered flows. Check prerequisites, repeat, stop after a round or cancel, inspect source-level evidence and verify artifacts.
- Install the Windows x64 MSI and open RunOnce from the Start menu. The included example runs without Rust.

**Windows x64 only.** The installer is unsigned. Verify its SHA-256 against the attached checksum. Close existing clients and shut down the idle service before upgrading. The `smp` commands and data location are retained. Uninstall leaves data in place. Scripts have your account's permissions.

[中文说明](https://github.com/qiushuibaicheng/RunOnce/blob/v0.3.0/README.zh-CN.md) · [MCP setup](https://github.com/qiushuibaicheng/RunOnce/blob/v0.3.0/README.md)
