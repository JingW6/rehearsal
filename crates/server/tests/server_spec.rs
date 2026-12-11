//! `[Server]` on the real server: the two properties of `spec/tla/Server.tla`, searched
//! by the harness of package 0.3 over a real data folder, with real locks, ports, HTTP and
//! `server.json`. Each first-wording test fails with its switch on and passes with it off
//! (Done when 1: four `up` at once leave one server).
//!
//! Each launcher runs the steps of `rehearsal up` with the crate's own functions: read
//! `server.json`; reuse the server it names if that one answers with its token, or bind;
//! after binding, publish. The servers run in this process, each with the launcher's
//! number as its process id. A crash ends a server without any clean-up, as a killed
//! process would, and its lock goes with it. A process id that `down` signals is
//! delivered here: if one of our servers has it, that server dies.

mod support;

use std::path::PathBuf;

use server::{Bind, Bound, FirstWording, Options, Running, ServerFile};
use spec::server::{Config, Launcher, Observation, Property, System, check};
use support::*;

enum Step {
    Idle,
    /// Read server.json; this is what it said.
    Read(Option<ServerFile>),
    Bound(Box<Bound>),
    Serving(Running),
    Dead,
}

struct Real {
    root: PathBuf,
    flaws: Vec<FirstWording>,
    launchers: Vec<Step>,
}

impl Real {
    fn new(config: &Config, flaws: &[FirstWording]) -> Real {
        Real {
            root: folder("server-spec"),
            flaws: flaws.to_vec(),
            launchers: (0..config.launchers).map(|_| Step::Idle).collect(),
        }
    }

    fn options(&self, p: Launcher) -> Options {
        Options::new(&self.root, VERSION).first_wording(&self.flaws, p as u32)
    }

    fn kill(&mut self, p: Launcher) {
        match std::mem::replace(&mut self.launchers[p], Step::Dead) {
            Step::Bound(bound) => drop(bound),
            Step::Serving(running) => running.crash(),
            other => self.launchers[p] = other,
        }
    }
}

impl Drop for Real {
    fn drop(&mut self) {
        for p in 0..self.launchers.len() {
            self.kill(p);
        }
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

impl System for Real {
    fn up_step(&mut self, p: Launcher) {
        let step = std::mem::replace(&mut self.launchers[p], Step::Dead);
        self.launchers[p] = match step {
            Step::Idle => Step::Read(server::folder::read_server_file(&self.root)),
            Step::Read(seen) => {
                if seen.as_ref().is_some_and(server::client::healthy) {
                    // Reuse: print its URL and stop. The launcher may run `up` again.
                    Step::Idle
                } else {
                    match server::bind(self.options(p)).expect("bind") {
                        Bind::Bound(bound) => Step::Bound(bound),
                        Bind::Held => Step::Idle,
                    }
                }
            }
            Step::Bound(bound) => Step::Serving(bound.publish().expect("publish")),
            Step::Serving(running) if !running.is_running() => Step::Dead,
            other => other,
        };
    }

    fn crash(&mut self, p: Launcher) {
        self.kill(p);
    }

    fn down(&mut self) -> Option<Launcher> {
        let signalled = server::down_as_first_worded(&self.root, &self.flaws);
        let pid = signalled.ok().flatten()? as Launcher;
        // The signal reaches whatever process has that id now. If it is one of ours, it dies.
        if pid < self.launchers.len() {
            self.kill(pid);
        }
        Some(pid)
    }

    fn observe(&self) -> Observation {
        let running = self
            .launchers
            .iter()
            .enumerate()
            .filter(|(_, step)| match step {
                Step::Bound(_) => true,
                Step::Serving(running) => running.is_running(),
                _ => false,
            })
            .map(|(p, _)| p)
            .collect();
        Observation { running }
    }
}

macro_rules! first_wording {
    ($name:ident, $flaw:ident, $property:ident) => {
        #[test]
        fn $name() {
            let config = Config::written();
            let property = [Property::$property];
            let found = check(&config, &property, |c| Real::new(c, &[FirstWording::$flaw]))
                .expect_err(concat!(
                    "with ",
                    stringify!($flaw),
                    " on, the search must break ",
                    stringify!($property)
                ));
            assert_eq!(found.property, stringify!($property), "{found}");
            println!("{found}");

            if let Err(found) = check(&config, &property, |c| Real::new(c, &[])) {
                panic!(
                    "with the switch off, {} must hold:\n{found}",
                    stringify!($property)
                );
            }
        }
    };
}

first_wording!(
    up_that_trusts_server_json_starts_two_servers,
    NoFolderLock,
    OneServer
);
first_wording!(
    down_that_signals_the_recorded_pid_hits_a_stranger,
    DownSignalsPid,
    NoForeignKill
);

#[test]
fn four_launchers_leave_one_server_and_down_signals_nothing() {
    if let Err(found) = check(&Config::fixed(), Property::ALL, |c| Real::new(c, &[])) {
        panic!("the corrected rules must hold on the server:\n{found}");
    }
}
