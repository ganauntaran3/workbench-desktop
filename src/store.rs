use anyhow::{Context, Result};
use rusqlite::Connection;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use std::{
    env, fs, io,
    path::{Path, PathBuf},
    time::Duration,
};

pub struct Settings {
    pub data: PathBuf,
    pub claude: PathBuf,
    pub sync: PathBuf,
    pub cache: PathBuf,
    pub config: Value,
}

fn path_var(name: &str, fallback: PathBuf) -> PathBuf {
    env::var_os(name)
        .filter(|value| !value.is_empty())
        .map_or(fallback, PathBuf::from)
}

impl Settings {
    pub fn load() -> Result<Self> {
        if Path::new(".env.local").exists() {
            dotenvy::from_filename(".env.local")?;
        }
        let home = PathBuf::from(env::var_os("HOME").context("HOME is not set")?);
        let claude = path_var("CLAUDE_CONFIG_DIR", home.join(".claude"));
        let config_home = path_var("XDG_CONFIG_HOME", home.join(".config"));
        let local_config = PathBuf::from("config/workbench.json");
        let config_file = path_var(
            "WORKBENCH_CONFIG",
            if local_config.is_file() {
                local_config
            } else {
                config_home.join("aie-workbench/workbench.json")
            },
        );
        let config = read_json::<Value>(&config_file)?.unwrap_or_else(|| json!({}));
        anyhow::ensure!(
            config.is_object(),
            "{} must contain a JSON object",
            config_file.display()
        );
        Ok(Self {
            data: path_var(
                "WORKBENCH_DATA_DIR",
                home.join(".local/share/aie-workbench"),
            ),
            sync: path_var(
                "WORKBENCH_SYNC_SCRIPT",
                claude.join("skills/daily-update/scripts/scheduled-sync.sh"),
            ),
            cache: home.join(".cache/daily-update"),
            claude,
            config,
        })
    }

    pub fn db(&self) -> Result<Connection> {
        use std::os::unix::fs::DirBuilderExt;
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(&self.data)?;
        let db = Connection::open(self.data.join("workbench.sqlite"))?;
        db.busy_timeout(Duration::from_secs(3))?;
        init_schema(&db)?;
        Ok(db)
    }
}

