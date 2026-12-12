//! Package 3.6. The command supplies an absolute folder on this machine.
//! A browser supplies the relative names and bytes of the selected files.
use crate::{Route, RouteModule, Shared, views::Panel, wire};
use anyhow::{Result, ensure};
use axum::{
    Json,
    body::to_bytes,
    extract::{Request, State},
    http::StatusCode,
    response::{IntoResponse, Response},
};
use base64::{Engine, engine::general_purpose::STANDARD};
use intake::packs::{self, Folder};
use kernel::schema::Schema;
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    path::{Path, PathBuf},
    sync::Mutex,
};
use store::Db;

pub fn routes() -> RouteModule {
    RouteModule {
        name: "packs",
        routes: vec![
            Route::post("/pack/add", add),
            Route::post("/pack/remove", remove),
        ],
    }
}

pub fn start(root: &Path) -> Result<()> {
    let db = Db::open(root)?;
    packs::start(&db, wire::packs(root).map_err(anyhow::Error::msg)?)
}

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
enum Add {
    Folder(PathBuf),
    Files(Vec<File>),
}

#[derive(Deserialize)]
struct File {
    path: String,
    data: String,
}

#[derive(Deserialize)]
struct Remove {
    pack: String,
}

async fn add(State(s): State<Shared>, request: Request) -> Response {
    let Ok(body) = to_bytes(request.into_body(), 64 << 20).await else {
        return (
            StatusCode::PAYLOAD_TOO_LARGE,
            Json(json!({"error":"Pack upload exceeds 64 MiB"})),
        )
            .into_response();
    };
    change(s, move |s| {
        let db = s.db();
        let folder = match serde_json::from_slice(&body)? {
            Add::Folder(path) => {
                ensure!(path.is_absolute(), "Select an absolute folder path");
                Folder::copy(db, &path)?
            }
            Add::Files(files) => {
                let mut folder = Folder::new(db)?;
                for file in files {
                    folder.put(&file.path, &STANDARD.decode(file.data)?)?;
                }
                folder
            }
        };
        let installed = wire::packs(s.root()).map_err(anyhow::Error::msg)?;
        let (name, hash) = packs::add(db, folder, &installed)?;
        Ok(json!({"pack":name,"hash":hash}))
    })
    .await
}

async fn remove(State(s): State<Shared>, Json(Remove { pack }): Json<Remove>) -> Response {
    change(s, move |s| {
        let installed = wire::packs(s.root()).map_err(anyhow::Error::msg)?;
        ensure!(
            installed.iter().any(|p| p.manifest.pack == pack),
            "No installed pack named {pack}"
        );
        s.db().archive_pack(&pack, s.now())?;
        Ok(json!({"pack":pack}))
    })
    .await
}

async fn change(
    s: Shared,
    work: impl FnOnce(&Shared) -> Result<Value> + Send + 'static,
) -> Response {
    // The folder and its matching pin must be replaced by one writer at a time.
    static WRITER: Mutex<()> = Mutex::new(());
    let result = tokio::task::spawn_blocking(move || {
        let _guard = WRITER
            .lock()
            .map_err(|_| anyhow::anyhow!("Pack installer unavailable"))?;
        let answer = work(&s)?;
        s.events().publish("intake", json!({}));
        Ok::<_, anyhow::Error>(answer)
    })
    .await;
    match result {
        Ok(Ok(data)) => Json(data).into_response(),
        Ok(Err(e)) => (
            StatusCode::BAD_REQUEST,
            Json(json!({"error":format!("{e:#}")})),
        )
            .into_response(),
        Err(_) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({"error":"Pack installation failed"})),
        )
            .into_response(),
    }
}

pub(crate) fn panel(db: &Db, schema: &Schema) -> Result<Panel<Value>> {
    let items: Vec<_> = packs::list(db, schema)?
        .into_iter()
        .map(|p| {
            let tier_name = match p.tier {
                4 => "Calibrated",
                3 => "Scored here",
                2 => "Runs",
                _ => "Loads",
            };
            let mut row =
                json!({"name":p.name,"detail":p.detail,"tier":p.tier,"tierName":tier_name});
            if !p.version.is_empty() {
                row["version"] = json!(p.version);
            }
            row
        })
        .collect();
    Ok(Panel::ready(json!({"items":items})))
}
