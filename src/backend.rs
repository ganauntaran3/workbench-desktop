use crate::{
    data, integrations, storage,
    store::{Settings, read_json, text},
};
use anyhow::{Context, Result};
use chrono::{Local, SecondsFormat, TimeDelta, Utc};
use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    env, fmt, fs,
    path::PathBuf,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

#[derive(Debug)]
pub struct RequestError(pub u16, pub String);

impl fmt::Display for RequestError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.1)
    }
}

impl std::error::Error for RequestError {}

type RepoCache = Arc<Mutex<Option<(Instant, Value)>>>;

pub struct Backend {
    pub settings: Arc<Settings>,
    pulls: Mutex<BTreeMap<String, RepoCache>>,
    runs: Arc<Mutex<BTreeSet<String>>>,
    connectors: Mutex<()>,
}

impl Backend {
    pub fn new(settings: Settings) -> Self {
        Self {
            settings: Arc::new(settings),
            pulls: Mutex::default(),
            runs: Arc::default(),
            connectors: Mutex::default(),
        }
    }

    pub fn request(&self, method: &str, path: &str, query: &Value, body: &Value) -> Result<Value> {
        let settings = &self.settings;
        let field = |name: &str| text(&query[name]);
        match (method, path) {
            ("GET", "/api/calendar") => Ok(read_json(&settings.data.join("calendar/events.json"))?
                .unwrap_or_else(|| json!({ "syncedAt": null, "events": [] }))),
            ("POST", "/api/calendar") => {
                let service = env::var("WORKBENCH_SYNC_SERVICE")
                    .unwrap_or_else(|_| "daily-update-sync.service".into());
                integrations::checked(integrations::command(
                    "systemctl",
                    &["--user", "start", "--no-block", "--", &service],
                    None,
                    "10s",
                )?)?;
                Ok(json!({ "started": true }))
            }
            ("GET", "/api/kanban") => storage::get_board(&settings.db()?),
            ("PUT", "/api/kanban") => storage::save_board(&mut settings.db()?, body),
            ("GET", "/api/kanban/history") => storage::history(&settings.db()?, query, false),
            ("GET", "/api/focus") => storage::focus_days(&settings.db()?, field("from")),
            ("PUT", "/api/focus") => storage::save_focus(&mut settings.db()?, body),
            ("GET", "/api/checkpoints") => storage::checkpoints(&settings.db()?),
            ("PUT", "/api/checkpoints") => storage::save_checkpoint(&mut settings.db()?, body),
            ("PUT", "/api/projects") => storage::save_project(&mut settings.db()?, body),
            ("GET", "/api/prs") => self.open_prs(
                field("project"),
                field("repo"),
                field("cursor"),
                query["refresh"] == true,
            ),
            ("GET", "/api/prs/history") => storage::history(&settings.db()?, query, true),
            ("GET", "/api/history") => {
                let project = storage::project(&settings.db()?, field("project"))?;
                data::project_history(settings, &project)
            }
            ("GET", "/api/journal") => Ok(
                json!({ "entries": data::journal(settings)?, "dir": settings.data.join("journal") }),
            ),
            ("GET", "/api/today") => data::today(settings, field("date")),
            ("GET", "/api/links") => data::doc_links(settings),
            ("GET", "/api/skills") => data::skills(
                settings,
                query["name"].as_str().filter(|name| !name.is_empty()),
            ),
            ("GET", "/api/weekly") => data::weekly(settings, field("date")),
            ("POST", "/api/weekly/reveal") => data::reveal(settings, field("date")),
            ("GET", "/api/runs") => self.latest_runs(),
            ("POST", "/api/runs") => self.start_run(field("kind")),
            ("GET", "/api/connectors") => self.connector_payload(false),
            ("POST", "/api/connectors") => self.connector_payload(true),
            _ => Err(RequestError(404, "Unknown Workbench operation.".into()).into()),
        }
    }

