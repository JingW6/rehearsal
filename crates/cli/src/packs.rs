//! Package 3.6. Send the caller's absolute path so a running server with
//! another working directory installs the right folder.
use serde_json::json;
use server::commands::{Command, CommandModule, Context};
use std::process::ExitCode;

pub fn module() -> CommandModule {
    CommandModule {
        name: "packs",
        commands: vec![Command {
            name: "pack",
            about: "pack add <folder> | remove <pack>   Install, upgrade or archive a pack",
            hidden: false,
            run,
        }],
    }
}

fn run(ctx: &Context, args: &[String]) -> ExitCode {
    let (path, body) = match args {
        [op, folder] if op == "add" => match std::path::absolute(folder) {
            Ok(path) => ("/pack/add", json!({"folder":path})),
            Err(e) => {
                eprintln!("rehearsal pack: {e}");
                return ExitCode::FAILURE;
            }
        },
        [op, pack] if op == "remove" => ("/pack/remove", json!({"pack":pack})),
        _ => {
            eprintln!("usage: rehearsal pack add <folder> | remove <pack>");
            return ExitCode::from(2);
        }
    };
    match crate::intake::post(ctx, path, body) {
        Ok(reply) => {
            let name = reply["pack"].as_str().unwrap_or_default();
            if let Some(hash) = reply["hash"].as_str() {
                println!("Installed {name} · {hash}");
            } else {
                println!("Archived {name}. Open forecasts will still settle.");
            }
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("rehearsal pack: {e}");
            ExitCode::FAILURE
        }
    }
}
