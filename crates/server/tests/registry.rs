//! Builds 9 and Done when 7: three registries, each a list a package adds one module to:
//! HTTP routes, CLI commands, scheduled jobs. Two modules that register the same route,
//! command or job name fail at start, and the message names both.

mod support;

use std::process::ExitCode;

use axum::Json;
use schedule::{JobModule, JobSpec, Stage, cadence};
use server::commands::{Command, CommandModule, Commands, Context};
use server::{Route, RouteModule, Routes, StartError};
use support::*;

fn hello() -> RouteModule {
    RouteModule {
        name: "greeter",
        routes: vec![
            Route::get("/hello/{name}", || async { Json("hello") }),
            Route::post("/hello/{name}", || async { Json("posted") }),
        ],
    }
}

fn names_both(message: &str, what: &str, first: &str, second: &str) {
    assert!(message.contains(what), "{message}");
    assert!(message.contains(&format!("`{first}`")), "{message}");
    assert!(message.contains(&format!("`{second}`")), "{message}");
}

#[test]
fn two_modules_that_register_the_same_route_fail_and_the_message_names_both() {
    let clash = RouteModule {
        name: "imposter",
        routes: vec![Route::get("/hello/{who}", || async { Json("other") })],
    };
    let err = Routes::new(vec![server::core_routes(), hello(), clash])
        .err()
        .expect("the same method and path, spelled with another parameter name");
    names_both(&err.to_string(), "GET /hello/{name}", "greeter", "imposter");

    // A later package cannot take a route the server shell has.
    let status = RouteModule {
        name: "screens",
        routes: vec![Route::get("/status", || async { Json("mine") })],
    };
    let err = Routes::new(vec![server::core_routes(), status])
        .err()
        .unwrap();
    names_both(&err.to_string(), "GET /status", "server", "screens");

    // The same path with another method is not a clash.
    assert!(Routes::new(vec![server::core_routes(), hello()]).is_ok());
}

#[test]
fn a_server_with_a_route_or_job_registered_twice_fails_at_start_and_names_both() {
    let root = folder("dup-start");
    let twice = RouteModule {
        name: "copycat",
        routes: vec![Route::get("/health", || async { Json("me too") })],
    };
    let err =
        match server::bind(options(&root, &clock()).routes(vec![server::core_routes(), twice])) {
            Err(err) => err,
            Ok(_) => panic!("a duplicate route must stop the start"),
        };
    assert!(matches!(err, StartError::Registry(_)), "{err:?}");
    names_both(&err.to_string(), "GET /health", "server", "copycat");

    let job = |module| JobModule {
        name: module,
        jobs: vec![JobSpec {
            name: "consolidate",
            every: cadence::NIGHTLY,
            stage: Stage::Consolidate,
            run: |_| Ok(()),
        }],
    };
    let err = match server::bind(options(&root, &clock()).jobs(vec![job("memory"), job("learn")])) {
        Err(err) => err,
        Ok(_) => panic!("a duplicate job must stop the start"),
    };
    names_both(&err.to_string(), "consolidate", "memory", "learn");
    assert!(server::folder::lock_is_free(&root), "nothing was started");
}

fn ok(_: &Context, _: &[String]) -> ExitCode {
    ExitCode::SUCCESS
}

#[test]
fn two_modules_that_register_the_same_command_fail_and_the_message_names_both() {
    let module = |name, command| CommandModule {
        name,
        commands: vec![Command {
            name: command,
            about: "a command",
            hidden: false,
            run: ok,
        }],
    };
    let err = Commands::new(vec![
        module("ingest", "sync"),
        module("sources-live", "sync"),
    ])
    .expect_err("a command name is registered once");
    names_both(&err.to_string(), "sync", "ingest", "sources-live");

    let commands =
        Commands::new(vec![module("ingest", "sync"), module("ledger", "ledger")]).unwrap();
    assert!(commands.find("sync").is_some());
    assert!(commands.find("ledger").is_some());
    assert!(commands.find("nothing").is_none());
}

#[test]
fn a_route_a_later_package_registers_is_served_beside_the_shells() {
    let root = folder("served");
    let running = start_with(&root, vec![hello()], vec![]);
    let file = running.info().clone();
    assert_eq!(get(&file, "/hello/maya"), (200, "\"hello\"".into()));
    assert_eq!(
        raw(file.port, "POST /hello/maya", &good(&file)),
        (200, "\"posted\"".into())
    );
    assert_eq!(get(&file, "/health").0, 200);
    running.stop();
}