    fn open_prs(
        &self,
        id: &str,
        requested_repo: &str,
        cursor: &str,
        refresh: bool,
    ) -> Result<Value> {
        if cursor.len() > 2048 {
            return Err(RequestError(400, "Invalid PR page cursor.".into()).into());
        }
        let project = storage::project(&self.settings.db()?, id)?;
        let mut repos = storage::project_repos(&project);
        let repo = if requested_repo.is_empty() {
            repos.next().filter(|_| repos.next().is_none())
        } else {
            repos.find(|repo| repo.eq_ignore_ascii_case(requested_repo))
        }
        .ok_or_else(|| RequestError(400, "Choose a repository in this project.".into()))?;
        let cache_key = repo.to_ascii_lowercase();
        let ttl = env::var("WORKBENCH_PR_CACHE_SECONDS")
            .ok()
            .and_then(|value| value.parse().ok())
            .unwrap_or(60);
        let repo_cache = self
            .pulls
            .lock()
            .map_err(|_| anyhow::anyhow!("Pull request cache unavailable"))?
            .entry(cache_key)
            .or_default()
            .clone();
        let mut cache = repo_cache
            .lock()
            .map_err(|_| anyhow::anyhow!("Pull request cache unavailable"))?;
        if let Some((_, cached)) = cache.as_ref().filter(|(at, _)| {
            cursor.is_empty() && !refresh && at.elapsed() < Duration::from_secs(ttl)
        }) {
            let mut result = cached.clone();
            result["cached"] = json!(true);
            result["project"] = json!(id);
            return Ok(result);
        }
        let mut result = integrations::open_prs(repo, cursor)
            .map_err(|error| RequestError(502, format!("{error:#}")))?;
        if let Err(error) = integrations::record_prs(&self.settings, repo, &result) {
            eprintln!("Could not save PR status history: {error:#}");
        }
        if cursor.is_empty() {
            *cache = Some((Instant::now(), result.clone()));
        }
        result["project"] = json!(id);
        Ok(result)
    }

    fn latest_runs(&self) -> Result<Value> {
        let db = self.settings.db()?;
        let cutoff =
            (Utc::now() - TimeDelta::minutes(21)).to_rfc3339_opts(SecondsFormat::Millis, true);
        db.execute("UPDATE skill_runs SET status = 'failed', finished_at = ?, summary = 'The run was interrupted.' WHERE status = 'running' AND started_at < ?", params![storage::timestamp(), cutoff])?;
        Ok(
            json!({ "runs": { "sync": latest_run(&db, "sync")?, "daily": latest_run(&db, "daily")?, "weekly": latest_run(&db, "weekly")? } }),
        )
    }

