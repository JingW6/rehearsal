//! Builds 3 and Done when 3: `down` asks the server to stop over its own port, with the
//! token. Nothing is signalled by process id, name or port. A `server.json` with no lock
//! behind it is stale and is deleted.

mod support;

use std::fs;
use std::io::ErrorKind;
use std::net::TcpListener;

use server::{Down, DownError, ServerFile, folder};
use support::*;

#[test]
fn down_stops_the_server_over_its_own_port_and_the_lock_is_freed() {
    let root = folder("down");
    let running = start(options(&root, &clock()));
    let url = running.info().url.clone();

    assert_eq!(server::down(&root).unwrap(), Down::Stopped { url });
    assert!(
        folder::lock_is_free(&root),
        "down returns once the server is gone"
    );
    assert!(!root.join(folder::SERVER_FILE).exists());
    assert!(!running.is_running());
    assert_eq!(server::down(&root).unwrap(), Down::NotRunning);
}

#[test]
fn down_against_a_stale_server_json_deletes_the_file_and_contacts_nothing() {
    let root = folder("stale");
    // Another program now listens on the port the dead server had.
    let foreign = TcpListener::bind("127.0.0.1:0").unwrap();
    foreign.set_nonblocking(true).unwrap();
    let port = foreign.local_addr().unwrap().port();
    let stale = ServerFile {
        port,
        url: format!("http://127.0.0.1:{port}/"),
        token: "ab".repeat(32),
        version: VERSION.into(),
    };
    fs::write(
        root.join(folder::SERVER_FILE),
        serde_json::to_vec(&stale).unwrap(),
    )
    .unwrap();

    assert_eq!(server::down(&root).unwrap(), Down::Stale);
    assert!(
        !root.join(folder::SERVER_FILE).exists(),
        "the stale file is deleted"
    );
    match foreign.accept() {
        Err(e) if e.kind() == ErrorKind::WouldBlock => {}
        other => panic!("down must not reach the port a stale file names: {other:?}"),
    }
    assert!(folder::lock_is_free(&root));
}

#[test]
fn an_unreadable_server_json_with_no_lock_behind_it_is_stale_too() {
    let root = folder("garbled");
    fs::write(root.join(folder::SERVER_FILE), b"{ not json").unwrap();
    assert_eq!(server::down(&root).unwrap(), Down::Stale);
    assert!(!root.join(folder::SERVER_FILE).exists());
}

#[test]
fn while_the_lock_is_held_and_no_server_json_is_written_down_deletes_nothing() {
    let root = folder("starting");
    let clock = clock();
    let server::Bind::Bound(bound) = server::bind(options(&root, &clock)).unwrap() else {
        panic!("the lock is free")
    };
    // Bound, not yet published: the lock is held, and there is no server.json yet.
    assert_eq!(server::down(&root), Err(DownError::Starting));
    let running = bound.publish().unwrap();
    assert!(running.is_running(), "down left the starting server alone");
    assert!(matches!(server::down(&root).unwrap(), Down::Stopped { .. }));
}

#[test]
fn a_server_that_holds_the_lock_but_refuses_the_token_is_left_alone() {
    let root = folder("wrong-token");
    let running = start(options(&root, &clock()));
    let mut file = running.info().clone();
    file.token = "cd".repeat(32);
    fs::write(
        root.join(folder::SERVER_FILE),
        serde_json::to_vec(&file).unwrap(),
    )
    .unwrap();

    assert!(matches!(server::down(&root), Err(DownError::NoAnswer(_))));
    assert!(running.is_running(), "nothing else stops it");
    assert!(
        root.join(folder::SERVER_FILE).exists(),
        "nothing is deleted under a held lock"
    );
    running.stop();
}
