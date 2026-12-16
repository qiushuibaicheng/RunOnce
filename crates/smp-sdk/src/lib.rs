//! Script-to-runner interface.
//! stdin carries the bootstrap only. Logs on stdout and stderr are independent.
use anyhow::{Context as _, Result, bail, ensure};
use serde_json::{Value, json};
use std::{
    io::{self, BufRead, BufReader, Write},
    net::TcpStream,
    panic::Location,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    time::Duration,
};

pub struct Context {
    stream: TcpStream,
    acknowledgements: mpsc::Receiver<()>,
    cancelled: Arc<AtomicBool>,
    pub round: u64,
    pub step: String,
    invocation: String,
    artifacts: u64,
    secrets: std::collections::BTreeMap<String, String>,
}

impl Context {
    pub fn check_cancelled(&self) -> Result<()> {
        ensure!(!self.cancelled.load(Ordering::Acquire), "cancelled");
        Ok(())
    }

    fn report(&mut self, event: Value) -> Result<()> {
        writeln!(self.stream, "{event}")?;
        self.acknowledgements
            .recv_timeout(Duration::from_secs(15))
            .context("Runner did not confirm the event")?;
        Ok(())
    }

    /// Access a declared service-side secret. Never include transformed secrets in output.
    pub fn secret(&self, name: &str) -> Result<&str> {
        self.secrets
            .get(name)
            .map(String::as_str)
            .context("SECRET_NOT_DECLARED")
    }

    /// Register an existing regular file under a bound root. The runner
    /// acknowledges the ID only after hashing the file and recording the index.
    pub fn artifact(&mut self, name: &str, path: &std::path::Path) -> Result<String> {
        self.check_cancelled()?;
        self.artifacts += 1;
        let id = format!("{}-{}", self.invocation, self.artifacts);
        self.report(json!({"type":"artifact","name":name,"path":path,"artifactId":id}))?;
        Ok(id)
    }

    /// The runner persists the intent before allowing the operation to begin.
    #[track_caller]
    pub fn action<T>(
        &mut self,
        name: &str,
        effect: Effect,
        work: impl FnOnce(&Self) -> Result<T>,
    ) -> Result<T> {
        self.check_cancelled()?;
        let location = Location::caller();
        let source = format!("{}:{}", location.file(), location.line());
        let effect = match effect {
            Effect::Read => "read",
            Effect::Write => "write",
        };
        self.report(
            json!({"type":"action.started","action":name,"effect":effect,"source":source}),
        )?;
        self.check_cancelled()?;
        match work(self) {
            Ok(value) => {
                self.report(json!({"type":"action.succeeded","action":name,"effect":effect,"source":source}))?;
                Ok(value)
            }
            Err(error) => {
                self.report(json!({
                    "type":"action.failed","action":name,"effect":effect,
                    "source":source,"error":format!("{error:#}")
                }))?;
                Err(error)
            }
        }
    }
}

pub enum Effect {
    Read,
    Write,
}

pub fn run(script: impl FnOnce(&mut Context, Value) -> Result<Value>) -> Result<()> {
    let mut bootstrap = String::new();
    io::stdin().read_line(&mut bootstrap)?;
    let data: Value = serde_json::from_str(&bootstrap).context("Start this program through smp")?;
    let port = u16::try_from(data["port"].as_u64().context("Missing runner port")?)?;
    let mut stream = TcpStream::connect(("127.0.0.1", port))?;
    stream.set_nodelay(true)?;
    writeln!(stream, "{}", data["key"])?;
    let reader = BufReader::new(stream.try_clone()?);
    let (tx, rx) = mpsc::channel();
    let cancelled = Arc::new(AtomicBool::new(false));
    let flag = cancelled.clone();
    std::thread::spawn(move || {
        for line in reader.lines() {
            match line.as_deref() {
                Ok("ok") if tx.send(()).is_ok() => {}
                _ => break,
            }
        }
        flag.store(true, Ordering::Release);
    });
    let mut ctx = Context {
        stream,
        invocation: data["invocation"].as_str().unwrap_or_default().to_owned(),
        artifacts: 0,
        secrets: serde_json::from_value(data["secrets"].clone()).unwrap_or_default(),
        acknowledgements: rx,
        cancelled,
        round: data["round"].as_u64().context("Missing round")?,
        step: data["step"].as_str().unwrap_or("main").to_owned(),
    };
    ctx.acknowledgements.recv_timeout(Duration::from_secs(15))?;
    ctx.check_cancelled()?;
    match script(&mut ctx, data["input"].clone()) {
        Ok(output) => ctx.report(json!({"type":"result","output":output})),
        Err(error) => {
            ctx.report(json!({"type":"error","error":format!("{error:#}")}))?;
            bail!("{error:#}")
        }
    }
}