    fn start_run(&self, kind: &str) -> Result<Value> {
        if !matches!(kind, "sync" | "daily" | "weekly") {
            return Err(RequestError(400, "Unknown run.".into()).into());
        }
        let mut in_flight = self
            .runs
            .lock()
            .map_err(|_| anyhow::anyhow!("Run state unavailable"))?;
        if in_flight.contains(kind) {
            return Err(RequestError(409, "It is already running.".into()).into());
        }
        let today = Local::now().date_naive().to_string();
        let (program, args, cwd, period, timeout) = if kind == "weekly" {
            let (start, end) = data::week(&today);
            let report = data::report_file(&self.settings, start, end);
            let dir = report.parent().context("Missing report directory")?;
            fs::create_dir_all(dir)?;
            let dir = dir.canonicalize()?;
            let report = dir.join(report.file_name().context("Missing report filename")?);
            let skill = self
                .settings
                .claude
                .join("skills/weekly-report")
                .canonicalize()
                .context("Install the weekly-report skill first")?;
            let projects = storage::projects(&self.settings.db()?)?;
            let owner = projects
                .iter()
                .flat_map(storage::project_repos)
                .find_map(|repo| repo.split_once('/'))
                .map(|(owner, _)| owner)
                .filter(|owner| {
                    !owner.is_empty()
                        && owner
                            .bytes()
                            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
                })
                .context("Configure a GitHub repository for weekly reports")?;
            let journal = skill.join("scripts/collect_journal.py");
            let github = skill.join("scripts/collect_github_prs.sh");
            let prompt = format!(
                "Read {skill}/SKILL.md and generate a weekly report for {start} to {end}, Sunday through Saturday. \
                 Gather journal and GitHub data with the two allowed commands, keeping data only through {end}. \
                 Use read-only calendar events if available. Fill Issues with draft items from the journal and leave Technology \
                 as '(please insert here)'. Never send email or write to Google Docs or GitHub. Save only to {file}. \
                 Use the template in the skill and finish by stating which journal days are missing.",
                skill = skill.display(),
                file = report.display()
            );
            let journal_cmd = format!(
                "python3 -I '{}' --start-date {start} --end-date {end}",
                quote_path(&journal)?
            );
            let github_cmd = format!("bash '{}' {owner} {start}", quote_path(&github)?);
            let prompt =
                format!("{prompt} Use exactly `{journal_cmd}` and `{github_cmd}` to gather data.");
            let args = vec![
                "-p".into(),
                prompt,
                "--model".into(),
                "sonnet".into(),
                "--permission-mode".into(),
                "dontAsk".into(),
                "--tools".into(),
                "Read,Write,Bash".into(),
                "--allowedTools".into(),
                "Read".into(),
                format!("Bash({journal_cmd})"),
                format!("Bash({github_cmd})"),
                "mcp__claude_ai_Google_Calendar__list_events".into(),
                format!("Edit(/{})", report.display()),
                "--output-format".into(),
                "text".into(),
            ];
            (
                PathBuf::from("claude"),
                args,
                self.settings.cache.join("weekly"),
                format!("{start}..{end}"),
                "15m",
            )
        } else {
            (
                self.settings
                    .sync
                    .canonicalize()
                    .with_context(|| format!("Could not find {}", self.settings.sync.display()))?,
                vec![if kind == "sync" {
                    "pull".into()
                } else {
                    "today".into()
                }],
                self.settings.cache.clone(),
                today,
                "20m",
            )
        };
        fs::create_dir_all(&cwd)?;
        let mut db = self.settings.db()?;
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        if let Some(run) = latest_run(&tx, kind)? {
            let cutoff = Utc::now() - TimeDelta::minutes(21);
            if run["status"] == "running"
                && chrono::DateTime::parse_from_rfc3339(text(&run["startedAt"]))
                    .is_ok_and(|time| time > cutoff)
            {
                return Err(RequestError(409, "It is already running.".into()).into());
            }
        }
        tx.execute(
            "INSERT INTO skill_runs (kind, period, status, started_at) VALUES (?, ?, 'running', ?)",
            params![kind, period, storage::timestamp()],
        )?;
        let id = tx.last_insert_rowid();
        let run = latest_run(&tx, kind)?;
        tx.commit()?;
        in_flight.insert(kind.to_owned());
        let (kind, settings, running) = (
            kind.to_owned(),
            Arc::clone(&self.settings),
            Arc::clone(&self.runs),
        );
        std::thread::spawn(move || {
            let args = args.iter().map(String::as_str).collect::<Vec<_>>();
            let result = integrations::command(program, &args, Some(&cwd), timeout);
            let (status, summary) = match result {
                Ok(output) if output.status.success() => (
                    "done",
                    String::from_utf8_lossy(&output.stdout)
                        .trim()
                        .chars()
                        .take(1500)
                        .collect(),
                ),
                Ok(output) if output.status.code() == Some(75) => {
                    ("busy", "Another sync is already running.".into())
                }
                Ok(output) => (
                    "failed",
                    integrations::checked(output).unwrap_err().to_string(),
                ),
                Err(error) => ("failed", error.to_string()),
            };
            if let Err(error) = settings.db().and_then(|db| {
                Ok(db.execute("UPDATE skill_runs SET status = ?, summary = ?, finished_at = ? WHERE id = ? AND status = 'running'", params![status, summary, storage::timestamp(), id])?)
            }) { eprintln!("Could not record run status: {error:#}"); }
            if let Ok(mut running) = running.lock() {
                running.remove(&kind);
            }
        });
        Ok(json!({ "run": run }))
    }

