//! Command line client for the local script manager.
use anyhow::{Context, Result, bail, ensure};
use clap::{Args, Parser, Subcommand};
use serde_json::{Value, json};
use smp::{Repeat, Task};
use smp_client::Api;
use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, ExitCode},
    time::Duration,
};

#[path = "smp/skill.rs"]
mod skill;

#[derive(Parser)]
#[command(
    version,
    about = "RunOnce · 本地脚本管理，按需启动 smpd，无需 MCP",
    after_help = "首次使用  smp doctor --json\n登记脚本  smp add daily --expected 0 -- python report.py\n查找复用  smp search daily --json → smp check daily@1 --count 1 → smp run daily@1 --brief\n后台循环  smp start daily@1 --forever --delay-ms 60000 → smp stop <runId>\n安装技能  smp skill install --target codex"
)]
struct Cli {
    /// 禁止唤起后台服务（启动后已有触发器会恢复调度）
    #[arg(long, global = true, env = "SMP_NO_START")]
    no_start: bool,
    #[arg(long, global = true, env = "SMP_HOME")]
    home: Option<PathBuf>,
    /// 输出单行 JSON
    #[arg(long, global = true)]
    json: bool,
    /// 精简运行回执，输出单行 JSON
    #[arg(long, global = true)]
    brief: bool,
    #[arg(long, global = true, default_value = "cli", env = "SMP_ACTOR")]
    actor: String,
    /// 相同发起者、操作和请求键复用首次成功的写入回执
    #[arg(long, global = true)]
    key: Option<String>,
    #[command(subcommand)]
    command: Action,
}

