use crate::{
    backend::RequestError,
    store::{array, text},
};
use anyhow::{Context, Result};
use chrono::{DateTime, NaiveDate, SecondsFormat, TimeDelta, Utc};
use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;

pub fn timestamp() -> String {
    Utc::now().to_rfc3339_opts(SecondsFormat::Millis, true)
}

pub fn profile_name(db: &Connection) -> Result<Option<String>> {
    Ok(db
        .query_row("SELECT name FROM local_profile WHERE id = 1", [], |row| {
            row.get(0)
        })
        .optional()?)
}

pub fn save_profile_name(db: &Connection, name: &str) -> Result<String> {
    let name = name.trim();
    if name.is_empty() || name.chars().count() > 80 || name.chars().any(char::is_control) {
        return Err(RequestError(400, "Enter a name between 1 and 80 characters.".into()).into());
    }
    db.execute("INSERT INTO local_profile VALUES (1, ?) ON CONFLICT(id) DO UPDATE SET name = excluded.name", [name])?;
    Ok(name.to_owned())
}

pub fn projects(db: &Connection) -> Result<Vec<Value>> {
    let mut statement = db.prepare("SELECT data FROM local_projects ORDER BY rowid")?;
    statement
        .query_map([], |row| row.get::<_, String>(0))?
        .map(|row| decode_project(&row?))
        .collect()
}

fn decode_project(data: &str) -> Result<Value> {
    let mut project: Value = serde_json::from_str(data)?;
    if !project["repos"].is_array() {
        let repo = text(&project["repo"]).trim();
        project["repos"] = if repo.is_empty() {
            json!([])
        } else {
            json!([repo])
        };
    }
    if let Some(fields) = project.as_object_mut() {
        fields.remove("repo");
    }
    Ok(project)
}

pub fn project_repos(project: &Value) -> impl Iterator<Item = &str> {
    array(&project["repos"]).iter().filter_map(Value::as_str)
}

pub fn import_projects(db: &mut Connection, legacy: &[Value]) -> Result<()> {
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let exists: bool = tx.query_row("SELECT EXISTS(SELECT 1 FROM local_projects)", [], |row| {
        row.get(0)
    })?;
    if !exists {
        for project in legacy {
            let id = text(&project["id"]);
            let name = text(&project["name"]);
            if id.is_empty() || id == "all" || name.trim().is_empty() {
                return Err(RequestError(
                    400,
                    "Invalid project in workbench.json. Check the name and ID.".into(),
                )
                .into());
            }
            let mut project = project.clone();
            if !project["short"].is_string() {
                project["short"] = json!(name);
            }
            for key in ["repo", "history", "description", "brief"] {
                if !project[key].is_string() {
                    project[key] = json!("");
                }
            }
            tx.execute(
                "INSERT INTO local_projects (id, data) VALUES (?, ?)",
                params![id, project.to_string()],
            )?;
        }
        if legacy.is_empty() {
            let project = json!({"id":"personal", "name":"Personal", "short":"Personal", "repos":[],
                "history":"", "description":"", "brief":""});
            tx.execute(
                "INSERT INTO local_projects VALUES ('personal', ?)",
                [project.to_string()],
            )?;
        }
    }
    tx.commit()?;
    Ok(())
}

pub fn project(db: &Connection, id: &str) -> Result<Value> {
    let data: String = db
        .query_row(
            "SELECT data FROM local_projects WHERE id = ?",
            [id],
            |row| row.get(0),
        )
        .optional()?
        .ok_or_else(|| RequestError(404, "Unknown project.".into()))?;
    decode_project(&data)
}

