//! Attachments read by type (sentence 11; design §08 defaults "Scope"): PDF, calendar,
//! CSV and OFX are on; images are off. A file read becomes records of its own, each
//! pointing at the file kept by its hash. A file not read is listed on its record with
//! why, and is not kept.
//!
//! PDF, calendar and OFX go through the file importers of package 1.2, on a copy in the
//! data folder that is removed once read. A CSV has no column mapping here, so it is
//! kept as one document with its text.

use std::fs;
use std::path::Path;

use kernel::nouns::{SourceId, Time, Value};
use sha2::{Digest, Sha256};
use sources::files::envelope::{self, Body, Document, Origin, Record, hex};
use sources::files::{FileSource, Format, Options};

use crate::handoff::METHOD;
use crate::stage::{Raw, Staged};
use crate::{Ingest, Line};

/// One attachment as handed in.
pub(crate) struct Attachment {
    pub name: String,
    pub media_type: String,
    pub data: Vec<u8>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Pdf,
    Calendar,
    Ofx,
    Csv,
    Image,
    Other,
}

fn kind(name: &str, media_type: &str) -> Kind {
    let ext = Path::new(name)
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    let media = media_type.to_ascii_lowercase();
    if media.starts_with("image/")
        || [
            "png", "jpg", "jpeg", "gif", "heic", "heif", "webp", "bmp", "tif", "tiff",
        ]
        .contains(&ext.as_str())
    {
        Kind::Image
    } else if media == "application/pdf" || ext == "pdf" {
        Kind::Pdf
    } else if media == "text/calendar" || ext == "ics" {
        Kind::Calendar
    } else if media.contains("ofx") || media.contains("qfx") || ext == "ofx" || ext == "qfx" {
        Kind::Ofx
    } else if media == "text/csv" || ext == "csv" {
        Kind::Csv
    } else {
        Kind::Other
    }
}

/// Read one attachment of a record that came by `parent`. Returns its entry for the
/// record's `attachments` list, and the records read from it.
pub(crate) fn read(
    ingest: &Ingest,
    parent: &Line,
    a: &Attachment,
    now: Time,
) -> (serde_json::Value, Vec<Staged>) {
    let hash = hex(&Sha256::digest(&a.data));
    let mut entry = serde_json::json!({ "name": a.name, "media_type": a.media_type });
    let not_read = |mut entry: serde_json::Value, why: &str| {
        entry["read"] = false.into();
        entry["why"] = why.into();
        (entry, Vec::new())
    };
    let records = match kind(&a.name, &a.media_type) {
        Kind::Image => return not_read(entry, "images are not read"),
        Kind::Other => return not_read(entry, "this kind of file is not read"),
        Kind::Csv => match String::from_utf8(a.data.clone()) {
            Ok(text) => vec![envelope::envelope(
                Record {
                    source_ts: now,
                    account_id: parent.account_id.clone(),
                    native_id: hash.clone(),
                    edited_at: None,
                    body: Body::Document(Document {
                        sha256: hash.clone(),
                        media_type: "text/csv".into(),
                        title: Some(a.name.clone()),
                        body_text: text,
                        pages: 0,
                    }),
                },
                0,
                &Origin {
                    source: parent.source.clone(),
                    fetched_at: now,
                    raw_ref: format!("blob://{hash}"),
                },
            )],
            Err(_) => return not_read(entry, "it is not text in UTF-8"),
        },
        k => {
            let format = match k {
                Kind::Pdf => Format::Pdf,
                Kind::Calendar => Format::Calendar,
                _ => Format::Ofx,
            };
            match import(ingest, parent, &hash, format, &a.data, now) {
                Ok(events) => events,
                Err(why) => return not_read(entry, &why),
            }
        }
    };
    entry["read"] = true.into();
    entry["raw_ref"] = format!("blob://{hash}").into();
    entry["records"] = records.len().into();
    let children = records
        .into_iter()
        .map(|mut e| {
            let native = format!(
                "{}#{}#{}",
                parent.native_id,
                a.name,
                crate::stage::first_line(&e)
                    .map(|l| l.native_id)
                    .unwrap_or_default()
            );
            let line = Line {
                source: parent.source.clone(),
                account_id: parent.account_id.clone(),
                native_id: native,
            };
            e.fields.insert(
                "seen_via".into(),
                Value::Text(serde_json::json!([line]).to_string()),
            );
            e.fields.insert("method".into(), Value::Text(METHOD.into()));
            ingest.staged(e, line, Raw::Bytes(a.data.clone()), false)
        })
        .collect();
    (entry, children)
}

/// Read a file through an importer of package 1.2, from a copy removed once read.
fn import(
    ingest: &Ingest,
    parent: &Line,
    hash: &str,
    format: Format,
    data: &[u8],
    now: Time,
) -> Result<Vec<kernel::nouns::Event>, String> {
    let dir = ingest.db().root().join(".ingest-reading");
    fs::create_dir_all(&dir).map_err(|e| format!("it could not be read: {e}"))?;
    let path = dir.join(hash);
    fs::write(&path, data).map_err(|e| format!("it could not be read: {e}"))?;
    let read = FileSource::new(SourceId::new(parent.source.as_str()), &path, format, now)
        .with_options(Options {
            account: Some(parent.account_id.clone()).filter(|a| !a.is_empty()),
            ..Options::default()
        })
        .import();
    let _ = fs::remove_file(&path);
    match read {
        Ok(import) => Ok(import.events),
        Err(receipt) => Err(format!(
            "it could not be read: {}",
            receipt
                .not_read
                .iter()
                .map(|p| p.why.as_str())
                .collect::<Vec<_>>()
                .join("; ")
        )),
    }
}