    fn connector_payload(&self, force: bool) -> Result<Value> {
        let db = self.settings.db()?;
        let minutes = env::var("WORKBENCH_CONNECTOR_CHECK_MINUTES")
            .ok()
            .and_then(|value| value.parse::<i64>().ok())
            .unwrap_or(15)
            .clamp(1, 1440);
        let previous: Option<String> =
            db.query_row("SELECT MAX(checked_at) FROM connector_checks", [], |row| {
                row.get(0)
            })?;
        let stale = previous
            .as_deref()
            .and_then(|previous| chrono::DateTime::parse_from_rfc3339(previous).ok())
            .is_none_or(|at| Utc::now().signed_duration_since(at) >= TimeDelta::minutes(minutes));
        if force || stale {
            if let Ok(_check) = self.connectors.try_lock() {
                let results = integrations::connector_status()?;
                db.execute_batch("BEGIN IMMEDIATE")?;
                for (id, status, detail) in results {
                    db.execute("INSERT INTO connector_checks (connector,status,detail,checked_at) VALUES (?, ?, ?, ?)", params![id, status, detail, storage::timestamp()])?;
                }
                db.execute_batch("DELETE FROM connector_checks WHERE id NOT IN (SELECT id FROM connector_checks ORDER BY id DESC LIMIT 5000); COMMIT;")?;
            }
        }
        let mut connectors = Vec::new();
        for (id, name, used_by) in [
            (
                "google-calendar",
                "Google Calendar",
                &["Agenda", "daily-update sync", "weekly-report"][..],
            ),
            ("gmail", "Gmail", &["weekly-report email"][..]),
            (
                "google-drive",
                "Google Drive",
                &["journal import from Google Docs"][..],
            ),
            (
                "github",
                "GitHub",
                &["Pull requests", "weekly-report", "daily-update"][..],
            ),
        ] {
            let mut stmt = db.prepare("SELECT status, detail, checked_at FROM connector_checks WHERE connector = ? ORDER BY id DESC LIMIT 96")?;
            let mut history = stmt.query_map([id], |row| Ok(json!({ "status": row.get::<_, String>(0)?, "detail": row.get::<_, String>(1)?, "at": row.get::<_, String>(2)? })))?.collect::<rusqlite::Result<Vec<_>>>()?;
            let last = history.first().cloned();
            let since = history
                .iter()
                .take_while(|entry| {
                    last.as_ref()
                        .is_some_and(|last| entry["status"] == last["status"])
                })
                .last()
                .map(|entry| entry["at"].clone());
            let uptime = (!history.is_empty()).then(|| {
                (100.0
                    * history
                        .iter()
                        .filter(|entry| entry["status"] == "ok")
                        .count() as f64
                    / history.len() as f64)
                    .round()
            });
            history.reverse();
            let (provider, probe, connect) = if id == "github" {
                (
                    "gh CLI",
                    json!({ "kind": "gh" }),
                    json!({ "kind": "command", "command": "gh auth login --web", "hint": "Run this in a terminal and finish signing in." }),
                )
            } else {
                (
                    "claude.ai connector",
                    json!({ "kind": "mcp", "server": format!("claude.ai {name}") }),
                    json!({ "kind": "url", "url": "https://claude.ai/settings/connectors", "hint": format!("Connect {name} on claude.ai.") }),
                )
            };
            connectors.push(json!({ "id": id, "name": name, "provider": provider, "usedBy": used_by, "probe": probe, "connect": connect,
                "last": last, "since": since, "uptime": uptime, "history": history }));
        }
        Ok(
            json!({ "connectors": connectors, "checking": self.connectors.try_lock().is_err(), "autoCheckMinutes": minutes }),
        )
    }
}

fn quote_path(path: &std::path::Path) -> Result<String> {
    Ok(path
        .to_str()
        .context("Invalid skill file path")?
        .replace('\'', "'\\''"))
}

fn latest_run(db: &Connection, kind: &str) -> Result<Option<Value>> {
    Ok(db.query_row(
        "SELECT id, kind, period, status, started_at, finished_at, summary FROM skill_runs WHERE kind = ? ORDER BY id DESC LIMIT 1", [kind], |row| {
            Ok(json!({ "id": row.get::<_, i64>(0)?, "kind": row.get::<_, String>(1)?, "period": row.get::<_, String>(2)?,
                "status": row.get::<_, String>(3)?, "startedAt": row.get::<_, String>(4)?,
                "finishedAt": row.get::<_, Option<String>>(5)?, "summary": row.get::<_, String>(6)? }))
        }
    ).optional()?)
}
