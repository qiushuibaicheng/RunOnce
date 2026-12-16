use anyhow::{Context as _, Result, ensure};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use smp_sdk::{Context, Effect};
use std::{
    fs::{self, File},
    io::{self, Write},
    path::PathBuf,
};
use tempfile::NamedTempFile;

fn main() -> Result<()> {
    smp_sdk::run(archive)
}

fn archive(ctx: &mut Context, input: Value) -> Result<Value> {
    let source = PathBuf::from(input["source"].as_str().context("Missing source")?);
    let directory = PathBuf::from(input["directory"].as_str().context("Missing directory")?);
    let mut file = ctx.action("open", Effect::Read, |_| {
        let file = File::open(&source).with_context(|| format!("Open {}", source.display()))?;
        ensure!(file.metadata()?.is_file(), "Expected a regular file");
        Ok(file)
    })?;
    let mut output = ctx.action("archive", Effect::Write, |ctx| {
        fs::create_dir_all(&directory)
            .with_context(|| format!("Create {}", directory.display()))?;
        let mut temp = NamedTempFile::new_in(&directory)?;
        let mut digest = Sha256::new();
        let mut buffer = [0u8; 65536];
        loop {
            ctx.check_cancelled()?;
            let count = io::Read::read(&mut file, &mut buffer)?;
            if count == 0 {
                break;
            }
            digest.update(&buffer[..count]);
            temp.write_all(&buffer[..count])?;
        }
        let hash = format!("{:x}", digest.finalize());
        if let Some(expected) = input["expectedSha256"].as_str() {
            ensure!(
                hash == expected,
                "SOURCE_CHANGED: expected {expected}, got {hash}"
            );
        }
        let destination = directory.join(&hash);
        ctx.check_cancelled()?;
        let created = match temp.persist_noclobber(&destination) {
            Ok(_) => true,
            Err(e) if e.error.kind() == io::ErrorKind::AlreadyExists => false,
            Err(e) => return Err(e.error.into()),
        };
        let mut actual = Sha256::new();
        io::copy(&mut File::open(&destination)?, &mut actual)?;
        ensure!(
            format!("{:x}", actual.finalize()) == hash,
            "Content conflict at {}",
            destination.display()
        );
        Ok(json!({"path":destination,"sha256":hash,"created":created}))
    })?;
    let path = PathBuf::from(output["path"].as_str().context("Missing output path")?);
    output["artifactId"] = json!(ctx.artifact("archive", &path)?);
    Ok(output)
}
