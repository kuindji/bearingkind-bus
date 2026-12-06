//! Workspace tasks, run as `cargo xtask <command>`.

use std::process::ExitCode;

const HELP: &str = "\
usage: cargo xtask <command>

commands:
  help      show this text
";

fn main() -> ExitCode {
    match std::env::args().nth(1).as_deref() {
        None | Some("help") => {
            print!("{HELP}");
            ExitCode::SUCCESS
        }
        Some(other) => {
            eprintln!("xtask: unknown command `{other}`\n");
            eprint!("{HELP}");
            ExitCode::from(2)
        }
    }
}