pub fn save_project(db: &mut Connection, body: &Value) -> Result<Value> {
    let field = |key: &str, limit: usize| -> Result<&str> {
        let value = text(&body[key]).trim();
        if value.chars().count() > limit {
            return Err(
                RequestError(400, format!("{key} must be at most {limit} characters.")).into(),
            );
        }
        Ok(value)
    };
    let name = field("name", 80)?;
    if name.is_empty() || name.chars().any(char::is_control) {
        return Err(RequestError(400, "Enter a project name.".into()).into());
    }
    let mut repos = Vec::new();
    let entries = body["repos"]
        .as_array()
        .ok_or_else(|| RequestError(400, "Send a list of repositories.".into()))?;
    let mut seen = std::collections::HashSet::new();
    for repo in entries {
        let repo = text(repo).trim();
        if repo.len() > 150 || !crate::integrations::valid_repo(repo) {
            return Err(
                RequestError(400, "Enter each GitHub repository as owner/name.".into()).into(),
            );
        }
        if seen.insert(repo.to_ascii_lowercase()) {
            repos.push(repo);
        }
    }
    let history = field("history", 300)?;
    let filter = field("match", 300)?;
    for pattern in [history, filter] {
        regex::RegexBuilder::new(pattern)
            .case_insensitive(true)
            .build()
            .map_err(|_| RequestError(400, "Enter a valid history or PR filter pattern.".into()))?;
    }
    let short = field("short", 24)?;
    let description = field("description", 1000)?;
    let brief = field("brief", 1000)?;
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let edit_id = body["id"].as_str().filter(|id| !id.is_empty());
    let mut next = if let Some(id) = edit_id {
        project(&tx, id)?
    } else {
        json!({})
    };
    let id = if let Some(id) = edit_id {
        id.to_owned()
    } else {
        let slug = name
            .split(|ch: char| !ch.is_ascii_alphanumeric())
            .filter(|word| !word.is_empty())
            .collect::<Vec<_>>()
            .join("-")
            .to_ascii_lowercase();
        let base = if slug.is_empty() || slug == "all" {
            "project"
        } else {
            &slug
        };
        let mut id = base.to_owned();
        let mut suffix = 2;
        while tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM local_projects WHERE id = ?)",
            [&id],
            |row| row.get::<_, bool>(0),
        )? {
            id = format!("{base}-{suffix}");
            suffix += 1;
        }
        id
    };
    let short = if short.is_empty() {
        name.chars().take(24).collect::<String>()
    } else {
        short.to_owned()
    };
    for (key, value) in [
        ("id", id.as_str()),
        ("name", name),
        ("short", &short),
        ("history", history),
        ("description", description),
        ("brief", brief),
    ] {
        next[key] = json!(value);
    }
    next["repos"] = json!(repos);
    if filter.is_empty() {
        if let Some(data) = next.as_object_mut() {
            data.remove("match");
        }
    } else {
        next["match"] = json!(filter);
    }
    tx.execute("INSERT INTO local_projects (id, data) VALUES (?, ?) ON CONFLICT(id) DO UPDATE SET data = excluded.data", params![id, next.to_string()])?;
    let list = projects(&tx)?;
    tx.commit()?;
    Ok(json!({ "project": next, "projects": list }))
}

fn valid_day(day: &str) -> bool {
    day.len() == 10 && NaiveDate::parse_from_str(day, "%Y-%m-%d").is_ok()
}

pub fn focus_days(db: &Connection, from: &str) -> Result<Value> {
    if !from.is_empty() && !valid_day(from) {
        return Err(RequestError(400, "Invalid focus date.".into()).into());
    }
    let mut statement =
        db.prepare("SELECT date, data FROM focus_days WHERE date >= ? ORDER BY date")?;
    let mut rows = statement.query([from])?;
    let mut days = Map::new();
    while let Some(row) = rows.next()? {
        days.insert(
            row.get(0)?,
            serde_json::from_str(&row.get::<_, String>(1)?)?,
        );
    }
    let empty: bool = db.query_row("SELECT NOT EXISTS(SELECT 1 FROM focus_days)", [], |row| {
        row.get(0)
    })?;
    Ok(json!({ "days": days, "empty": empty }))
}

pub fn save_focus(db: &mut Connection, body: &Value) -> Result<Value> {
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let save = |date: &str, day: &Value, import: bool| -> Result<usize> {
        if !valid_day(date) || !day["focus"].is_array() || !day["dismissed"].is_array() {
            return Err(RequestError(400, "Invalid focus list or date.".into()).into());
        }
        let args = params![date, day.to_string(), timestamp()];
        let sql = if import {
            "INSERT OR IGNORE INTO focus_days VALUES (?, ?, ?)"
        } else {
            "INSERT INTO focus_days VALUES (?, ?, ?) ON CONFLICT(date) DO UPDATE SET data = excluded.data, updated_at = excluded.updated_at"
        };
        Ok(tx.execute(sql, args)?)
    };
    let result = if body["imported"] == true {
        let mut added = 0;
        for (date, day) in body["days"].as_object().context("Invalid focus import")? {
            added += save(date, day, true)?;
        }
        json!({ "added": added })
    } else {
        save(text(&body["date"]), &body["day"], false)?;
        json!({ "ok": true })
    };
    tx.commit()?;
    Ok(result)
}

