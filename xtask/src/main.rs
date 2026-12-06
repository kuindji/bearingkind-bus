//! Workspace tasks, run as `cargo xtask <command>`.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

const HELP: &str = "\
usage: cargo xtask <command>

commands:
  help      show this text
  vectors   check that every conformance/vectors/**/*.json file is valid under the JSON profile
";

fn main() -> ExitCode {
    match std::env::args().nth(1).as_deref() {
        None | Some("help") => {
            print!("{HELP}");
            ExitCode::SUCCESS
        }
        Some("vectors") => vectors(),
        Some(other) => {
            eprintln!("xtask: unknown command `{other}`\n");
            eprint!("{HELP}");
            ExitCode::from(2)
        }
    }
}

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("xtask is one level below the root")
        .to_path_buf()
}

/// Parses every vector file with `bkbus_json::parse_bytes`: a guard against
/// hand edits that break the profile (duplicate names, literal noncharacters).
fn vectors() -> ExitCode {
    let dir = repo_root().join("conformance/vectors");
    let mut files = Vec::new();
    if let Err(e) = collect_json(&dir, &mut files) {
        eprintln!("xtask vectors: reading {}: {e}", dir.display());
        return ExitCode::FAILURE;
    }
    files.sort();
    let mut failed = 0;
    for file in &files {
        let shown = file.strip_prefix(repo_root()).unwrap_or(file).display();
        match std::fs::read(file) {
            Ok(bytes) => match bkbus_json::parse_bytes(&bytes) {
                Ok(_) => println!("ok    {shown}"),
                Err(e) => {
                    println!("FAIL  {shown}: {e}");
                    failed += 1;
                }
            },
            Err(e) => {
                println!("FAIL  {shown}: {e}");
                failed += 1;
            }
        }
    }
    if files.is_empty() {
        eprintln!("xtask vectors: no vector files under {}", dir.display());
        return ExitCode::FAILURE;
    }
    if failed > 0 {
        eprintln!("xtask vectors: {failed} of {} files failed", files.len());
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}

fn collect_json(dir: &Path, out: &mut Vec<PathBuf>) -> std::io::Result<()> {
    for entry in std::fs::read_dir(dir)? {
        let path = entry?.path();
        if path.is_dir() {
            collect_json(&path, out)?;
        } else if path.extension().is_some_and(|e| e == "json") {
            out.push(path);
        }
    }
    Ok(())
}
