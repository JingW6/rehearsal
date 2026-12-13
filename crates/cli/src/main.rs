//! `rehearsal [--data <folder>] <command> [arguments]`
//!
//! The data folder is `--data`, else `$REHEARSAL_HOME`, else `~/Rehearsal`. Every command
//! comes from the command registry ([`cli::modules::commands`]); two modules that register
//! the same name stop the binary at start, and the message names both.

#![forbid(unsafe_code)]

use std::path::PathBuf;
use std::process::ExitCode;

use server::commands::{Commands, Context};

fn main() -> ExitCode {
    // Package 6.3: a folder's key is kept in this computer's keychain.
    privacy::keys::install();
    let commands = match Commands::new(cli::modules::commands()) {
        Ok(commands) => commands,
        Err(e) => {
            eprintln!("rehearsal: {e}");
            return ExitCode::from(70);
        }
    };

    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let mut data = None;
    while let Some(first) = args.first() {
        if first == "--data" {
            let Some(folder) = args.get(1) else {
                eprintln!("rehearsal: --data needs a folder");
                return ExitCode::from(2);
            };
            data = Some(PathBuf::from(folder));
            args.drain(..2);
        } else if let Some(folder) = first.strip_prefix("--data=") {
            data = Some(PathBuf::from(folder));
            args.remove(0);
        } else {
            break;
        }
    }
    let Some(data) = data.or_else(default_folder) else {
        eprintln!("rehearsal: no data folder; pass --data <folder> or set REHEARSAL_HOME");
        return ExitCode::from(2);
    };
    let data = std::path::absolute(&data).unwrap_or(data);
    let context = Context {
        data,
        version: env!("CARGO_PKG_VERSION"),
    };

    match args.first().map(String::as_str) {
        None | Some("help" | "--help" | "-h") => {
            print!("{}", help(&commands));
            ExitCode::SUCCESS
        }
        Some("--version") => {
            println!("rehearsal {}", context.version);
            ExitCode::SUCCESS
        }
        Some(name) => match commands.find(name) {
            Some(command) => (command.run)(&context, &args[1..]),
            None => {
                eprintln!("rehearsal: there is no command `{name}`. `rehearsal help` lists them.");
                ExitCode::from(2)
            }
        },
    }
}

fn default_folder() -> Option<PathBuf> {
    if let Some(home) = std::env::var_os("REHEARSAL_HOME") {
        return Some(PathBuf::from(home));
    }
    let home = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE"))?;
    Some(PathBuf::from(home).join("Rehearsal"))
}

fn help(commands: &Commands) -> String {
    let mut out = String::from(
        "usage: rehearsal [--data <folder>] <command> [arguments]\n\n\
         The data folder is --data, else $REHEARSAL_HOME, else ~/Rehearsal.\n\nCommands:\n",
    );
    let width = commands.listed().map(|c| c.name.len()).max().unwrap_or(0);
    for command in commands.listed() {
        out.push_str(&format!("  {:width$}  {}\n", command.name, command.about));
    }
    out
}
