//! The data folder's `inbox/` (package 6.2, sentences 8 and 9). A file put there is
//! picked up at the next sync: it becomes an inbox item like any other, and leaves the
//! folder; once imported its bytes are in `blobs/`. The same job tries waiting
//! recordings again and discards items whose proposed route waited 30 days.

use std::fs;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use kernel::nouns::Time;
use schedule::{JobContext, JobModule, JobSpec, Stage, cadence};
use serde::Serialize;
use sources::files::audio::Speech;
use store::Db;

use super::{Arrival, Deps, FOLDER, Inbox, Item, Namer, Place, Way};
use crate::{Hooks, IngestError, Result};

/// A file changed this recently may still be being written: it waits for the next sync.
const SETTLED: Duration = Duration::from_secs(5);

/// What one sweep did.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Swept {
    /// Files taken from the folder.
    pub taken: Vec<Item>,
    /// Recordings transcribed now that the engine could.
    pub transcribed: Vec<Item>,
    /// Items discarded after their proposed route waited 30 days.
    pub expired: Vec<Item>,
}

impl Inbox<'_> {
    /// Take every settled file in `inbox/`. Hidden files, links and folders are left
    /// alone: uploads in progress and held bytes are hidden.
    pub fn sweep(&self, deps: &Deps<'_>, now: Time) -> Result<Vec<Item>> {
        let dir = self.db.root().join(FOLDER);
        let io = |e: std::io::Error| IngestError::Store(format!("inbox: {e}"));
        let Ok(entries) = fs::read_dir(&dir) else {
            return Ok(Vec::new());
        };
        let mut names: Vec<_> = entries
            .flatten()
            .filter(|e| e.file_name().to_str().is_some_and(|n| !n.starts_with('.')))
            .collect();
        names.sort_by_key(|e| e.file_name());
        let mut taken = Vec::new();
        for entry in names {
            let path = entry.path();
            let Ok(meta) = path.symlink_metadata() else {
                continue;
            };
            if !meta.is_file() {
                continue;
            }
            let modified = meta.modified().ok();
            if modified
                .and_then(|m| SystemTime::now().duration_since(m).ok())
                .is_some_and(|age| age < SETTLED)
            {
                continue;
            }
            let bytes = fs::read(&path).map_err(io)?;
            let arrival = Arrival {
                name: entry.file_name().to_string_lossy().into_owned(),
                way: Way::Folder,
                bytes,
                modified: modified
                    .and_then(|m| m.duration_since(UNIX_EPOCH).ok())
                    .and_then(|d| i64::try_from(d.as_secs()).ok())
                    .map(Time),
            };
            let item = self.take(arrival, deps, now)?;
            // Its bytes are held with the item, or kept in `blobs/` with its records.
            fs::remove_file(&path).map_err(io)?;
            taken.push(item);
        }
        Ok(taken)
    }
}

/// What the inbox job needs from the app: the same parts a drop is filed with.
pub trait Wire {
    fn hooks(db: &Db) -> Box<dyn Hooks + '_>;
    fn namer(db: &Db) -> Box<dyn Namer + '_>;
    fn speech(db: &Db) -> Box<dyn Speech>;
    fn place(db: &Db) -> Box<dyn Place + '_>;
}

/// One run: the folder swept, waiting recordings tried, old proposals discarded.
pub fn run<W: Wire>(db: &Db, now: Time) -> Result<Swept> {
    let inbox = Inbox::open(db)?;
    let (hooks, namer, speech, place) = (W::hooks(db), W::namer(db), W::speech(db), W::place(db));
    let deps = Deps {
        hooks: hooks.as_ref(),
        namer: namer.as_ref(),
        speech: speech.as_ref(),
        place: place.as_ref(),
    };
    Ok(Swept {
        taken: inbox.sweep(&deps, now)?,
        transcribed: inbox.retry(&deps, now)?,
        expired: inbox.expire(now)?,
    })
}

fn scheduled<W: Wire>(cx: &JobContext<'_>) -> std::result::Result<(), String> {
    // An error names no file: a file's name can say what is in it.
    run::<W>(cx.db, cx.now).map(|_| ()).map_err(|e| match e {
        IngestError::Store(_) => "the inbox could not be read or written".into(),
        _ => "an inbox item could not be filed".into(),
    })
}

/// The scheduled job `inbox`, in the sync stage, every 30 minutes.
pub fn module<W: Wire>() -> JobModule {
    JobModule {
        name: "inbox",
        jobs: vec![JobSpec {
            name: "inbox",
            every: cadence::EVERY_30_MINUTES,
            stage: Stage::Sync,
            run: scheduled::<W>,
        }],
    }
}
