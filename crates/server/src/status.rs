//! `rehearsal status`: whether a server runs for this data folder, its URL and version,
//! the queue, and any paused job.
//!
//! A running server builds it ([`of`]) and serves it at `/status`. With no server,
//! [`offline`] reads the same tables, under the folder lock so no server starts
//! half-way through.

use std::path::Path;

use schedule::{JobTable, QueuedJob, ScheduledJob, scheduled};
use serde::{Deserialize, Serialize};
use store::{Db, OpenError};

use crate::Shared;
use crate::folder::FolderLock;
use crate::settings;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Status {
    /// The data folder.
    pub data: String,
    /// The server running for it, if one answers.
    pub server: Option<ServerInfo>,
    /// Run sets that are not done.
    pub queue: Vec<QueuedJob>,
    /// Scheduled jobs, paused ones included.
    pub schedule: Vec<ScheduledJob>,
    pub settings: SettingsReport,
    /// Said when there is nothing more to show, such as no data folder yet.
    pub note: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ServerInfo {
    pub url: String,
    pub version: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SettingsReport {
    /// The settings in use.
    pub values: serde_json::Value,
    /// What is wrong with `settings.toml`, if anything. The last good settings, or the
    /// defaults, are in use meanwhile.
    pub error: Option<String>,
}

impl Status {
    /// The scheduled jobs that are paused.
    pub fn paused(&self) -> Vec<&ScheduledJob> {
        self.schedule
            .iter()
            .filter(|job| job.state == "paused")
            .collect()
    }

    /// As `rehearsal status` prints it.
    pub fn render(&self) -> String {
        let mut out = String::new();
        match &self.server {
            Some(server) => out.push_str(&format!(
                "Rehearsal {} is running for {} at {}\n",
                server.version, self.data, server.url
            )),
            None => out.push_str(&format!("No server is running for {}.\n", self.data)),
        }
        if let Some(note) = &self.note {
            out.push_str(&format!("{note}\n"));
        }

        if self.queue.is_empty() {
            out.push_str("Queue: nothing queued.\n");
        } else {
            let jobs = if self.queue.len() == 1 { "job" } else { "jobs" };
            out.push_str(&format!("Queue: {} {jobs}\n", self.queue.len()));
            for job in &self.queue {
                out.push_str(&format!(
                    "  {}  {}  seeds: {} queued, {} running, {} done, {} failed\n",
                    job.id, job.state, job.queued, job.running, job.done, job.failed
                ));
            }
        }

        let waiting: Vec<_> = self
            .schedule
            .iter()
            .filter(|j| j.state != "paused")
            .collect();
        if !waiting.is_empty() {
            out.push_str("Scheduled:\n");
            for job in waiting {
                let last = job
                    .last_run_at
                    .map(|t| format!("  last run {t}"))
                    .unwrap_or_default();
                out.push_str(&format!(
                    "  {}  every {}  next {}{last}\n",
                    job.name, job.every, job.next_due
                ));
            }
        }
        let paused = self.paused();
        if !paused.is_empty() {
            out.push_str("Paused, and not run again by itself:\n");
            for job in paused {
                out.push_str(&format!(
                    "  {}  paused after {} failures. Last error: {}\n",
                    job.name,
                    job.fails,
                    job.last_error.as_deref().unwrap_or("none recorded")
                ));
            }
        }
        if let Some(error) = &self.settings.error {
            out.push_str(&format!(
                "Settings: {error}. The last good settings are in use.\n"
            ));
        }
        out
    }
}

/// The status a running server reports.
pub(crate) fn of(shared: &Shared) -> Result<Status, String> {
    let db = shared.db();
    let (values, error) = shared.settings_report();
    Ok(Status {
        data: shared.root().display().to_string(),
        server: Some(ServerInfo {
            url: shared.info().url.clone(),
            version: shared.info().version.clone(),
        }),
        queue: JobTable::new(db).queue().map_err(|e| e.0)?,
        schedule: shared.scheduler().list(db).map_err(|e| e.0)?,
        settings: SettingsReport { values, error },
        note: None,
    })
}

/// The status of a data folder no server answers for. It makes nothing: a folder with no
/// data stays without it.
pub fn offline(root: &Path) -> Result<Status, String> {
    let (values, error) = match settings::read(root) {
        Ok(s) => (serde_json::to_value(s).unwrap_or_default(), None),
        Err(e) => (
            serde_json::to_value(settings::Settings::default()).unwrap_or_default(),
            Some(e),
        ),
    };
    let mut status = Status {
        data: root.display().to_string(),
        server: None,
        queue: Vec::new(),
        schedule: Vec::new(),
        settings: SettingsReport { values, error },
        note: None,
    };
    if !root.join(store::folder::DB_FILE).is_file() {
        status.note = Some("There is no data here yet; `rehearsal up` makes it.".into());
        return Ok(status);
    }
    let Some(_lock) = FolderLock::try_take(root).map_err(|e| e.to_string())? else {
        return Err(format!(
            "a server holds the lock on {} but does not answer; try again in a moment",
            root.display()
        ));
    };
    let db = Db::open(root).map_err(|e: OpenError| e.to_string())?;
    status.queue = JobTable::new(&db).queue().map_err(|e| e.0)?;
    status.schedule = scheduled(&db).map_err(|e| e.0)?;
    Ok(status)
}