fn init_schema(db: &Connection) -> Result<()> {
    db.execute_batch("
        CREATE TABLE IF NOT EXISTS focus_days (date TEXT PRIMARY KEY, data TEXT NOT NULL, updated_at TEXT NOT NULL);
        CREATE TABLE IF NOT EXISTS kanban_board (id INTEGER PRIMARY KEY CHECK (id = 1), data TEXT NOT NULL, updated_at TEXT NOT NULL);
        CREATE TABLE IF NOT EXISTS kanban_history (id INTEGER PRIMARY KEY AUTOINCREMENT, at TEXT NOT NULL, project TEXT NOT NULL, line TEXT NOT NULL);
        CREATE TABLE IF NOT EXISTS pr_history (id INTEGER PRIMARY KEY AUTOINCREMENT, at TEXT NOT NULL, pr TEXT NOT NULL, line TEXT NOT NULL);
        CREATE TABLE IF NOT EXISTS pr_status (repo TEXT NOT NULL, number INTEGER NOT NULL, title TEXT NOT NULL, author TEXT NOT NULL, status TEXT NOT NULL, seen_at TEXT NOT NULL, PRIMARY KEY(repo, number));
        CREATE TABLE IF NOT EXISTS pr_checkpoints (pr INTEGER PRIMARY KEY, note TEXT NOT NULL, updated_at TEXT NOT NULL);
        CREATE TABLE IF NOT EXISTS repo_checkpoints (repo TEXT NOT NULL, pr INTEGER NOT NULL, note TEXT NOT NULL, updated_at TEXT NOT NULL, PRIMARY KEY(repo, pr));
        CREATE TABLE IF NOT EXISTS local_profile (id INTEGER PRIMARY KEY CHECK (id = 1), name TEXT NOT NULL);
        CREATE TABLE IF NOT EXISTS local_projects (id TEXT PRIMARY KEY NOT NULL, data TEXT NOT NULL);
        CREATE TABLE IF NOT EXISTS skill_usage_daily (day TEXT NOT NULL, skill TEXT NOT NULL, uses INTEGER NOT NULL, PRIMARY KEY(day, skill));
        CREATE TABLE IF NOT EXISTS connector_checks (id INTEGER PRIMARY KEY, connector TEXT NOT NULL, status TEXT NOT NULL, detail TEXT NOT NULL, checked_at TEXT NOT NULL);
        CREATE TABLE IF NOT EXISTS skill_runs (id INTEGER PRIMARY KEY AUTOINCREMENT, kind TEXT NOT NULL, period TEXT NOT NULL, status TEXT NOT NULL, started_at TEXT NOT NULL, finished_at TEXT, summary TEXT NOT NULL DEFAULT '');
        CREATE INDEX IF NOT EXISTS skill_runs_kind ON skill_runs(kind, id);
        CREATE INDEX IF NOT EXISTS connector_checks_by ON connector_checks(connector, id);
    ")?;
    Ok(())
}

pub fn read_text(path: &Path) -> Result<Option<String>> {
    match fs::read_to_string(path) {
        Ok(text) => Ok(Some(text)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error).with_context(|| path.display().to_string()),
    }
}

pub fn read_json<T: DeserializeOwned>(path: &Path) -> Result<Option<T>> {
    read_text(path)?
        .map(|text| serde_json::from_str(&text).with_context(|| path.display().to_string()))
        .transpose()
}

pub fn array(value: &Value) -> &[Value] {
    value.as_array().map(Vec::as_slice).unwrap_or_default()
}

pub fn text(value: &Value) -> &str {
    value.as_str().unwrap_or_default()
}

pub fn entries(path: &Path) -> Result<Vec<PathBuf>> {
    let mut paths = match fs::read_dir(path) {
        Ok(entries) => entries
            .map(|entry| entry.map(|entry| entry.path()))
            .collect::<io::Result<Vec<_>>>()?,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error).with_context(|| path.display().to_string()),
    };
    paths.sort();
    Ok(paths)
}

