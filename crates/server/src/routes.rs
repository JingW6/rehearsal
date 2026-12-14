//! The registry of HTTP routes, and the server shell's own: `/health`, `/status`,
//! `/shutdown` and `/events`.
//!
//! A package adds one [`RouteModule`] to the list in `crates/cli/src/modules.rs`. A route
//! is its method and path; two modules that register the same one fail at start, and the
//! message names both. Paths that differ only in a parameter's name are the same route.

use std::collections::BTreeMap;

use axum::extract::State;
use axum::handler::Handler;
use axum::http::{Method, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{self, MethodRouter};
use axum::{Json, Router};
use schedule::Duplicate;

use crate::{Shared, events, status};

/// One route: a method, a path, and its handler. Handlers take the server's state with
/// `State<Shared>`.
pub struct Route {
    method: Method,
    path: &'static str,
    handler: MethodRouter<Shared>,
}

impl Route {
    pub fn get<H, T>(path: &'static str, handler: H) -> Route
    where
        H: Handler<T, Shared>,
        T: 'static,
    {
        Route {
            method: Method::GET,
            path,
            handler: routing::get(handler),
        }
    }

    pub fn post<H, T>(path: &'static str, handler: H) -> Route
    where
        H: Handler<T, Shared>,
        T: 'static,
    {
        Route {
            method: Method::POST,
            path,
            handler: routing::post(handler),
        }
    }

    pub fn method(&self) -> &Method {
        &self.method
    }

    pub fn path(&self) -> &'static str {
        self.path
    }
}

/// The routes one package registers.
pub struct RouteModule {
    /// The module's name, as error messages show it.
    pub name: &'static str,
    pub routes: Vec<Route>,
}

/// Every registered route, each registered once.
pub struct Routes {
    list: Vec<Route>,
}

/// `/hello/{name}` and `/hello/{who}` are one path to the router.
fn shape(path: &str) -> String {
    path.split('/')
        .map(|segment| {
            if segment.starts_with('{') {
                "{}"
            } else {
                segment
            }
        })
        .collect::<Vec<_>>()
        .join("/")
}

impl Routes {
    /// The routes of these modules. A method and path registered twice fails, naming
    /// both modules. A path spelled two ways fails too, since the router takes one.
    pub fn new(modules: Vec<RouteModule>) -> Result<Routes, Duplicate> {
        let mut seen: BTreeMap<String, (&'static str, &'static str)> = BTreeMap::new();
        let mut spelled: BTreeMap<String, (&'static str, &'static str)> = BTreeMap::new();
        let mut list = Vec::new();
        for module in modules {
            for route in module.routes {
                let shaped = shape(route.path);
                let key = format!("{} {shaped}", route.method);
                if let Some((first, path)) = seen.get(&key) {
                    return Err(Duplicate {
                        registry: "route",
                        name: format!("{} {path}", route.method),
                        first,
                        second: module.name,
                    });
                }
                if let Some((first, spelling)) = spelled.get(&shaped)
                    && *spelling != route.path
                {
                    return Err(Duplicate {
                        registry: "route path",
                        name: format!("{spelling} (also spelled {})", route.path),
                        first,
                        second: module.name,
                    });
                }
                spelled.entry(shaped).or_insert((module.name, route.path));
                seen.insert(key, (module.name, route.path));
                list.push(route);
            }
        }
        Ok(Routes { list })
    }

    /// The path of every GET route, as registered.
    pub(crate) fn gets(&self) -> Vec<&'static str> {
        self.list
            .iter()
            .filter(|route| route.method == Method::GET)
            .map(|route| route.path)
            .collect()
    }

    /// The router: one entry per path, its methods merged.
    pub(crate) fn router(self) -> Router<Shared> {
        let mut paths: Vec<(&'static str, MethodRouter<Shared>)> = Vec::new();
        for route in self.list {
            match paths.iter_mut().find(|(path, _)| *path == route.path) {
                Some((_, methods)) => {
                    let merged = std::mem::take(methods).merge(route.handler);
                    *methods = merged;
                }
                None => paths.push((route.path, route.handler)),
            }
        }
        paths
            .into_iter()
            .fold(Router::new(), |router, (path, methods)| {
                router.route(path, methods)
            })
    }
}

/// The server shell's routes.
pub fn core_routes() -> RouteModule {
    RouteModule {
        name: "server",
        routes: vec![
            Route::get("/health", health),
            Route::get("/status", status_route),
            Route::post("/shutdown", shutdown),
            Route::get("/events", events::stream),
        ],
    }
}

/// `GET /health`: the server is up. `up` reads this before it reuses a server.
async fn health(State(shared): State<Shared>) -> Json<serde_json::Value> {
    Json(serde_json::json!({
        "version": shared.info().version,
        "data": shared.root().display().to_string(),
    }))
}

/// `GET /status`: what `rehearsal status` prints.
async fn status_route(State(shared): State<Shared>) -> Response {
    let built = tokio::task::spawn_blocking(move || status::of(&shared)).await;
    match built {
        Ok(Ok(status)) => Json(status).into_response(),
        Ok(Err(e)) => (StatusCode::INTERNAL_SERVER_ERROR, e).into_response(),
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()).into_response(),
    }
}

/// `POST /shutdown`: how `rehearsal down` stops the server. It answers, then stops.
async fn shutdown(State(shared): State<Shared>) -> (StatusCode, Json<serde_json::Value>) {
    shared.request_stop();
    (
        StatusCode::ACCEPTED,
        Json(serde_json::json!({ "stopping": true })),
    )
}

pub(crate) async fn not_found(
    State(shared): State<Shared>,
    request: axum::extract::Request,
) -> Response {
    let uri = request.uri();
    let html = request
        .headers()
        .get("accept")
        .and_then(|v| v.to_str().ok())
        .is_some_and(|s| {
            s.split(',')
                .any(|item| item.split(';').next().unwrap_or("").trim() == "text/html")
        });
    let path = uri.path();
    if request.method() == Method::GET
        && html
        && shared.gets().contains(&"/")
        && !["//", "/view/", "/api/", "/export/", "/assets/", "/pixel/"]
            .iter()
            .any(|prefix| path.starts_with(prefix))
    {
        let mut response = crate::screens::page(State(shared), uri.clone()).await;
        if response.status() == StatusCode::OK {
            *response.status_mut() = StatusCode::NOT_FOUND;
        }
        return response;
    }
    (
        StatusCode::NOT_FOUND,
        Json(serde_json::json!({ "error": "no such route" })),
    )
        .into_response()
}
