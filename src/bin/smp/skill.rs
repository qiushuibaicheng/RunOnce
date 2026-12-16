use anyhow::{Context, Result, ensure};
use clap::{Args, Subcommand, ValueEnum};
use serde_json::{Value, json};
use std::{fs, path::PathBuf};

const FILES: &[(&str, &str)] = &[
    ("SKILL.md", include_str!("../../../skills/runonce/SKILL.md")),
    (
        "agents/openai.yaml",
        include_str!("../../../skills/runonce/agents/openai.yaml"),
    ),
    (
        "references/author.md",
        include_str!("../../../skills/runonce/references/author.md"),
    ),
    (
        "references/mcp.md",
        include_str!("../../../skills/runonce/references/mcp.md"),
    ),
];

#[derive(Subcommand)]
pub enum Command {
    /// 输出内置操作说明，不安装文件
    Show {
        #[arg(value_enum, default_value = "guide")]
        page: Page,
    },
    /// 仅新建 runonce 子目录，已有内容不覆盖
    Install(Location),
    /// 逐文件核对当前版本，无需启动服务
    Status(Location),
}

#[derive(ValueEnum, Clone)]
pub enum Page {
    Guide,
    Author,
    Mcp,
}

#[derive(ValueEnum, Clone)]
enum Target {
    Codex,
    Claude,
    Project,
}

#[derive(Args)]
pub struct Location {
    /// 默认当前项目 .agents/skills，可指定用户级目录
    #[arg(long, value_enum, default_value = "project", conflicts_with = "dir")]
    target: Target,
    /// 自定义 skills 父目录
    #[arg(long)]
    dir: Option<PathBuf>,
}

impl Location {
    fn path(self) -> Result<PathBuf> {
        let parent = if let Some(dir) = self.dir {
            dir
        } else {
            match self.target {
                Target::Project => PathBuf::from(".agents/skills"),
                Target::Claude => smp_client::user_home()?.join(".claude/skills"),
                Target::Codex => smp_client::user_home()?.join(".agents/skills"),
            }
        };
        Ok(std::path::absolute(parent)?.join("runonce"))
    }
}

impl Command {
    pub fn execute(self) -> Result<(Value, bool)> {
        let install = matches!(self, Self::Install(_));
        let loc = match self {
            Self::Install(loc) | Self::Status(loc) => loc,
            Self::Show { page } => {
                let (name, content) = FILES[match page {
                    Page::Guide => 0,
                    Page::Author => 2,
                    Page::Mcp => 3,
                }];
                return Ok((json!({"file":name,"content":content}), false));
            }
        };
        let path = loc.path()?;
        let parent = path.parent().context("Invalid installation directory")?;
        let mut created = false;
        if install && !path.try_exists()? {
            fs::create_dir_all(parent)?;
            let staged = tempfile::tempdir_in(parent)?;
            for (rel, contents) in FILES {
                let file = staged.path().join(rel);
                fs::create_dir_all(file.parent().unwrap())?;
                fs::write(file, contents)?;
            }
            fs::rename(staged.path(), &path)?;
            created = true;
        }
        let mut different = vec![];
        for (rel, contents) in FILES {
            match fs::read_to_string(path.join(rel)) {
                Ok(data) if data.replace("\r\n", "\n") == contents.replace("\r\n", "\n") => (),
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e.into()),
                _ => different.push(rel),
            }
        }
        ensure!(
            !install || different.is_empty(),
            "Skill differs at {}. Back up your changes and move the existing directory before installing. No files overwritten.",
            path.display()
        );
        Ok((
            json!({"path":path,"created":created,"ready":different.is_empty(),"different":different}),
            !different.is_empty(),
        ))
    }
}