fn board(db: &Connection) -> Result<(Value, Option<String>)> {
    let row = db
        .query_row(
            "SELECT data, updated_at FROM kanban_board WHERE id = 1",
            [],
            |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)),
        )
        .optional()?;
    match row {
        Some((data, at)) => Ok((serde_json::from_str(&data)?, Some(at))),
        None => Ok((Value::Null, None)),
    }
}

pub fn get_board(db: &Connection) -> Result<Value> {
    let (board, at) = board(db)?;
    Ok(json!({ "board": board, "updatedAt": at }))
}

fn tasks(board: &Value) -> BTreeMap<&str, (&str, &Value)> {
    board["cols"]
        .as_object()
        .into_iter()
        .flatten()
        .flat_map(|(column, tasks)| {
            array(tasks)
                .iter()
                .map(move |task| (text(&task["id"]), (column.as_str(), task)))
        })
        .collect()
}

pub fn save_board(db: &mut Connection, body: &Value) -> Result<Value> {
    let next = &body["board"];
    let cols = next["cols"].as_object();
    let valid = cols
        .zip(next["order"].as_array())
        .is_some_and(|(cols, order)| {
            order
                .iter()
                .all(|column| column.as_str().is_some_and(|key| cols.contains_key(key)))
                && cols.values().all(|cards| {
                    cards.as_array().is_some_and(|cards| {
                        cards
                            .iter()
                            .all(|task| task["id"].is_string() && task["title"].is_string())
                    })
                })
        });
    if !valid {
        return Err(RequestError(400, "Invalid Kanban board.".into()).into());
    }
    let data = next.to_string();
    if data.len() > 1_000_000 {
        return Err(RequestError(413, "The board is too large to save.".into()).into());
    }
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let (before, base) = board(&tx)?;
    if base.as_deref() != body["base"].as_str() {
        return Err(RequestError(
            409,
            "The board changed in another window. Reloaded the latest.".into(),
        )
        .into());
    }
    if before == *next {
        return Ok(json!({ "updatedAt": base, "logged": 0 }));
    }
    let now = Utc::now();
    let next_time = base
        .as_deref()
        .and_then(|at| DateTime::parse_from_rfc3339(at).ok())
        .map_or(now, |at| {
            now.max(at.with_timezone(&Utc) + TimeDelta::milliseconds(1))
        });
    let at = next_time.to_rfc3339_opts(SecondsFormat::Millis, true);
    let old = tasks(&before);
    let new = tasks(next);
    let mut changes = Vec::new();
    if base.is_none() || body["imported"] == true {
        changes.push((
            "all",
            format!("Board saved to the database ({} cards)", new.len()),
        ));
    } else {
        for (id, (column, task)) in &new {
            let project = text(&task["project"]);
            let title = text(&task["title"]);
            match old.get(id) {
                None => changes.push((
                    project,
                    format!("Added \"{title}\" to {}", crate::store::column_name(column)),
                )),
                Some((from, previous)) => {
                    if from != column {
                        changes.push((
                            project,
                            format!(
                                "Moved \"{title}\": {} → {}",
                                crate::store::column_name(from),
                                crate::store::column_name(column)
                            ),
                        ));
                    }
                    if ["title", "priority", "project", "due"]
                        .iter()
                        .any(|key| task[*key] != previous[*key])
                    {
                        changes.push((project, format!("Updated \"{title}\"")));
                    }
                }
            }
        }
        for (id, (column, task)) in old {
            if !new.contains_key(id) {
                changes.push((
                    text(&task["project"]),
                    format!(
                        "Deleted \"{}\" from {}",
                        text(&task["title"]),
                        crate::store::column_name(column)
                    ),
                ));
            }
        }
    }
    tx.execute("INSERT INTO kanban_board VALUES (1, ?, ?) ON CONFLICT(id) DO UPDATE SET data = excluded.data, updated_at = excluded.updated_at", params![data, at])?;
    for (project, line) in &changes {
        tx.execute(
            "INSERT INTO kanban_history (at, project, line) VALUES (?, ?, ?)",
            params![at, project, line],
        )?;
    }
    if !changes.is_empty() {
        let cutoff = (now - TimeDelta::days(365)).to_rfc3339_opts(SecondsFormat::Millis, true);
        tx.execute("DELETE FROM kanban_history WHERE at < ?", [&cutoff])?;
    }
    tx.commit()?;
    Ok(json!({ "updatedAt": at, "logged": changes.len() }))
}

