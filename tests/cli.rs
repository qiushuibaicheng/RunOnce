use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    fs,
    path::Path,
    process::{Child, Command},
    thread,
    time::{Duration, Instant},
};

struct Service(Child);

impl Drop for Service {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn launch(root: &Path) -> Service {
    let endpoint = root.join("data/endpoint.json");
    let prior = fs::read(&endpoint).ok();
    let mut child = Command::new(env!("CARGO_BIN_EXE_smpd"))
        .current_dir(root)
        .env("SMP_HOME", root.join("data"))
        .env("SMP_SECRET_FIXTURE", "unit-only-secret-4120")
        .spawn()
        .unwrap();
    let until = Instant::now() + Duration::from_secs(10);
    while fs::read(&endpoint).ok() == prior {
        assert!(
            child.try_wait().unwrap().is_none(),
            "smpd stopped at launch"
        );
        assert!(Instant::now() < until, "smpd startup timeout");
        thread::sleep(Duration::from_millis(50));
    }
    Service(child)
}

fn invoke(root: &Path, args: &[&str], success: bool) -> Value {
    let output = Command::new(env!("CARGO_BIN_EXE_smp"))
        .current_dir(root)
        .env("SMP_HOME", root.join("data"))
        .arg("--json")
        .args(args)
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&output.stdout);
    assert_eq!(
        output.status.success(),
        success,
        "{args:?}: {text} {}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_str(&text).unwrap_or_else(|_| panic!("{args:?}: {text}"))
}

fn until_status(root: &Path, id: &str, ready: impl Fn(&Value) -> bool) -> Value {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        let state = invoke(root, &["status", id], true);
        if ready(&state) {
            return state;
        }
        assert!(
            Instant::now() < deadline && state["phase"] != "ended",
            "{state}"
        );
        thread::sleep(Duration::from_millis(80));
    }
}

