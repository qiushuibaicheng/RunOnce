# RunOnce · Agent 编写一次，平台重复执行

[English](./README.md) · [下载 Windows x64 安装包](https://github.com/qiushuibaicheng/RunOnce/releases/latest) · [操作指南](./使用说明.md)

把一次成功的操作保存为可重复执行的本地任务。Agent 可以编写脚本、试跑和查询证据。用户随时能在窗口或终端中看到哪一轮正在做什么，并停止它。

## 直接使用手头的脚本

精简便携版用 `python tools/package.py --cli-only` 打包，包含 `smp`、`smpd`、Skill 和示例。开发时可直接执行 `cargo build --locked --bin smp --bin smpd`。桌面端和 MCP 都是可选入口。

也可以直接下载 [Windows x64 精简便携版](https://github.com/qiushuibaicheng/RunOnce/releases/download/v0.10.0/RunOnce-0.10.0-x86_64-pc-windows-msvc-cli.zip)。完整解压，保留同目录的 `smp.exe` 和 `smpd.exe`。平台只记录启动方法，脚本留在原处。在脚本目录中用 PowerShell 执行以下命令。便携版把第一行换成实际路径。

```powershell
$smp = "$env:LOCALAPPDATA\Programs\RunOnce\smp.exe"
& $smp doctor --json
& $smp add report --alias '销售报表' --expected 0 -- python report.py
& $smp check report@1 --count 1 --json
& $smp run report@1 --brief
```

脚本依赖沿用本机环境。`smp scan` 支持目录预览与批量登记。用 `smp schedules` 查看定时和文件变化触发器。完整的条件与并行编排、权限、版本和迁移操作见[使用说明](./使用说明.md)。

## 第一次使用


安装 MSI 后，从开始菜单打开 RunOnce。程序安装在 `%LOCALAPPDATA%\Programs\RunOnce`，不改 PATH。安装包尚未签名，请核对 Release 中的 SHA-256。内置示例无需 Rust 环境。首次使用按以下步骤体验。

1. 点击「启动本地服务」，进入「快捷任务」，选择「加载日报示例」。
2. 点击「按设定运行」。`archive` 保存一份日报，`backup` 用首次读取的摘要校验备份。回到「快捷任务」再执行一次，内容相同会复用已有文件。
3. 选择「每 10 秒循环」。关闭窗口再打开，任务仍保留原来的编号和进度。
4. 选中任务，点「停止循环」或按 F8。执行中选择「本轮后停止」会完成剩余步骤。需要中止当前轮时点「立即取消」或按 Shift + F8。已产生的写入会保留。
5. 「查看诊断」能看到已确认的写入、待核对的操作和产物数量。点复制图标可把诊断交给 Agent。

**只运行自己信任的脚本和任务包。** 脚本具有当前用户权限。编译 Rust SDK 脚本或从源码跨平台重建需要 Rust 和目标平台的编译环境。

## 让 Agent 接手

最短的接入方式是告诉 Agent “先用 `smp skill show` 读取说明，再按我的要求操作”。这条命令直接输出内置 Skill，不写入文件，也不会启动服务。编写任务和使用可选 MCP 时，可分别读取 `smp skill show author` 与 `smp skill show mcp`。

在项目根目录执行 `& $smp skill install`，再用 `& $smp skill status` 核对。打开新会话，告诉 Agent 可执行文件路径。支持项目技能的客户端可按 [RunOnce Skill](./skills/runonce/SKILL.md) 接手。只提供 MCP 的宿主另见[可选配置](./使用说明.md)。以下需求可用于验收。

> 用 RunOnce 搜索已有的日报归档快捷任务，先检查后运行一次，报告运行编号、步骤结果和两份文件的实际校验状态。如有失败，请根据证据判断写入是否已经发生，先不要重试。

在 Windows PowerShell 的安装目录中使用 `.\smp.exe`。CLI 支持一次输出一行 JSON。首次访问会唤起服务并恢复已有调度。只探测时加 `--no-start`。`run` 等待一轮结束，循环请显式使用 `start`。

```powershell
.\smp.exe example
.\smp.exe check preset:daily-report@1 --count 1
.\smp.exe --actor agent run preset:daily-report@1 --brief
.\smp.exe storage
```

Linux 与 macOS 在二进制目录中使用 `./smp`。macOS 桌面包的可执行文件位于 `RunOnce.app/Contents/MacOS`。关闭窗口仅退出客户端。需要结束服务时，先查 `smp active`，没有运行后执行 `smp shutdown`。

## 更多说明

- [产品验证报告](https://github.com/qiushuibaicheng/RunOnce/blob/v0.10.0/benchmarks/README.md) 汇总真实客户端会话、脚本案例、Token 对照、失败与复测。

- [使用说明](./使用说明.md) 包含脚本编写、预检、编排、迁移、凭据、数据保留和故障定位。
- 本次仅发布 Windows x64 安装包。升级前先停任务，执行 `smp shutdown`，再关闭旧客户端。保留原有 `smp` 数据目录，卸载不清理任务数据。
- 从源码构建可使用 `cargo build --workspace --locked` 和 `cargo build --manifest-path desktop/Cargo.toml --locked`。开发环境中先启动 `target/debug/smpd`，再运行 `desktop/target/debug/smp-desktop`。独立桌面工作区不会把 GPUI 引入服务。
- 本机发布用 `python tools/package.py`，仅构建无图形版可加 `--headless`。需要 Python 3.10+、Rust 2024 edition 工具链和目标平台原生依赖。脚本构建发行包后会自动解压，用不含 Cargo 的 PATH 运行示例并比对归档文件。通过后才写入 `dist/`。

本项目使用 [MIT 许可证](./LICENSE)。请先阅读[信任边界](./SECURITY.md)。