#[derive(Subcommand)]
enum Action {
    /// 检查本机服务、版本与常用解释器，--no-start 仅探测
    Doctor,
    /// 在本地安装或检查随 CLI 内置的 RunOnce Skill
    Skill {
        #[command(subcommand)]
        action: skill::Command,
    },
    /// 查看指定目标的接口与修订信息
    Describe { target: String },
    /// 只执行一次并等待结束，覆盖 preset 默认循环
    Run {
        target: String,
        #[arg(long)]
        input: Option<PathBuf>,
    },
    /// 查询平台与命令
    Capabilities,
    /// 停止空闲的本机服务，存在活动任务时拒绝
    Shutdown,
    /// 创建带有归档示例的独立 Rust 工程
    Init {
        directory: PathBuf,
        #[arg(long, default_value = "files.archive")]
        name: String,
    },
    /// 导出指定版本及依赖到新文件，省略本机绑定和历史
    Export {
        target: String,
        #[arg(short, long)]
        output: PathBuf,
        #[arg(long)]
        source_only: bool,
    },
    /// 导入可信的任务包，不启动任务。异平台加 --rebuild 编译源码
    Import {
        file: PathBuf,
        #[arg(long)]
        rebuild: bool,
    },
    /// 导入发行包附带的日报归档与备份示例
    Example,
    /// 原样登记命令。例 smp add report -- python report.py
    Add {
        name: String,
        #[arg(long)]
        cwd: Option<PathBuf>,
        #[arg(long, default_value = "")]
        description: String,
        /// 检索别名，可重复
        #[arg(long = "alias")]
        aliases: Vec<String>,
        #[arg(long)]
        input_schema: Option<PathBuf>,
        #[arg(long)]
        output_schema: Option<PathBuf>,
        /// 声明需要跟踪的入口文件
        #[arg(long)]
        entry: Option<PathBuf>,
        /// 只继承必要的系统环境和显式配置的变量
        #[arg(long)]
        clean_env: bool,
        /// 普通环境变量 KEY=VALUE，敏感值请改用 --secret
        #[arg(long = "env")]
        environment: Vec<String>,
        #[arg(long = "secret")]
        secrets: Vec<String>,
        #[arg(long = "resource")]
        resources: Vec<String>,
        #[arg(long)]
        timeout_ms: Option<u64>,
        /// 将 stdout 解析为 JSON
        #[arg(long)]
        json_output: bool,
        /// 入口或解释器内容发生变化后禁止再次执行
        #[arg(long)]
        pin: bool,
        #[arg(long)]
        expected: Option<i64>,
        #[arg(last=true,required=true,num_args=1..)]
        argv: Vec<String>,
    },
    /// 定时或文件变化触发。每次执行一轮，按本地服务时间调度
    #[command(group(clap::ArgGroup::new("trigger").required(true).args(["every_ms","at","watch"])))]
    Schedule {
        name: String,
        target: String,
        #[arg(long)]
        every_ms: Option<u64>,
        /// Unix 时间戳（毫秒）
        #[arg(long)]
        at: Option<u64>,
        #[arg(long)]
        watch: Option<PathBuf>,
        #[arg(long)]
        input: Option<PathBuf>,
    },
    /// 查看触发器、最近运行和错误
    Schedules,
    /// 删除触发器，已开始的任务单独停止
    Unschedule { name: String },
    /// 列出可用的外部命令
    Commands,
    /// 迁移外部命令配置，不打包用户文件
    Recipe {
        target: String,
        #[arg(short, long)]
        output: PathBuf,
    },
    /// 在本机目录中登记可信的命令配置
    InstallRecipe {
        file: PathBuf,
        #[arg(long)]
        cwd: PathBuf,
        #[arg(long)]
        program: Option<String>,
        #[arg(long)]
        name: Option<String>,
    },
    /// 已核查历史写入后重新执行一次
    Retry {
        id: String,
        #[arg(long)]
        note: String,
        #[arg(long)]
        wait: bool,
    },
    /// 预览目录中的脚本。--apply 批量登记，绝不自动执行
    Scan {
        directory: PathBuf,
        #[arg(long)]
        apply: bool,
        #[arg(long, default_value = "local")]
        prefix: String,
        /// 自定义扩展名与解释器映射，例如 lua=lua，可重复
        #[arg(long = "runtime")]
        runtimes: Vec<String>,
    },
    /// 禁用并隐藏任务，保留文件和历史
    Remove { name: String },
    /// 恢复被禁用的任务
    Restore { name: String },
    /// 把指定的历史配置复制为新修订
    Rollback { revision: String },
    /// 查看所有快捷任务的最新修订
    Presets,
    /// 绑定本机已有目录
    Bind { root: String, path: PathBuf },
    /// 单次试跑脚本目录或流程 JSON
    Try {
        path: PathBuf,
        #[arg(long)]
        input: Option<PathBuf>,
        #[arg(long)]
        wait: bool,
    },
    /// 发布脚本目录或流程 JSON，固定脚本版本
    Publish {
        #[arg(required_unless_present = "from_run", conflicts_with = "from_run")]
        path: Option<PathBuf>,
        /// 直接发布已成功试跑的快照，无需重新编译
        #[arg(long)]
        from_run: Option<String>,
    },
    /// 搜索脚本与快捷任务
    Catalog { query: Option<String> },
    /// 按名称和用途查找最新版本，优先展示快捷任务
    Search {
        query: Option<String>,
        #[arg(long, default_value_t = 8)]
        limit: usize,
    },
    /// 保存为 preset:名称
    Save {
        name: String,
        /// 用途、别名或检索关键词
        #[arg(long, default_value = "")]
        description: String,
        /// 期望的旧修订号，首次创建时填 0
        #[arg(long)]
        expected: Option<u64>,
        #[command(flatten)]
        task: RunArgs,
    },
    /// 检查版本、参数和目录绑定
    Check(RunArgs),
    /// 启动已发布的脚本或快捷任务
    Start {
        #[command(flatten)]
        task: RunArgs,
        #[arg(long)]
        wait: bool,
    },
    /// 查看活动运行与停止命令
    Active,
    /// 从最近 100 次运行查找，默认按时间倒序
    History {
        /// 精确匹配固定目标或底层修订
        #[arg(long)]
        target: Option<String>,
        #[arg(long,default_value_t=100,value_parser=clap::value_parser!(u32).range(1..=100))]
        limit: u32,
    },
    /// 查看当前状态和最新结果
    Status { id: String },
    /// 查看这次运行使用的脚本源码
    Source {
        id: String,
        #[arg(long)]
        step: Option<String>,
        #[arg(default_value = "src/main.rs")]
        file: String,
    },
    /// 等待终态。退出本命令时脚本仍在后台执行
    Watch { id: String },
    /// 选择任务或指定编号，本轮后停止。--now 同时取消当前轮
    Stop {
        id: Option<String>,
        #[arg(long)]
        now: bool,
    },
    /// 查看失败操作与源码位置
    Diagnose { id: String },
    /// 已人工核对中断的进程与写入后，附说明释放保留的资源
    Resolve {
        id: String,
        #[arg(long)]
        note: String,
    },
    /// 列出本次运行最近 200 条文件产物
    Artifacts { id: String },
    /// 根据产物 ID 重新验证内容摘要
    Artifact { id: String },
    /// 获取数据位置、绑定和记录数量
    Storage,
    /// 预览清理过期日志文本，附加 --apply 才执行，每批最多 500 条
    Prune {
        #[arg(long, default_value_t = 30)]
        days: u64,
        #[arg(long)]
        apply: bool,
    },
    /// 按序号读取事件
    Events {
        id: Option<String>,
        #[arg(long, default_value_t = 0)]
        after: i64,
    },
}

