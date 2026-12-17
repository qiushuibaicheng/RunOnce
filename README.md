# RunOnce

**An agent writes a task once. RunOnce executes it again on demand.**

[简体中文](./README.zh-CN.md) · [Windows x64 installer](https://github.com/qiushuibaicheng/RunOnce/releases/latest) · [Agent Skill](./skills/runonce/SKILL.md) · [Release notes](./CHANGELOG.md)

RunOnce turns existing command lines, optional Rust SDK programs and flows into versioned local tasks. Agents can discover a saved preset, check it, start it and verify the result. Users can see who started a run, what step is running and how to stop the loop. The local service keeps working when the agent disconnects.

## Bring an existing script

Build the minimal portable package with `python tools/package.py --cli-only`. It includes `smp`, `smpd`, the Skill and an example. No desktop or MCP binary is needed. For a development build, use `cargo build --locked --bin smp --bin smpd`.

Download the [Windows x64 CLI ZIP](https://github.com/qiushuibaicheng/RunOnce/releases/download/v0.10.0/RunOnce-0.10.0-x86_64-pc-windows-msvc-cli.zip) and extract the entire folder. Keep `smp.exe` and `smpd.exe` together. Put the folder on PATH for this shell or use the absolute path. From a project with an existing Python script, run

```sh
smp doctor --json
smp add report --alias "monthly report" --expected 0 -- python report.py
smp check report@1 --count 1 --json
smp run report@1 --brief
```

Registration stores a launch configuration. No project conversion, compiler or SDK is required. Specify the actual interpreter and working directory when needed. `smp scan .` previews a directory, `--apply` registers the batch. Add an interpreter mapping with `--runtime lua=lua`.

- Use `smp add by-region -- python report.py --region '{{region}}'` for a string parameter. Pass a JSON object via `--input file.json` to check or start. Use `--json-output` to parse a bounded JSON stdout result.
- A revision records configuration. The next manual start reads the current file. Add `--pin` to require matching executable and entry hashes. Use `--entry` for complex interpreter flags. Review external writes independently of exit status.
- Use `smp schedule hourly report --every-ms 3600000`, `smp schedules` and `smp unschedule hourly` to manage recurring tasks. Also available are Unix millisecond deadlines (`--at`) and single-file watches (`--watch`). The service must be running.
- Flows accept a `when` equality condition and named `parallel` groups with a barrier. See [the operator guide](./使用说明.md) for examples, command recipe migration, rollback, diagnostics and reviewed retries.

## Try the included task


Install the unsigned Windows x64 MSI after checking its SHA-256. Open **RunOnce** from Start. Click **启动本地服务** → **快捷任务** → **加载日报示例** → **按设定运行**. The Chinese desktop UI shows two steps. The first archives a sample report and the second verifies its digest before writing a backup. Repeating unchanged input reuses the files. The sample needs no Rust installation.

Use PowerShell in the install directory. The installer does not change PATH.

```powershell
Set-Location "$env:LOCALAPPDATA\Programs\RunOnce"
.\smp.exe example
.\smp.exe search daily-report
.\smp.exe check preset:daily-report@1 --count 1
.\smp.exe run preset:daily-report@1 --brief
```

For a loop, use `smp start preset:daily-report@1 --forever --delay-ms 10000`. Keep the run ID. In the desktop select it and press **F8** to stop after the round, or **Shift+F8** to cancel now. From the terminal use `smp active` and `smp stop <runId>`. Inspect `smp diagnose <runId>` before retrying a failed operation. Stopping cannot undo writes.

## Connect an agent with the CLI

For a client without automatic Skill discovery, ask it to read `smp skill show` first. The embedded guide and the optional `smp skill show author` and `smp skill show mcp` pages work offline without installation.

Run `smp skill install` in the project or use `smp skill install --target codex` for the user. Check with `smp skill status` using the same target. Open a new session in a compatible host. The [Skill](./skills/runonce/SKILL.md) guides discovery, checks, execution, evidence and stop decisions. No MCP configuration is required.

The CLI wakes the sibling `smpd` when needed, including on reads. This resumes existing schedules and uses the launcher's environment. Inspect passively with `smp --no-start doctor --json`. Use a private `SMP_HOME`. `smp run` waits for one round even on a looping preset. For deliberate loops use `smp start report@1 --forever --delay-ms 60000`, `smp active --brief` and `smp stop ID`. The desktop remains an optional monitor.

## Optional MCP transport

Register a stdio server in your MCP client. Replace the sample path with the absolute path under your Windows account. Use `--read-only` to exclude start and stop. Without `--start-service`, start `smpd` separately.

```json
{
  "mcpServers": {
    "runonce": {
      "command": "C:\\Users\\YOUR_NAME\\AppData\\Local\\Programs\\RunOnce\\runonce-mcp.exe",
      "args": ["--start-service", "--actor", "my-agent"]
    }
  }
}
```

Try asking the agent to find the daily-report preset, run it once and verify both files. The [RunOnce Skill](./skills/runonce/SKILL.md) provides reusable operating instructions. Copy the whole `skills/runonce` directory into your agent's skills directory if supported.

| Tools | Purpose |
| --- | --- |
| `search`, `describe`, `check` | Find a pinned task and review inputs, effective repeat settings and blockers |
| `start`, `active`, `status`, `stop` | Submit with a unique retry key, observe progress and control loops |
| `history`, `diagnose`, `artifacts`, `artifact` | Locate failed operations and verify current file digests |

The default tool set manages runs. Limit starts and stops with repeatable `--allow-target report@1`. For trusted hosts with full command execution authority, `--manage` adds registration, presets, restoration, rollback and scheduling. Never grant this flag to an untrusted host.

A preset can include loop settings. Send `"repeat":{"mode":"count","count":1,"delayMs":0}` for a single run. Retry a lost start response with the **same** key and arguments. Use a new key for a new intent.

## Author and operate

Install Rust and native build tools only for Rust SDK projects. `smp init` scaffolds the SDK and manifest. Use `smp try` with safe inputs, `smp publish --from-run <id>` to promote a successful snapshot and `smp save` to name a reusable preset. See the [Chinese operator guide](./使用说明.md) and [build instructions](./CONTRIBUTING.md).

Only run trusted code. Scripts have your OS account's permissions. Read [Security](./SECURITY.md). Existing SMP users keep the same CLI, service and `SMP_HOME`. Stop active work and shut down the old service before upgrading. Uninstall leaves local data intact.

This release targets Windows x64. Linux and macOS source builds are experimental. RunOnce is [MIT licensed](./LICENSE). Binary distributions include third-party notices for the Rust dependencies, GPUI Kit and icons.