#[test]
fn archive_and_control_via_public_cli() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let service = launch(root);
    let cli = |args: &[&str]| invoke(root, args, true);
    let fails = |args: &[&str]| invoke(root, args, false);
    fs::create_dir(root.join("归档 文件")).unwrap();
    fs::write(root.join("daily.csv"), "demo\n").unwrap();
    cli(&["init", "每日 报表"]);
    let input = "每日 报表/input.json";
    let publish = ["--key", "pub1", "publish", "每日 报表"];
    let release = cli(&publish);
    assert_eq!(cli(&publish), release);
    assert_eq!(release["revision"], "files.archive@1");
    let blocked = fails(&["check", "files.archive", "--input", input]);
    assert_eq!(blocked["blockers"].as_array().unwrap().len(), 2);
    cli(&["bind", "inbox", "."]);
    cli(&["bind", "archive", "归档 文件"]);
    let mut invalid: Value = serde_json::from_slice(&fs::read(root.join(input)).unwrap()).unwrap();
    invalid["directory"]["relative"] = "../escape".into();
    fs::write(root.join("bad.json"), invalid.to_string()).unwrap();
    let invalid = fails(&["check", "files.archive", "--input", "bad.json"]);
    assert_eq!(invalid["blockers"][0]["code"], "INVALID_RELATIVE_PATH");
    assert_eq!(cli(&["history"]), serde_json::json!([]));
    let save = [
        "--key",
        "pub1",
        "save",
        "daily",
        "files.archive",
        "--description",
        "归档日报",
        "--input",
        input,
        "--expected",
        "0",
    ];
    let receipt = cli(&save);
    assert_eq!(cli(&save), receipt);
    let results = cli(&["search", "帮我归档今天的日报", "--limit", "1"]);
    assert_eq!(results[0]["target"], "preset:daily@1");
    assert!(!results.to_string().contains("daily.csv"));
    fails(&["search", "--limit", "51"]);
    fails(&[
        "save",
        "daily",
        "files.archive",
        "--input",
        input,
        "--expected",
        "0",
    ]);

    let start = ["--key", "first", "start", "preset:daily", "--wait"];
    let run = cli(&start);
    assert_eq!(run["detail"]["output"]["created"], true);
    let brief = cli(&["status", run["runId"].as_str().unwrap(), "--brief"]);
    assert_eq!(brief["outcome"], "succeeded");
    assert_eq!(brief["cursor"], run["cursor"]);
    assert!(brief.get("input").is_none() && brief.get("detail").is_none());
    assert_eq!(cli(&start)["runId"], run["runId"]);
    fails(&["--key", "first", "start", "preset:daily", "--count", "2"]);
    let next = cli(&["start", "preset:daily", "--wait", "--count", "2"]);
    assert_eq!(next["round"], 2);
    assert_eq!(next["detail"]["output"]["created"], false);
    let trial_args = [
        "--key",
        "first",
        "try",
        "每日 报表",
        "--input",
        input,
        "--wait",
    ];
    let trial = cli(&trial_args);
    assert_eq!(cli(&trial_args)["runId"], trial["runId"]);
    assert!(trial["revision"].as_str().unwrap().starts_with("trial:"));
    assert_eq!(trial["detail"]["output"]["created"], false);
    assert_eq!(fs::read_dir(root.join("归档 文件")).unwrap().count(), 1);
    assert_eq!(
        fs::read_to_string(next["detail"]["output"]["path"].as_str().unwrap()).unwrap(),
        "demo\n"
    );

    fs::rename(root.join("daily.csv"), root.join("missing.csv")).unwrap();
    let failed = fails(&["start", "preset:daily", "--wait"]);
    let id = failed["runId"].as_str().unwrap();
    let diagnosis = cli(&["diagnose", id]);
    assert_eq!(diagnosis["action"], "open");
    assert!(diagnosis["source"].as_str().unwrap().contains("main.rs"));
    let page = cli(&["events", id]);
    let cursor = page["cursor"].to_string();
    assert_eq!(
        cli(&["events", id, "--after", &cursor])["events"]
            .as_array()
            .unwrap()
            .len(),
        0
    );
    fs::rename(root.join("missing.csv"), root.join("daily.csv")).unwrap();

    let looping = [
        "--actor",
        "agent",
        "start",
        "preset:daily",
        "--forever",
        "--delay-ms",
        "30000",
    ];
    let handle = cli(&looping);
    let id = handle["runId"].as_str().unwrap();
    until_status(root, id, |s| s["phase"] == "waiting");
    let mut selector = Command::new(env!("CARGO_BIN_EXE_smp"))
        .current_dir(root)
        .env("SMP_HOME", root.join("data"))
        .arg("stop")
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    std::io::Write::write_all(&mut selector.stdin.take().unwrap(), b"1\n").unwrap();
    let response = selector.wait_with_output().unwrap();
    assert!(response.status.success());
    let stopped: Value = serde_json::from_slice(&response.stdout).unwrap();
    assert_eq!(stopped["runId"], id);
    assert_eq!(stopped["outcome"], "stopped");
    assert_eq!(cli(&["stop", id, "--now"])["round"], 1);

    fails(&["publish", "--from-run", id]);
    let promote = [
        "--key",
        "tested",
        "publish",
        "--from-run",
        trial["runId"].as_str().unwrap(),
    ];
    let src = root.join("每日 报表/src/main.rs");
    let prior = fs::read(&src).unwrap();
    fs::write(&src, "Not Rust!").unwrap();
    let tested = cli(&promote);
    assert_eq!(tested["revision"], "files.archive@2");
    assert_eq!(tested["digest"], trial["digest"]);
    assert_eq!(cli(&promote), tested);
    fs::write(&src, prior).unwrap();
    // A new version deliberately ignores cancellation. V1 must still work via the preset.
    let script = root.join("每日 报表/src/main.rs");
    let original = fs::read_to_string(&script).unwrap();
    assert_eq!(cli(&["source", id])["source"], original);
    fails(&["source", id, "../smp-script.exe"]);
    let slow = original.replace(
        "fn main() -> Result<()> {",
        r#"
fn main() -> Result<()> {
    if std::env::var_os("SMP_TEST_CHILD").is_some() {
        std::thread::sleep(std::time::Duration::from_secs(60));
        return Ok(());
    }
"#,
    );
    let slow = slow.replace(
        "fn archive(ctx: &mut Context, input: Value) -> Result<Value> {",
        r#"
fn archive(ctx: &mut Context, input: Value) -> Result<Value> {
    let _child = std::process::Command::new(std::env::current_exe()?)
        .env("SMP_TEST_CHILD","1").spawn()?;
    ctx.action("slow", Effect::Read, |_| {
        std::thread::sleep(std::time::Duration::from_secs(60));
        Ok(())
    })?;
"#,
    );
    assert_ne!(slow, original);
    fs::write(&script, slow).unwrap();
    let manifest = root.join("每日 报表/script.json");
    let mut spec: Value = serde_json::from_slice(&fs::read(&manifest).unwrap()).unwrap();
    spec["resources"] = json!(["desktop", "browser.reports"]);
    fs::write(manifest, spec.to_string()).unwrap();
    assert_eq!(
        cli(&["publish", "每日 报表"])["revision"],
        "files.archive@3"
    );
    let current = cli(&["start", "files.archive", "--input", input, "--count", "2"]);
    let id = current["runId"].as_str().unwrap();
    until_status(root, id, |s| s["detail"]["action"] == "slow");
    let second = cli(&["start", "files.archive", "--input", input]);
    let other = second["runId"].as_str().unwrap();
    let waiting = until_status(root, other, |r| r["blockedBy"][0]["runId"] == id);
    assert_eq!(waiting["phase"], "queued");
    fails(&["shutdown"]);
    assert_eq!(waiting["round"], 0);
    assert_eq!(waiting["blockedBy"][1]["resource"], "desktop");
    assert_eq!(cli(&["stop", other])["outcome"], "stopped");
    fails(&["resolve", id, "--note", "cannot resolve a running job"]);
    assert_eq!(cli(&["stop", id])["stopIntent"], "after_round");
    cli(&["stop", id, "--now"]);
    let cancelled = until_status(root, id, |s| s["phase"] == "ended");
    assert_eq!(cancelled["outcome"], "cancelled");
    assert_eq!(cancelled["round"], 1);
    assert_eq!(cli(&["status", other])["round"], 0);
    let crash = cli(&["start", "files.archive", "--input", input]);
    let crashed = crash["runId"].as_str().unwrap();
    until_status(root, crashed, |r| r["detail"]["action"] == "slow");
    let restart = cli(&looping);
    let id = restart["runId"].as_str().unwrap();
    let before = until_status(root, id, |s| s["phase"] == "waiting");
    assert_eq!(before["revision"], "files.archive@1");
    assert_eq!(cli(&["source", id])["source"], original);
    drop(service);
    let _service = launch(root);
    assert_eq!(cli(&["status", id])["outcome"], "interrupted");
    assert_eq!(cli(&["active"]), serde_json::json!([]));
    assert_eq!(
        cli(&["status", crashed])["detail"]["retainedResources"],
        json!(["browser.reports", "desktop"])
    );
    let resumed = cli(&["start", "files.archive", "--input", input]);
    let pending = resumed["runId"].as_str().unwrap();
    until_status(root, pending, |r| r["blockedBy"][0]["runId"] == crashed);
    let receipt = cli(&["resolve", crashed, "--note", "test fixture checked"]);
    assert_eq!(receipt["detail"]["needsReview"], false);
    until_status(root, pending, |r| r["detail"]["action"] == "slow");
    cli(&["stop", pending, "--now"]);
    until_status(root, pending, |r| r["outcome"] == "cancelled");
    assert_eq!(
        cli(&["start", "preset:daily", "--wait"])["revision"],
        "files.archive@1"
    );
}

#[test]
fn sequential_flows_pin_revisions_validate_bindings_and_stop_at_step_boundaries() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let _service = launch(root);
    let cli = |args: &[&str]| invoke(root, args, true);
    let fails = |args: &[&str]| invoke(root, args, false);
    let source = root.join("daily.csv");
    let checksum = |data: &str| format!("{:x}", Sha256::digest(data.as_bytes()));
    fs::write(&source, "v1").unwrap();
    for name in ["archive", "backup"] {
        fs::create_dir(root.join(name)).unwrap();
    }
    cli(&["init", "archive-script"]);
    cli(&["publish", "archive-script"]);
    cli(&["bind", "inbox", "."]);
    cli(&["bind", "archive", "archive"]);

    let template: Value =
        serde_json::from_str(include_str!("../templates/archive-flow.json")).unwrap();
    let publish = |value: &Value, success: bool| {
        fs::write(root.join("flow.json"), value.to_string()).unwrap();
        invoke(root, &["publish", "flow.json"], success)
    };
    for (path, change, reason) in [
        ("/steps/1/id", "archive", "DUPLICATE_STEP"),
        (
            "/steps/0/input/source/from",
            "steps.backup.output",
            "UNKNOWN_OR_FORWARD_STEP",
        ),
        (
            "/steps/1/input/expectedSha256/from",
            "steps.archive.output.missing",
            "UNKNOWN_FIELD",
        ),
        (
            "/steps/1/input/expectedSha256/from",
            "steps.archive.output.created",
            "TYPE_MISMATCH",
        ),
        (
            "/output/from",
            "steps.unknown.output",
            "UNKNOWN_OR_FORWARD_STEP",
        ),
    ] {
        let mut invalid = template.clone();
        *invalid.pointer_mut(path).unwrap() = json!(change);
        let error = publish(&invalid, false);
        assert!(error["error"].as_str().unwrap().contains(reason), "{error}");
    }
    let published = publish(&template, true);
    assert_eq!(published["revision"], "reports.daily@1");
    assert_eq!(published["flow"]["steps"][1]["uses"], "files.archive@1");
    let input = "archive-script/input.json";
    let blocked = fails(&["check", "reports.daily", "--input", input]);
    assert_eq!(blocked["blockers"][0]["step"], "backup");
    assert_eq!(blocked["blockers"][0]["code"], "PATH_UNBOUND");
    fails(&["start", "reports.daily", "--input", input]);
    assert_eq!(cli(&["history"]), json!([]));
    assert!(!root.join("archive").join(checksum("v1")).exists());
    cli(&["bind", "backup", "backup"]);
    let ready = cli(&["check", "reports.daily", "--input", input]);
    assert_eq!(ready["steps"][1]["deferred"], json!(["expectedSha256"]));
    let trial = cli(&["try", "flow.json", "--input", input, "--wait"]);
    assert_eq!(trial["detail"]["output"]["sha256"], checksum("v1"));
    assert!(root.join("backup").join(checksum("v1")).is_file());
    cli(&["save", "two-copies", "reports.daily", "--input", input]);
    cli(&["publish", "archive-script"]);
    assert_eq!(
        publish(&template, true)["flow"]["steps"][0]["uses"],
        "files.archive@2"
    );
    let saved = cli(&["start", "preset:two-copies", "--wait"]);
    assert_eq!(saved["revision"], "reports.daily@1");
    assert_eq!(saved["steps"][0]["revision"], "files.archive@1");

    let promoted = cli(&["publish", "--from-run", trial["runId"].as_str().unwrap()]);
    assert_eq!(promoted["flow"]["steps"][0]["uses"], "files.archive@1");
    // This producer waits for a file, so a stop can be placed deterministically
    // inside its action. The other script actually writes to the backup directory.
    cli(&["init", "gate", "--name", "files.gate"]);
    let gate_manifest = json!({
        "name":"files.gate","description":"Read a test checksum","timeoutMs":30000,
        "pathInputs":["gate"],
        "inputSchema":{"type":"object","required":["gate"],"properties":{"gate":{"type":"object"}}},
        "outputSchema":{"type":"object","properties":{"result":{"type":"object",
            "properties":{"hash":{"type":"string"}}}}}
    });
    fs::write(root.join("gate/script.json"), gate_manifest.to_string()).unwrap();
    let gate_source = r#"
fn main() -> anyhow::Result<()> {
    smp_sdk::run(|ctx, input| {
        ctx.action("read_checksum", smp_sdk::Effect::Read, |ctx| {
            anyhow::ensure!(ctx.step == "read", "missing step identity");
            let path = std::path::Path::new(input["gate"].as_str().unwrap());
            while !path.exists() {
                ctx.check_cancelled()?;
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            if ctx.round > 1 {
                return Ok(serde_json::json!({"result":{}}));
            }
            let hash = std::fs::read_to_string(path)?;
            anyhow::ensure!(hash != "fail", "checksum unavailable");
            Ok(serde_json::json!({"result":{"hash":hash}}))
        })
    })
}
"#;
    fs::write(root.join("gate/src/main.rs"), gate_source).unwrap();
    cli(&["publish", "gate"]);
    let mut flow = template;
    flow["name"] = json!("gated");
    flow["steps"][0] = json!({"id":"read","uses":"files.gate","input":{
        "gate":{"value":{"root":"inbox","relative":"gate.txt"}}
    }});
    flow["steps"][1]["input"]["expectedSha256"] = json!({"from":"steps.read.output.result.hash"});
    publish(&flow, true);
    fs::write(&source, "v2").unwrap();
    let destination = root.join("backup").join(checksum("v2"));
    let gate = root.join("gate.txt");
    fs::write(&gate, "fail").unwrap();
    let failed = fails(&["start", "gated", "--input", input, "--wait"]);
    let id = failed["runId"].as_str().unwrap();
    let diagnosis = cli(&["diagnose", id]);
    assert_eq!(diagnosis["step"], "read");
    assert_eq!(diagnosis["action"], "read_checksum");
    assert_eq!(diagnosis["skippedSteps"], json!(["backup"]));
    assert_eq!(cli(&["source", id])["source"], gate_source);
    assert_eq!(
        cli(&["source", id, "--step", "backup"])["revision"],
        "files.archive@2"
    );
    assert!(!destination.exists());
    fs::write(&gate, "wrong-type-of-hash").unwrap();
    let invalid = fails(&["start", "gated", "--input", input, "--wait"]);
    assert_eq!(invalid["step"], "backup");
    assert!(
        invalid["detail"]["error"]
            .as_str()
            .unwrap()
            .contains("INVALID_INPUT")
    );
    assert!(!destination.exists());

    fs::remove_file(&gate).unwrap();
    let start_waiting = || {
        let run = cli(&["start", "gated", "--input", input, "--count", "2"]);
        let id = run["runId"].as_str().unwrap();
        until_status(root, id, |s| s["detail"]["action"] == "read_checksum");
        id.to_string()
    };
    let id = start_waiting();
    cli(&["stop", &id, "--now"]);
    let cancelled = until_status(root, &id, |s| s["phase"] == "ended");
    assert_eq!(cancelled["outcome"], "cancelled");
    assert_eq!(cancelled["steps"][1]["status"], "skipped");
    assert!(!destination.exists());

    let id = start_waiting();
    cli(&["stop", &id]);
    fs::write(root.join("gate.new"), checksum("v2")).unwrap();
    fs::rename(root.join("gate.new"), &gate).unwrap();
    let stopped = until_status(root, &id, |s| s["phase"] == "ended");
    assert_eq!(stopped["outcome"], "stopped");
    assert_eq!(stopped["round"], 1);
    assert_eq!(fs::read_to_string(&destination).unwrap(), "v2");
    let events = cli(&["events", &id]);
    let dispatches: Vec<_> = events["events"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| e["type"] == "step.started")
        .map(|e| &e["payload"]["step"])
        .collect();
    assert_eq!(dispatches, vec!["read", "backup"]);

    // The producer deliberately omits the optional hash on round two.
    // Only the first round should invoke the writing process.
    let second_round = fails(&["start", "gated", "--input", input, "--count", "2", "--wait"]);
    assert_eq!(second_round["round"], 2);
    assert_eq!(second_round["step"], "backup");
    assert!(
        second_round["detail"]["error"]
            .as_str()
            .unwrap()
            .contains("MISSING_VALUE")
    );
    let events = cli(&["events", second_round["runId"].as_str().unwrap()]);
    let writes = events["events"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| e["type"] == "process.exited" && e["payload"]["step"] == "backup")
        .count();
    assert_eq!(writes, 1);
    let diagnosis = cli(&["diagnose", second_round["runId"].as_str().unwrap()]);
    assert_eq!(diagnosis["previousRound"]["outcome"], "succeeded");
    assert_eq!(diagnosis["previousRound"]["round"], 1);
}

#[test]
fn migrate_pinned_workflow_between_fresh_homes() {
    let origin = tempfile::tempdir().unwrap();
    let dest = tempfile::tempdir().unwrap();
    let _a = launch(origin.path());
    let _b = launch(dest.path());
    let from = |a: &[&str]| invoke(origin.path(), a, true);
    let to = |a: &[&str]| invoke(dest.path(), a, true);
    let fail = |a: &[&str]| invoke(dest.path(), a, false);
    from(&["init", "demo"]);
    fs::write(
        origin.path().join("flow.json"),
        include_str!("../templates/archive-flow.json"),
    )
    .unwrap();
    for root in ["inbox", "archive", "backup"] {
        from(&["bind", root, "."]);
    }
    from(&["publish", "demo"]);
    from(&["publish", "flow.json"]);
    from(&[
        "save",
        "migrate",
        "reports.daily",
        "--input",
        "demo/input.json",
    ]);
    let path = dest.path().join("daily.smp");
    from(&["export", "preset:migrate", "-o", path.to_str().unwrap()]);
    let package = fs::read_to_string(&path).unwrap();
    assert!(!package.contains(origin.path().file_name().unwrap().to_str().unwrap()));
    let mut broken: Value = serde_json::from_str(&package).unwrap();
    broken["data"]["scripts"][0]["binary"] = json!("AAAA");
    fs::write(dest.path().join("broken.smp"), broken.to_string()).unwrap();
    assert!(
        fail(&["import", "broken.smp"])["error"]
            .as_str()
            .unwrap()
            .contains("PACKAGE_MISMATCH")
    );
    broken["digest"] = json!(format!(
        "{:x}",
        Sha256::digest(serde_json::to_vec(&broken["data"]).unwrap())
    ));
    fs::write(dest.path().join("broken.smp"), broken.to_string()).unwrap();
    assert!(
        fail(&["import", "broken.smp"])["error"]
            .as_str()
            .unwrap()
            .contains("BINARY_MISMATCH")
    );
    assert_eq!(to(&["catalog"]), json!([]));
    let imported = to(&["import", "daily.smp"]);
    assert_eq!(imported["added"].as_array().unwrap().len(), 3);
    assert_eq!(imported["check"]["ready"], false);
    assert_eq!(to(&["import", "daily.smp"])["added"], json!([]));
    assert_eq!(to(&["history"]), json!([]));
    for root in ["inbox", "archive", "backup"] {
        fs::create_dir(dest.path().join(root)).unwrap();
        to(&["bind", root, root]);
    }
    fs::write(dest.path().join("inbox/daily.csv"), "new host").unwrap();
    let run = to(&["start", "preset:migrate", "--wait"]);
    assert_eq!(run["revision"], "reports.daily@1");
    let digest = format!("{:x}", Sha256::digest(b"new host"));
    assert_eq!(
        fs::read_to_string(dest.path().join("backup").join(&digest)).unwrap(),
        "new host"
    );
    assert_eq!(
        fs::read_to_string(dest.path().join("archive").join(&digest)).unwrap(),
        "new host"
    );
    let artifacts = to(&["artifacts", run["runId"].as_str().unwrap()]);
    assert_eq!(artifacts.as_array().unwrap().len(), 2);
    let artifact = artifacts[0]["artifactId"].as_str().unwrap();
    assert_eq!(to(&["artifact", artifact])["status"], "verified");
    fs::write(dest.path().join("backup").join(&digest), "tampered").unwrap();
    assert_eq!(to(&["artifact", artifact])["status"], "changed");
    fs::remove_file(dest.path().join("backup").join(&digest)).unwrap();
    assert_eq!(to(&["artifact", artifact])["status"], "missing");
    assert_eq!(to(&["storage"])["artifacts"], 2);
    let source_path = dest.path().join("source.smp");
    from(&[
        "export",
        "preset:migrate",
        "--source-only",
        "-o",
        source_path.to_str().unwrap(),
    ]);
    assert!(
        fail(&["import", "source.smp"])["error"]
            .as_str()
            .unwrap()
            .contains("BUILD_UNAVAILABLE")
    );
    let fresh = tempfile::tempdir().unwrap();
    let _c = launch(fresh.path());
    let rebuilt = invoke(
        fresh.path(),
        &["import", source_path.to_str().unwrap(), "--rebuild"],
        true,
    );
    assert_eq!(rebuilt["rebuilt"], true);
    assert_eq!(rebuilt["target"], "preset:migrate@1");
    assert_eq!(to(&["shutdown"])["stopping"], true);
}

#[test]
fn diagnose_lost_write_receipt_and_mask_declared_secrets() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let service = launch(root);
    let cli = |a: &[&str]| invoke(root, a, true);
    let fail = |a: &[&str]| invoke(root, a, false);
    cli(&["init", "writer", "--name", "reports.submit"]);
    let mut spec = json!({"name":"reports.submit","description":"Test only","timeoutMs":30000,
        "pathInputs":["destination"],"secrets":["FIXTURE","UNAVAILABLE_FIXTURE"],
        "inputSchema":{"type":"object"},"outputSchema":{"type":"object"}});
    let manifest = root.join("writer/script.json");
    fs::write(&manifest, spec.to_string()).unwrap();
    fs::write(
        root.join("writer/src/main.rs"),
        r#"
fn main()->anyhow::Result<()>{
    smp_sdk::run(|ctx,input|{
        let dest=input["destination"].as_str().unwrap();
        anyhow::ensure!(std::env::var_os("SMP_SECRET_FIXTURE").is_none(),"secret inherited");
        if let Ok(value)=ctx.secret("FIXTURE"){
            eprintln!("{value}");
            if input["abort"]!=true {
                return ctx.action("reject",smp_sdk::Effect::Read,|ctx|{
                    anyhow::bail!("Unexpected {}",ctx.secret("FIXTURE")?)
                });
            }
        }
        println!("attempt recorded");
        ctx.action("submit",smp_sdk::Effect::Write,|_|{
            use std::io::Write;
            let mut f=std::fs::OpenOptions::new().create(true).append(true).open(dest)?;
            f.write_all(b"1")?;
            f.sync_all()?;
            std::process::exit(42);
        })
    })
}"#,
    )
    .unwrap();
    cli(&["bind", "receipts", "."]);
    let mut input = json!({"destination":{"root":"receipts","relative":"sent"}});
    fs::write(root.join("input.json"), input.to_string()).unwrap();
    cli(&["publish", "writer"]);
    let check = fail(&["check", "reports.submit", "--input", "input.json"]);
    assert_eq!(check["blockers"][0]["code"], "SECRET_MISSING");
    spec["secrets"] = json!(["FIXTURE"]);
    fs::write(&manifest, spec.to_string()).unwrap();
    cli(&["publish", "writer"]);
    let failed = fail(&["start", "reports.submit", "--input", "input.json", "--wait"]);
    assert!(
        failed["detail"]["error"]
            .as_str()
            .unwrap()
            .contains("[REDACTED]")
    );
    let events = cli(&["events", failed["runId"].as_str().unwrap()]);
    assert!(!events.to_string().contains("unit-only-secret"));
    assert!(
        events["events"]
            .as_array()
            .unwrap()
            .iter()
            .any(|e| e["payload"]["stderr"]["redacted"] == true)
    );
    spec["secrets"] = json!([]);
    fs::write(&manifest, spec.to_string()).unwrap();
    cli(&["publish", "writer"]);
    input["abort"] = json!(true);
    fs::write(root.join("input.json"), input.to_string()).unwrap();
    let lost = fail(&[
        "start",
        "reports.submit",
        "--input",
        "input.json",
        "--count",
        "4",
        "--wait",
    ]);
    let id = lost["runId"].as_str().unwrap();
    let report = cli(&["diagnose", id]);
    assert_eq!(report["unknownWrites"][0]["action"], "submit");
    assert_eq!(report["unknownWrite"], true);
    assert_eq!(report["round"], 1);
    assert_eq!(fs::read(root.join("sent")).unwrap(), b"1");
    let preview = cli(&["prune", "--days", "0"]);
    assert_eq!(preview["logRecords"], 1);
    assert_eq!(preview["applied"], false);
    let trimmed = cli(&["prune", "--days", "0", "--apply"]);
    assert_eq!(trimmed["logRecords"], 1);
    assert_eq!(cli(&["prune", "--days", "0"])["logRecords"], 0);
    drop(service);
    let _again = launch(root);
    assert_eq!(cli(&["diagnose", id])["unknownWrite"], true);
    assert_eq!(fs::read(root.join("sent")).unwrap(), b"1");
}