pub fn checkpoints(db: &Connection) -> Result<Value> {
    let mut statement = db.prepare(
        "
        SELECT CAST(pr AS TEXT), note, updated_at FROM pr_checkpoints
        UNION ALL
        SELECT repo || '#' || pr, note, updated_at FROM repo_checkpoints
    ",
    )?;
    let mut rows = statement.query([])?;
    let (mut notes, mut dates) = (Map::new(), Map::new());
    while let Some(row) = rows.next()? {
        let pr: String = row.get(0)?;
        notes.insert(pr.clone(), json!(row.get::<_, String>(1)?));
        dates.insert(pr, json!(row.get::<_, String>(2)?));
    }
    Ok(json!({ "notes": notes, "noteAt": dates }))
}

pub fn save_checkpoint(db: &mut Connection, body: &Value) -> Result<Value> {
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let save = |pr: i64, note: &str, at: &str| -> Result<usize> {
        if pr <= 0 || note.encode_utf16().count() > 20_000 {
            return Err(RequestError(400, "Invalid pull request or note.".into()).into());
        }
        Ok(tx.execute("INSERT INTO pr_checkpoints VALUES (?, ?, ?) ON CONFLICT(pr) DO UPDATE SET note = excluded.note, updated_at = excluded.updated_at WHERE excluded.updated_at >= pr_checkpoints.updated_at", params![pr, note, at])?)
    };
    let result = if body["imported"] == true {
        let mut added = 0;
        for (pr, note) in body["notes"].as_object().into_iter().flatten() {
            if let Some(note) = note.as_str().filter(|note| !note.is_empty()) {
                let at = body["noteAt"][pr]
                    .as_str()
                    .unwrap_or("1970-01-01T00:00:00.000Z");
                added += save(pr.parse()?, note, at)?;
            }
        }
        json!({ "added": added })
    } else {
        let note = body["note"].as_str().context("Note must be text")?;
        let pr = body["pr"].as_i64().unwrap_or(0);
        if let Some(repo) = body["repo"].as_str() {
            if !crate::integrations::valid_repo(repo)
                || pr <= 0
                || note.encode_utf16().count() > 20_000
            {
                return Err(
                    RequestError(400, "Invalid repository, pull request or note.".into()).into(),
                );
            }
            tx.execute(
                "INSERT INTO repo_checkpoints VALUES (?, ?, ?, ?) ON CONFLICT(repo, pr) DO UPDATE SET note = excluded.note, updated_at = excluded.updated_at",
                params![repo.to_ascii_lowercase(), pr, note, timestamp()],
            )?;
        } else {
            save(pr, note, &timestamp())?;
        }
        json!({ "ok": true })
    };
    tx.commit()?;
    Ok(result)
}

pub fn history(db: &Connection, query: &Value, pull_requests: bool) -> Result<Value> {
    let (sql, subject, prefix) = if pull_requests {
        let repo = text(&query["repo"]);
        let (subject, prefix) = match query["number"].as_u64() {
            Some(number) if !repo.is_empty() => (format!("{repo}#{number}"), false),
            _ if !repo.is_empty() => (format!("{repo}#"), true),
            _ => (String::new(), false),
        };
        (
            "SELECT at, pr, line FROM pr_history WHERE ?1 = '' OR (CASE WHEN ?2 THEN substr(pr, 1, length(?1)) ELSE pr END) = ?1 ORDER BY id DESC LIMIT ?3",
            subject,
            prefix,
        )
    } else {
        (
            "SELECT at, project, line FROM kanban_history WHERE (?1 = '' OR project = ?1) AND NOT ?2 ORDER BY id DESC LIMIT ?3",
            text(&query["project"]).to_owned(),
            false,
        )
    };
    let limit = query["limit"].as_i64().unwrap_or(200).clamp(1, 2000);
    let mut statement = db.prepare(sql)?;
    let lines = statement.query_map(params![subject, prefix, limit], |row| {
        Ok(json!({ "at": row.get::<_, String>(0)?, "subject": row.get::<_, String>(1)?, "line": row.get::<_, String>(2)? }))
    })?.collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(json!({ "lines": lines }))
}
