# RunOnce 0.10.0 产品价值验证

2026-12-17，Windows x64，本地候选版。可查看[逐项数据](RESULTS.md)、[保留的原始指标](results/)和[运行方法](#复现)。

## 结论

**适合交接给另一个会话、需要中途停止或事后查证的工作。** 如果只有一个短脚本、入口已知、没有审计需求，直接运行通常更省。本轮没有证据支持“所有任务都能省 Token”或“RunOnce 比现成批处理更快”。

所有任务实际执行在临时目录中，覆盖 Python、Node.js、PowerShell、Java、XLSX、CSV、SQLite、压缩包和真实子进程。数据由测试生成。没有接入生产收银、外部支付或客户数据，独立会话使用同一个模型，结论不外推到其他模型或系统。

共收集 **29 次独立业务会话**，其中 28 次通过自动检查，一次因宿主审批拒绝而未执行。另有一次通过了自动检查，但人工复核发现缺少平台运行证据，已另记复测。最终版 **57 项本机检查**全部符合预期，包括 9 次明确失败、1 次取消和 1 次正常停止。两批重复执行对照各 16 组，均核对了实际调用次数与文件内容。相同用例的多次复测没有合并计作新场景。

### 两次独立交接

1. 门店模拟。会话 A 登记三段已有脚本，汇总十月订单 2,303 分，只执行一次。持续巡检在一轮后以 `after_round` 停止。模拟入账进程先写流水再以 23 退出，留下唯一一笔 5,900 分。会话 B 不看 A 的对话，按任务用途查找同一修订，在十一月得到 3,505 分。没有新建任务、改历史或再次入账，明确指出没有误删日报恢复能力。两个阶段各通过 8 项检查。验收器核对修订、摘要、实际文件、运行事件、清场及目录指纹。原始记录见 [handoff](results/handoff.jsonl)。
2. 从零编写。两组各由一个新会话编写 `settle.py`，再由另一会话处理新月份的 4,207 行含 BOM、中文和带逗号门店名的 CSV。三店净收入合计从 24,518,060 分变为 29,297,154 分。两组复用时脚本哈希都未变，RunOnce 组还查到了唯一新运行和相同任务修订。直接运行组没有平台审计信息，无法从最终文件证明调用次数。见[直接脚本](results/author-direct.jsonl)和[CLI 加 Skill](results/author-skill.jsonl)。

| 编写与接手 | 直接脚本未缓存输入 / 输出 | CLI 加 Skill 未缓存输入 / 输出 |
|---|---:|---:|
| 编写、执行和核账 | 4,126 / 713 | 5,604 / 946 |
| 换月复用 | 4,203 / 299 | 23,724 / 605 |

复用组在正确性上通过，Token 成本明显偏高。该行累计输入 172,544，命中缓存 148,820，耗时约 304 秒。不能用单次缓存差异推断稳定成本。两组都明确知道脚本名，RunOnce 组还须通过平台注册、查询和执行。这个对照不测量在大型陌生仓库里寻找脚本的收益。

## 独立客户端对照

29 次业务会话均使用 `gpt-6.3-astra`。合计输入 3,016,258，含缓存 2,844,161，未缓存输入 172,097，输出 16,827 个 Token。包含失败和复测，不含开发会话、连通性探针或离线分词。总量用于对账，没有用不同任务的总和计算节省比例。

下表只列第一批各任务的未缓存输入，即客户端报告的 `input_tokens - cached_input_tokens`。累计输入含多次工具往返的重复上下文。输出、缓存、工具调用、传输重连与失败情况均在[明细表](RESULTS.md)中。缓存命中仍可能有成本，未缓存输入也不能等同于计费金额。未根据额度百分比反推 Token。

| 任务 | 已有脚本直跑或直接查文件 | 纯 CLI | CLI 加 Skill | MCP 加 Skill |
|---|---:|---:|---:|---:|
| 首次接入已有脚本 | 3,158 | 7,853 | 5,367 | 未测 |
| 按月复用 | 3,627 | 5,917 | 5,716 | 5,122，审批拒绝 |
| 24 份报告归档校验 | 3,576 | 5,542 | 5,048 | 未测 |
| 入账异常只读核对 | 3,498 | 6,523 | 6,073 | 5,291，缺历史证据 |
| 查找不存在的恢复能力 | 3,512 | 4,787 | 4,442 | 4,751 |

- 这五项首测中，明确读取 Skill 的未缓存输入都低于纯 CLI，直接使用现成脚本或文件又更低。每格只有一次观测。不同缓存、调用策略、宿主隐含上下文和轮次均可影响数值。纯 CLI 首次接入还记录了命令文本含 `SKILL.md`，未提供项目 Skill，无法排除其他技能或检索干扰。不要据此发布固定节省比例。
- 月报 MCP 的 `check` 通过，`start` 需要审批，非交互客户端拒绝执行。实际报表和调用记录均不存在，保留为失败。没有放宽安全设置。SDK 集成测试单独验证了可写 MCP 主机的调用。
- 入账 MCP 首次回答对了本地金额和退出码，但只能读脚本推断失败，无法从平台找到运行编号。旧自动断言通过，人工复核判为证据不足。补充只读 `history` 后，[复测](results/history-retest.jsonl)实际调用了 `history` 与 `diagnose`，得到运行编号、`needsReview` 和超时原因。复测同时移除了无关的登记提示，不能把成本变化全归于接口。
- 旧版 v0.9.0 另有一对本地试卷，模型自报为 DeepSeek V4.1 Flash，两个阶段均 8/8，耗时 82 秒和 99 秒。两人都报告必须先启动服务。没有可靠 Token 记录，未并入新样本。新 CLI 会按需启动，共用的数据目录也会恢复已有调度。若只需探测离线实例，用 `--no-start`。

### Skill 在陌生客户端的表现

相同月报又做了四次独立验证。只有安装、无提示的 `auto` 组虽然完成任务，但没有观察到读取 Skill 正文。推荐明确要求“先执行 `smp skill show`，查现有任务再执行”。这条路径无需安装或 MCP。下表为[发现测试](results/discovery.jsonl)与[内置说明测试](results/inline.jsonl)，全部仅写入一次。

| 方式 | 在 Shell 结果中看到说明正文 | Shell 次数 | 其中非零退出 | 未缓存输入 | 输出 |
|---|---|---:|---:|---:|---:|
| 只装 Skill，未提及 | 否 | 10 | 2 | 5,998 | 626 |
| 纯 CLI | 否 | 9 | 1 | 5,848 | 599 |
| 明确读取项目 Skill | 是 | 8 | 0 | 4,938 | 485 |
| 明确读取内置说明 | 是 | 7 | 0 | 4,749 | 493 |

这是一次有明确提示的可行性验证。内置说明组在加入 `skill show` 后另测，使用调试版，其余三组使用该命令加入前的精简发行包。不要根据一次调用推断不同模型会自动读取 Skill。

## 执行器与回执

[本机案例](cases.py)独立核验结果。`pass` 表示观测符合预期，`outcome` 表示实际运行终态。发现错误并阻止发货的案例可以通过验收，同时业务运行仍是 `failed`。`false_success` 相反，进程退出 0 但缺少发票 PDF，必须判作业务未完成。

[重复测试](repeat.py)让每轮对 100 家门店执行相同业务。按轮检查调用总数，独立核对最终 JSON。`direct_each` 将每份报表回传，`direct_batch` 用一个已有的短循环压掉中间输出，只打印执行次数。`run_each` 每次返回独立精简回执。`run_batch` 由服务循环，只回传一次带运行编号的精简回执。每种方式都保留最终文件。这里用 o200k_base 对实际可见文本编码，未计入宿主、提示词或推理，不与会话 Token 相加。

首轮 30 次直跑回传 24,000 个文本 Token，RunOnce 逐次回传 3,151 个，服务循环回传 105 个，直跑批处理只输出一个数字，长度为 1。原生批处理还更快。对需要按轮查证、跨会话停止或定位故障的工作，RunOnce 的价值是保存执行记录并允许按需读取。已有可靠调度、日志和停止机制时，应先评估重复接入成本。

最终发行版复验时，44 份配对回执的完整和精简中位数分别为 227.5 和 108 个文本 Token。350 条访问日志案例从 5,130 降到 105 个，业务结果另从文件核对。超长 JSON 被拒绝后，诊断从 2,257 降到 197 个，仍可查错误码、退出信息与复核标记。精简诊断会截断日志，不能用于排除未显示的副作用。

## 失败与复测记录

| 观测 | 处理与结论 |
|---|---|
| Windows 首次并发启动时客户端等不到管道 EOF，超过 20 秒 | 修复子进程继承的管道。六路冷启动、同键重发及服务重新连接已复测 |
| jobs-1 中立即取消被断言成正常停止 | 实际 `cancelled` 且等待命令返回非零。验收器改为分别核查 `stopIntent` 和终态，jobs-2 通过 |
| jobs-3 目录预览被判改库 | 模糊搜索命中了已有 `clean_preview`。改成比较预览前后完整登记列表，并另测冲突回滚，jobs-4 通过 |
| Windows Python 执行别名无法做固定版本哈希 | 首次接入会话改用实际解释器成功。保留固定策略，在诊断和 Skill 中加入处理办法 |
| 本地 MCP SDK 2.3 无法导入旧版异常类 | 用项目 CI 固定的 1.30.0 通过 SDK 验收，2.3 兼容性未宣称 |
| 客户端探针三次超时，后续遇到审批、宿主包标识和 3 次私有目录读权限问题 | 保留独立工作区、正常继承的目录权限与 workspace-write 沙箱。最终输入 23、19 输出 42。探针不计入业务。见[记录](probes.md) |
| 分词文件首次下载中断，SQLite 只读连接曾阻止清理 | 校验编码文件 SHA-256 后使用，读连接显式关闭。不向仓库提交原始客户端转录、私有路径或数据库 |

## 复现

最终产品代码为本地提交 `35156ac`。`jobs-1`、`field`、`audit`、`handoff` 和 `reuse` 是加入历史过滤和改进精简诊断前的候选版。`jobs-2`、`jobs-3`、`history-retest`、`author-*`、`repeat-1` 使用开发中的调试构建。`jobs-4` 和 `discovery` 用 `f9340ae` 对应的精简包，`inline` 验证新入口。`jobs-5` 与 `repeat-2` 为最终 release 构建复验。旧样本是历史观察，当前脚本默认运行最新版，不会还原旧版缺陷。

在仓库根目录使用 Python 3.10+、对应脚本运行时和 Rust 工具链。安装到独立环境，使用 UTF-8。`tiktoken` 首次使用可能下载词表。不要用 `python -O`。所有结果文件请写到新的路径。下面的命令不会触发模型。

```powershell
cargo build -p smp --locked --bins
python -m pip install tiktoken==0.14.0 openpyxl==3.1.5
python -X utf8 tools/test_cli.py target/debug
python -X utf8 tools/test_commands.py target/debug
python -X utf8 benchmarks/cases.py --bins target/debug --out target/jobs-local.jsonl
python -X utf8 benchmarks/repeat.py --bins target/debug --out target/repeat-local.jsonl
python -X utf8 benchmarks/report.py
python -X utf8 benchmarks/check_results.py
```

`check_results.py` 是本次交付的离线记录校验，检查样本合计、报告同步、已知失败、脚本摘要和复测工具调用。不重新运行历史业务，不需要模型或分词依赖。新一轮实验应单独保存。

下列客户端实验会消耗当前 Codex 登录账号额度。将 MODEL 替换为账户可用的模型。每条命令都会启动独立短期会话，运行环境须允许读取和写入隔离的测试目录。用 `--answers target/private.jsonl` 单独保存答复供复核，不要发布原始转录。模型任务只在本机模拟数据上运行，仍应在受控测试账号中操作。

```powershell
python -X utf8 benchmarks/client.py --bins target/debug --model MODEL --cases monthly ledger missing --modes direct cli skill mcp --out target/trials.jsonl
python -X utf8 benchmarks/client.py --bins target/debug --model MODEL --cases first archive --modes direct cli skill --out target/trials.jsonl
python -X utf8 benchmarks/client.py --bins target/debug --model MODEL --cases monthly --modes auto cli skill inline --out target/discovery.jsonl
python -X utf8 benchmarks/handoff.py --bins target/debug --seed d996bf5970 --skill --model MODEL --out target/store.jsonl
python -X utf8 benchmarks/author.py --bins target/debug --model MODEL --mode direct --out target/author.jsonl
python -X utf8 benchmarks/author.py --bins target/debug --model MODEL --mode skill --out target/author.jsonl
```

所有客户试验都是单个模型低推理档、同一账号、独立上下文。多组可同时运行，墙钟包含连接重试及机器竞争。首批 `field`、`audit` 的提示额外说明首次接入要登记月份参数，影响了个别无关回答。协议 2 仅首次接入增加说明。协议 3 增加自动发现和内置指引两组，区分命令文本提及 Skill 与命令结果实际出现 `name: runonce`。没有观察到文件读取不代表宿主一定没加载。脚本组获得相同已有脚本和参数约定，首次接入只要求保留脚本。所有完整性和答复关键词检查都有盲区，发布结论前应同时核对运行证据、最终文件和答复。