pub fn column_name(id: &str) -> &str {
    match id {
        "backlog" => "Backlog",
        "inProgress" => "In progress",
        "inReview" => "In review",
        "done" => "Done",
        _ => id,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{backend::RequestError, storage};

    #[test]
    fn projects_import_once_and_keep_their_ids_when_edited() -> Result<()> {
        let mut db = Connection::open_in_memory()?;
        init_schema(&db)?;
        let existing = json!({"id":"legacy-id","name":"Workbench","repo":"owner/workbench","short":"WB",
            "history":"","description":"","brief":""});
        storage::import_projects(&mut db, &[existing.clone()])?;
        storage::import_projects(&mut db, &[json!({"id":"another-id","name":"Another"})])?;
        let mut expected = existing;
        expected.as_object_mut().unwrap().remove("repo");
        expected["repos"] = json!(["owner/workbench"]);
        assert_eq!(storage::projects(&db)?, [expected]);

        let first = storage::save_project(&mut db, &json!({"name":"My project","repos":[]}))?;
        assert_eq!(first["project"]["id"], "my-project");
        assert_eq!(first["project"]["repos"], json!([]));
        let second = storage::save_project(&mut db, &json!({"name":"My project","repos":[]}))?;
        assert_eq!(second["project"]["id"], "my-project-2");
        assert!(
            storage::save_project(
                &mut db,
                &json!({"id":"legacy-id","name":"Renamed","repos":["owner/api","bad url"]})
            )
            .is_err()
        );
        assert_eq!(storage::project(&db, "legacy-id")?["name"], "Workbench");
        storage::save_project(
            &mut db,
            &json!({"id":"legacy-id","name":"Renamed","repos":["owner/api","owner/sdk","OWNER/API","owner/plugins"]}),
        )?;
        assert_eq!(storage::project(&db, "legacy-id")?["name"], "Renamed");
        assert_eq!(
            storage::project(&db, "legacy-id")?["repos"],
            json!(["owner/api", "owner/sdk", "owner/plugins"])
        );
        assert_eq!(storage::projects(&db)?.len(), 3);
        Ok(())
    }

    #[test]
    fn equal_pr_numbers_keep_separate_repository_checkpoints() -> Result<()> {
        let mut db = Connection::open_in_memory()?;
        init_schema(&db)?;
        for (repo, note) in [("Owner/API", "API note"), ("Owner/SDK", "SDK note")] {
            storage::save_checkpoint(&mut db, &json!({ "repo":repo, "pr":42, "note":note }))?;
        }
        let notes = storage::checkpoints(&db)?;
        assert_eq!(notes["notes"]["owner/api#42"], "API note");
        assert_eq!(notes["notes"]["owner/sdk#42"], "SDK note");
        Ok(())
    }

    #[test]
    fn profile_can_be_created_and_renamed() -> Result<()> {
        let db = Connection::open_in_memory()?;
        init_schema(&db)?;
        assert_eq!(storage::profile_name(&db)?, None);
        assert_eq!(storage::save_profile_name(&db, "  Gana  ")?, "Gana");
        assert!(storage::save_profile_name(&db, "  ").is_err());
        assert_eq!(storage::profile_name(&db)?.as_deref(), Some("Gana"));
        storage::save_profile_name(&db, "Ada")?;
        assert_eq!(storage::profile_name(&db)?.as_deref(), Some("Ada"));
        Ok(())
    }

    #[test]
    fn desktop_board_updates_preserve_web_data_and_reject_stale_writes() -> Result<()> {
        let mut db = Connection::open_in_memory()?;
        init_schema(&db)?;
        let task = json!({"id":"pr-12","title":"Fix","priority":"medium","project":"core",
            "auto":"pr","pr":{"repo":"owner/repo","number":12}});
        let initial = json!({"order":["backlog","done"],"cols":{"backlog":[task],"done":[]},
            "dismissed":["owner/repo#10"]});
        db.execute(
            "INSERT INTO kanban_board VALUES (1, ?, 'previous')",
            [initial.to_string()],
        )?;
        assert_eq!(storage::get_board(&db)?["board"], initial);

        let mut next = initial.clone();
        next["cols"] = json!({"backlog":[],"done":[task]});
        storage::save_board(&mut db, &json!({"board": next, "base": "previous"}))?;
        let error = storage::save_board(&mut db, &json!({"board": initial, "base": "previous"}))
            .unwrap_err();
        assert_eq!(
            error.downcast_ref::<RequestError>().map(|error| error.0),
            Some(409)
        );
        assert_eq!(storage::get_board(&db)?["board"], next);
        let history = storage::history(&db, &json!({"project":"core"}), false)?;
        assert_eq!(history["lines"][0]["line"], "Moved \"Fix\": Backlog → Done");
        Ok(())
    }

    #[test]
    fn focus_import_keeps_existing_web_day() -> Result<()> {
        let mut db = Connection::open_in_memory()?;
        init_schema(&db)?;
        let date = "2026-12-10";
        let existing = json!({"focus":[{"id":"pr","text":"Review","done":false,"source":"pr","link":{"pr":12}}],
            "dismissed":["old"]});
        db.execute(
            "INSERT INTO focus_days VALUES (?, ?, 'previous')",
            [date, &existing.to_string()],
        )?;
        let imported = json!({"days":{(date):{"focus":[],"dismissed":[]}},"imported":true});
        assert_eq!(storage::save_focus(&mut db, &imported)?["added"], 0);
        assert_eq!(storage::focus_days(&db, date)?["days"][date], existing);
        Ok(())
    }
}
