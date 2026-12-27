//! Development tasks for OverlayLock, run as `cargo xtask <command>`.

mod cargo;
mod desktop;
mod dist;
mod icon;
mod imports;
mod start_time;

use std::process::ExitCode;

const USAGE: &str = "Usage: cargo xtask <command>\n\nCommands:\n  dist        install a build into !Distribution\\, or write the release zips (see cargo xtask dist --help)\n  icon        render assets/overlay-lock.ico (see cargo xtask icon --help)\n  start-time  time the start, or run a command, on a private desktop (see cargo xtask start-time --help)";

fn main() -> ExitCode {
    let mut args = std::env::args().skip(1);
    let result = match args.next().as_deref() {
        None | Some("-h" | "--help") => {
            println!("{USAGE}");
            return ExitCode::SUCCESS;
        }
        Some("dist") => dist::run(args).map(|()| 0),
        Some("icon") => icon::run(args).map(|()| 0),
        Some("start-time") => start_time::run(args),
        Some(other) => Err(format!("unknown command '{other}'\n\n{USAGE}")),
    };
    match result {
        Ok(0) => ExitCode::SUCCESS,
        // `ExitCode` holds one byte only, and a Windows exit code has 32 bits.
        Ok(code) => std::process::exit(code.cast_signed()),
        Err(message) => {
            eprintln!("xtask: {message}");
            ExitCode::FAILURE
        }
    }
}