#[derive(Args)]
struct RunArgs {
    /// 脚本、流程或 preset:名称，可带 @版本
    target: String,
    /// 输入 JSON 文件
    #[arg(long)]
    input: Option<PathBuf>,
    #[arg(long, conflicts_with = "forever")]
    count: Option<u32>,
    #[arg(long, requires = "delay_ms")]
    forever: bool,
    #[arg(long)]
    delay_ms: Option<u64>,
}

fn project(path: PathBuf) -> Result<Value> {
    if path.is_file() {
        let data = fs::read(&path)?;
        let flow: Value =
            serde_json::from_slice(data.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(&data))
                .with_context(|| format!("Invalid flow JSON: {}", path.display()))?;
        Ok(json!({"flow":flow}))
    } else {
        Ok(json!({"directory":std::path::absolute(path)?}))
    }
}

fn read_input(path: Option<PathBuf>) -> Result<Option<Value>> {
    path.map(|p| {
        let data = fs::read(&p).with_context(|| p.display().to_string())?;
        Ok(serde_json::from_slice(
            data.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(&data),
        )?)
    })
    .transpose()
}

impl RunArgs {
    fn task(self) -> Result<Task> {
        let delay_ms = self.delay_ms.unwrap_or_default();
        let repeat = if self.forever {
            Some(Repeat::UntilStopped { delay_ms })
        } else if let Some(count) = self.count {
            Some(Repeat::Count { count, delay_ms })
        } else {
            ensure!(
                self.delay_ms.is_none(),
                "Use --count or --forever with --delay-ms"
            );
            None
        };
        Ok(Task {
            target: self.target,
            input: read_input(self.input)?,
            repeat,
        })
    }
}

