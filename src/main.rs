mod backend;
mod data;
mod integrations;
mod storage;
mod store;

use serde::Serialize;
use serde_json::Value;
use std::{process::Command, sync::Arc};
use store::Settings;
use tauri::{State, Url, WebviewUrl, WebviewWindowBuilder};

#[derive(Serialize)]
struct Failure {
    status: u16,
    message: String,
}

#[tauri::command]
fn workbench_config(state: State<'_, Arc<backend::Backend>>) -> Result<Value, String> {
    let settings = &state.settings;
    let mut config = settings.config.clone();
    let db = settings.db().map_err(|error| format!("{error:#}"))?;
    let name = storage::profile_name(&db).map_err(|error| format!("{error:#}"))?;
    config["projects"] =
        serde_json::json!(storage::projects(&db).map_err(|error| format!("{error:#}"))?);
    if let Some(name) = name {
        config["user"] = serde_json::json!({ "name": name, "greetingName": name });
    }
    Ok(config)
}

#[tauri::command]
fn save_profile(state: State<'_, Arc<backend::Backend>>, name: &str) -> Result<String, String> {
    state
        .settings
        .db()
        .and_then(|db| storage::save_profile_name(&db, name))
        .map_err(|error| format!("{error:#}"))
}

#[tauri::command]
async fn workbench_request(
    state: State<'_, Arc<backend::Backend>>,
    method: String,
    path: String,
    query: Value,
    body: Value,
) -> Result<Value, Failure> {
    let backend = Arc::clone(state.inner());
    tauri::async_runtime::spawn_blocking(move || backend.request(&method, &path, &query, &body))
        .await
        .map_err(|error| Failure {
            status: 500,
            message: error.to_string(),
        })?
        .map_err(|error| Failure {
            status: error
                .downcast_ref::<backend::RequestError>()
                .map_or(500, |error| error.0),
            message: format!("{error:#}"),
        })
}

#[tauri::command]
fn open_external(url: &str) -> Result<(), String> {
    let url = Url::parse(url).map_err(|_| "Invalid link")?;
    if !matches!(url.scheme(), "http" | "https") || url.host().is_none() {
        return Err("Only HTTP and HTTPS links can be opened.".into());
    }
    Command::new("xdg-open")
        .arg(url.as_str())
        .spawn()
        .map(|mut child| {
            std::thread::spawn(move || {
                let _ = child.wait();
            });
        })
        .map_err(|error| error.to_string())
}

fn main() -> anyhow::Result<()> {
    let settings = Settings::load()?;
    storage::import_projects(
        &mut settings.db()?,
        store::array(&settings.config["projects"]),
    )?;
    tauri::Builder::default()
        .manage(Arc::new(backend::Backend::new(settings)))
        .invoke_handler(tauri::generate_handler![
            workbench_config,
            save_profile,
            workbench_request,
            open_external
        ])
        .setup(|app| {
            // Keep the IPC bridge on bundled content (or the configured local Vite origin).
            let base = app.config().build.dev_url.clone();
            WebviewWindowBuilder::new(app, "main", WebviewUrl::App("index.html".into()))
                .title("Workbench")
                .inner_size(1200.0, 820.0)
                .min_inner_size(360.0, 400.0)
                .on_new_window(|_, _| tauri::webview::NewWindowResponse::Deny)
                .on_navigation(move |url| {
                    url.scheme() == "tauri"
                        || (cfg!(debug_assertions)
                            && base
                                .as_ref()
                                .is_some_and(|base| base.origin() == url.origin()))
                })
                .build()?;
            Ok(())
        })
        .run(tauri::generate_context!())?;
    Ok(())
}