fn init(path: &Path, name: &str) -> Result<Value> {
    smp::validate_name(name)?;
    let directory = std::path::absolute(path)?;
    ensure!(!directory.exists(), "Choose a new script directory");
    let parent = directory.parent().context("Missing parent directory")?;
    fs::create_dir_all(parent)?;
    let temp = tempfile::tempdir_in(parent)?;
    let project = temp.path();
    fs::create_dir(project.join("src"))?;
    fs::create_dir_all(project.join("sdk/src"))?;
    let manifest =
        include_str!("../../templates/archive/script.json").replace("files.archive", name);
    let cargo =
        include_str!("../../templates/archive/Cargo.toml").replace("../../crates/smp-sdk", "sdk");
    fs::write(
        project.join("Cargo.toml"),
        format!("{cargo}\n[workspace]\n"),
    )?;
    fs::write(project.join("script.json"), manifest)?;
    fs::write(
        project.join("src/main.rs"),
        include_str!("../../templates/archive/src/main.rs"),
    )?;
    fs::write(
        project.join("sdk/Cargo.toml"),
        include_str!("../../crates/smp-sdk/Cargo.toml"),
    )?;
    fs::write(
        project.join("sdk/src/lib.rs"),
        include_str!("../../crates/smp-sdk/src/lib.rs"),
    )?;
    fs::write(
        project.join("input.json"),
        serde_json::to_string_pretty(&smp::capabilities()["example"]["input"])?,
    )?;
    let mut cargo = Command::new("cargo");
    cargo.current_dir(project).arg("generate-lockfile");
    if !cargo
        .env("CARGO_NET_OFFLINE", "true")
        .output()?
        .status
        .success()
    {
        let output = cargo.env_remove("CARGO_NET_OFFLINE").output()?;
        ensure!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
    fs::rename(project, &directory)?;
    Ok(
        json!({"directory":directory,"name":name,"inputFile":"input.json","bindings":["inbox","archive"]}),
    )
}

impl Cli {
    fn select_run(api: &Api, now: bool) -> Result<String> {
        use std::io::Write;
        let list = api.get("runs?active=true")?;
        let items = list.as_array().context("Expected an active run list")?;
        ensure!(!items.is_empty(), "当前没有正在运行的任务");
        for (index, run) in items.iter().enumerate() {
            eprintln!(
                "{}  {}  第 {} 轮  {}  发起人 {}  {}",
                index + 1,
                run["target"],
                run["round"],
                run["phase"],
                run["actor"],
                run["runId"]
            );
        }
        let mode = if now {
            "立即取消"
        } else {
            "本轮后停止"
        };
        eprint!("输入任务序号以{mode}，回车退出 > ");
        std::io::stderr().flush()?;
        let mut line = String::new();
        std::io::stdin().read_line(&mut line)?;
        let index = line
            .trim()
            .parse::<usize>()
            .ok()
            .and_then(|n| n.checked_sub(1));
        let selected = index.and_then(|i| items.get(i)).context("未选择任务")?;
        Ok(selected["runId"]
            .as_str()
            .context("Missing run ID")?
            .to_owned())
    }

    fn wait(api: &Api, id: &str, quiet: bool) -> Result<Value> {
        let mut previous = Value::Null;
        loop {
            let value = api.get(&format!("runs/{id}"))?;
            if value["phase"] == "ended" || value["detail"]["needsReview"] == true {
                return Ok(value);
            }
            if !quiet && value["cursor"] != previous {
                eprintln!(
                    "{id}  {}  第 {} 轮  {}  {}",
                    value["phase"], value["round"], value["step"], value["detail"]
                );
                previous = value["cursor"].clone();
            }
            std::thread::sleep(Duration::from_millis(200));
        }
    }
}

fn run(cli: Cli) -> Result<(Value, bool)> {
    if let Action::Init { directory, name } = cli.command {
        return Ok((init(&directory, &name)?, false));
    }
    if let Action::Skill { action } = cli.command {
        return action.execute();
    }
    let home = smp::data_dir(cli.home)?;
    let api = Api::new(home.clone(), cli.actor, cli.key, Duration::from_secs(600))?;
    let autostart = !cli.no_start
        && !matches!(
            cli.command,
            Action::Shutdown | Action::Scan { apply: false, .. }
        );
    if matches!(cli.command, Action::Doctor) {
        let result = if autostart {
            smp_client::ensure_service(&home, &api)
        } else {
            api.probe()
        };
        let cwd = std::env::current_dir()?;
        let runtimes = [smp_client::interpreter("py").unwrap(), "node", "pwsh", "sh"]
            .into_iter()
            .map(|name| (name, json!(smp_client::resolve_program(&cwd, name))))
            .collect::<std::collections::BTreeMap<_, _>>();
        let (info, error) = match result {
            Ok(info) => (info, None),
            Err(e) => (Value::Null, Some(format!("{e:#}"))),
        };
        let ready = info["version"] == smp::VERSION;
        return Ok((
            json!({"ready":ready,"cli":smp::VERSION,"service":info["version"],
            "workspace":home,"autoStart":autostart,"runtimes":runtimes,"mcpRequired":false,
            "error":error.or_else(||(!ready).then(||"Service version mismatch. After active jobs finish, run smp shutdown and retry doctor.".to_owned()))}),
            !ready,
        ));
    }
    if autostart {
        smp_client::launch(&home, &api)?;
    }
    let mut wait_for_run = false;
    let value = match cli.command {
        Action::Init { .. } | Action::Doctor | Action::Skill { .. } => unreachable!(),
        Action::Describe { target } => api.request("describe",None,&[("target",target)])?,
        Action::Run { target,input } => {
            wait_for_run = true;
            api.post("runs",json!(RunArgs{ target,input,count:Some(1),forever:false,delay_ms:None }.task()?))?
        }
        Action::Add {
            name,
            cwd,
            description,
            entry,
            environment,
            clean_env,
            aliases,input_schema,output_schema,
            secrets,
            resources,
            timeout_ms,
            json_output,
            pin,
            expected,
            argv,
        } => {
            let cwd = match cwd {
                Some(path) => std::path::absolute(path)?,
                None => std::env::current_dir()?,
            };
            let mut spec = smp_client::command_spec(&cwd, &argv)?;
            if let Some(entry) = entry {
                spec["entry"] = json!(entry);
            }
            spec["env"] = json!({});
            spec["cleanEnv"]=json!(clean_env);
            for pair in environment {
                let (k, v) = pair.split_once('=').context("Expected KEY=VALUE")?;
                spec["env"][k] = json!(v);
            }
            spec["aliases"]=json!(aliases);
            spec["jsonOutput"] = json!(json_output);
            spec["pin"] = json!(pin);
            api.post("commands",json!({"name":name,"description":description,"command":spec,
                "secrets":secrets,"resources":resources,"timeoutMs":timeout_ms,"expected":expected,"inputSchema":read_input(input_schema)?,"outputSchema":read_input(output_schema)?}))?
        }
        Action::Schedules=>api.get("schedules")?,
        Action::Unschedule{name}=>api.post("unschedule",json!({"name":name}))?,
        Action::Schedule{name,target,every_ms,at,watch,input}=>api.post("schedules",json!({
            "name":name,"task":{"target":target,"input":read_input(input)?},"everyMs":every_ms,"at":at,
            "watch":watch.map(std::path::absolute).transpose()?
        }))?,
        Action::Commands=>api.get("commands")?,
        Action::Recipe{target,output}=>{
            let data=api.post("recipe",json!({"target":target}))?;
            let mut file=fs::File::create_new(&output)?;
            serde_json::to_writer_pretty(&mut file,&data)?;
            json!({"file":output,"digest":data["digest"]})
        }
        Action::InstallRecipe{file,cwd,program,name}=>{
            let data=read_input(Some(file))?.context("Missing recipe")?;
            api.post("recipes",json!({"file":data,"cwd":std::path::absolute(cwd)?,"program":program,"name":name}))?
        }
        Action::Retry{id,note,wait}=>{
            wait_for_run=wait;
            api.post("retry",json!({"runId":id,"note":note}))?
        }
        Action::Scan {
            directory,
            apply,
            prefix,runtimes,
        } => {
            let mut adapters=std::collections::BTreeMap::new();
            for item in &runtimes{
                let (ext,program)=item.split_once('=').context("Expected extension=program")?;
                ensure!(!ext.is_empty()&&!program.is_empty(),"Missing extension or program");
                adapters.insert(ext.trim_start_matches('.').to_lowercase(),program);
            }
            let cwd = std::path::absolute(directory)?;
            let mut paths = fs::read_dir(&cwd)?.collect::<std::io::Result<Vec<_>>>()?;
            paths.sort_by_key(|item| item.file_name());
            let mut items = vec![];
            for item in paths {
                let path = item.path();
                if !item.file_type()?.is_file(){continue;}
                let ext=path.extension().and_then(|e|e.to_str()).unwrap_or_default().to_lowercase();
                if let Some(program)=adapters.get(&ext){
                    let mut doc=smp_client::file_registration(&path,&prefix)?;
                    let entry=path.file_name().and_then(|s|s.to_str()).context("Invalid filename")?;
                    doc["command"]=smp_client::command_spec(&cwd,&[program.to_string(),entry.to_owned()])?;
                    doc["command"]["entry"]=json!(entry);
                    items.push(doc);
                }else if smp_client::interpreter(&ext).is_some(){
                    items.push(smp_client::file_registration(&path,&prefix)?);
                }
            }
            if apply && !items.is_empty() {
                api.post("commands", json!(items))?
            } else {
                Value::Array(items)
            }
        }
        Action::Remove { name } => api.post("remove", json!({"name":name}))?,
        Action::Restore { name } => api.post("restore", json!({"name":name}))?,
        Action::Rollback { revision } => api.post("rollback", json!({"revision":revision}))?,
        Action::Example => api.post("example", json!({}))?,
        Action::Presets => api.get("presets")?,
        Action::Shutdown => api.post("shutdown", json!({}))?,
        Action::Capabilities => api.get("capabilities")?,
        Action::Export {
            target,
            output,
            source_only,
        } => {
            let data = api.post("exports", json!({"target":target,"sourceOnly":source_only}))?;
            let path = std::path::absolute(output)?;
            let mut temp = tempfile::NamedTempFile::new_in(
                path.parent().context("Missing output directory")?,
            )?;
            serde_json::to_writer(&mut temp, &data)?;
            ensure!(
                temp.as_file().metadata()?.len() <= 127 * 1024 * 1024,
                "PACKAGE_TOO_LARGE"
            );
            temp.persist_noclobber(&path)?;
            json!({"target":target,"file":path,"digest":data["digest"]})
        }
        Action::Import { file, rebuild } => {
            ensure!(
                file.metadata()?.len() <= 127 * 1024 * 1024,
                "PACKAGE_TOO_LARGE"
            );
            let package: Value = serde_json::from_reader(fs::File::open(file)?)?;
            let mut result = api.post("imports", json!({"package":package,"rebuild":rebuild}))?;
            result["check"] = api.post("checks", json!({"target":result["target"]}))?;
            result
        }
        Action::Bind { root, path } => api.post(
            "bindings",
            json!({"root":root,"path":std::path::absolute(path)?}),
        )?,
        Action::Publish { path, from_run } => api.post(
            "releases",
            match path {
                Some(path) => project(path)?,
                None => json!({"fromRun":from_run}),
            },
        )?,
        Action::Try { path, input, wait } => {
            wait_for_run = wait;
            let mut body = project(path)?;
            if let Some(data) = read_input(input)? {
                body["input"] = data;
            }
            api.post("trials", body)?
        }
        Action::Catalog { query } => {
            api.request("catalog", None, &[("q", query.unwrap_or_default())])?
        }
        Action::Search { query, limit } => api.request(
            "search",
            None,
            &[
                ("q", query.unwrap_or_default()),
                ("limit", limit.to_string()),
            ],
        )?,
        Action::Save {
            description,
            name,
            task,
            expected,
        } => api.post(
            "presets",
            json!({"name":name,"task":task.task()?,"expected":expected,"description":description}),
        )?,
        Action::Check(task) => api.post("checks", json!(task.task()?))?,
        Action::Start { task, wait } => {
            wait_for_run = wait;
            api.post("runs", json!(task.task()?))?
        }
        Action::Active => api.get("runs?active=true")?,
        Action::History {target,limit} => smp::recent(api.get("runs")?,target.as_deref(),limit as usize)?,
        Action::Watch { id } => {
            wait_for_run = true;
            json!({"runId":id})
        }
        Action::Status { id } => api.get(&format!("runs/{id}"))?,
        Action::Stop { id, now } => {
            let id = match id {
                Some(id) => id,
                None if cli.json => bail!("Specify a run ID with --json"),
                None => Cli::select_run(&api, now)?,
            };
            let mode = if now { "now" } else { "after_round" };
            api.post(&format!("runs/{id}/stop"), json!({"mode":mode}))?
        }
        Action::Source { id, file, step } => {
            let mut params = vec![("file", file)];
            if let Some(name) = step {
                params.push(("step", name));
            }
            api.request(&format!("runs/{id}/source"), None, &params)?
        }
        Action::Storage => api.get("storage")?,
        Action::Prune { days, apply } => api.post("prune", json!({"days":days,"apply":apply}))?,
        Action::Artifacts { id } => api.get(&format!("runs/{id}/artifacts"))?,
        Action::Artifact { id } => api.get(&format!("artifacts/{id}"))?,
        Action::Diagnose { id } => api.get(&format!("runs/{id}/diagnosis"))?,
        Action::Resolve { id, note } => api.post("resolutions", json!({"runId":id,"note":note}))?,
        Action::Events { id, after } => {
            let mut params = vec![("after", after.to_string())];
            if let Some(id) = id {
                params.push(("runId", id));
            }
            api.request("events", None, &params)?
        }
    };
    let value = if wait_for_run {
        Cli::wait(
            &api,
            value["runId"].as_str().context("Missing run ID")?,
            cli.json,
        )?
    } else {
        value
    };
    let failed = value["ready"] == false
        || (wait_for_run && !matches!(value["outcome"].as_str(), Some("succeeded" | "stopped")));
    Ok((value, failed))
}

fn main() -> ExitCode {
    let mut cli = Cli::try_parse().unwrap_or_else(|e| {
        let machine = std::env::args_os()
            .skip(1)
            .take_while(|s| s != "--")
            .any(|s| s == "--json" || s == "--brief");
        if machine && e.use_stderr() {
            println!(
                "{}",
                json!({"code":"INVALID_ARGUMENTS","error":e.to_string()})
            );
            std::process::exit(2);
        }
        e.exit()
    });
    let brief = cli.brief;
    cli.json |= brief;
    let compact = cli.json;
    let guide = matches!(
        cli.command,
        Action::Skill {
            action: skill::Command::Show { .. }
        }
    );
    let (value, failed) = run(cli).unwrap_or_else(|e| (json!({"error":format!("{e:#}")}), true));
    let value = if brief { smp::brief(value) } else { value };
    if guide && !compact && !failed {
        print!(
            "{}",
            value["content"].as_str().expect("embedded Skill text")
        )
    } else if compact {
        println!("{value}")
    } else {
        println!("{value:#}")
    }
    if failed {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    }
}
