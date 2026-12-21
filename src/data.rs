use crate::{
    backend::RequestError,
    integrations,
    store::{Settings, array, entries, read_text, text},
};
use anyhow::{Context, Result};
use chrono::{DateTime, Datelike, Local, NaiveDate, TimeDelta, Utc};
use regex::{Regex, RegexBuilder};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    io::{BufRead, BufReader},
    path::{Path, PathBuf},
};

fn front_matter(source: &str) -> (BTreeMap<&str, &str>, &str) {
    if let Some((headers, body)) = source
        .strip_prefix("---\n")
        .and_then(|text| text.split_once("\n---\n"))
    {
        let meta = headers
            .lines()
            .filter_map(|line| line.split_once(':'))
            .map(|(key, value)| (key.trim(), value.trim()))
            .collect();
        (meta, body.trim_matches('\n'))
    } else {
        (BTreeMap::new(), source.trim_matches('\n'))
    }
}

pub fn journal(settings: &Settings) -> Result<Vec<Value>> {
    let dir = settings.data.join("journal");
    let mut result = Vec::new();
    for path in entries(&dir)?.into_iter().rev() {
        let Some(date) = path.file_stem().and_then(|value| value.to_str()) else {
            continue;
        };
        if path.extension().is_none_or(|extension| extension != "md")
            || date.len() != 10
            || parse_day(date).is_none()
        {
            continue;
        }
        let Some(source) = read_text(&path)? else {
            continue;
        };
        let (meta, body) = front_matter(&source);
        let refined = read_text(&dir.join("refined").join(format!("{date}.md")))?;
        let refined = refined.as_deref().and_then(|source| {
            let (meta, refined) = front_matter(source);
            let hash = format!("{:x}", Sha256::digest(body));
            (meta.get("hash") == Some(&&hash[..16])).then_some(refined)
        });
        let labels = meta
            .get("labels")
            .unwrap_or(&"")
            .split('|')
            .map(str::trim)
            .filter(|label| !label.is_empty())
            .collect::<Vec<_>>();
        let status = if meta.get("status") == Some(&"draft") {
            "draft"
        } else {
            "final"
        };
        result.push(json!({ "date": date, "labels": labels, "status": status,
            "source": meta.get("source").unwrap_or(&"manual"), "body": body, "refined": refined }));
    }
    Ok(result)
}

pub fn doc_links(settings: &Settings) -> Result<Value> {
    let link = Regex::new(r"\[([^\]\n]+)\]\((https://[^)\s]+)\)")?;
    let hosts = Regex::new(
        r"(?i)^https://(docs\.google\.com|drive\.google\.com|sites\.google\.com|[\w-]+\.gitbook\.io|github\.com|docs\.langchain\.com)/",
    )?;
    let key = Regex::new(r"/d/(?:e/)?([\w-]{20,})")?;
    let mut seen = BTreeSet::new();
    let mut links = Vec::new();
    for entry in journal(settings)? {
        for matched in link.captures_iter(text(&entry["body"])) {
            let title = matched[1].replace(['~', '*', '_', '`'], "");
            let url = &matched[2];
            if title.trim().len() < 4 || !hosts.is_match(url) || url.contains("/pull/") {
                continue;
            }
            let document = key
                .captures(url)
                .and_then(|matched| matched.get(1))
                .map_or_else(
                    || {
                        url.split(['?', '#'])
                            .next()
                            .unwrap_or(url)
                            .trim_end_matches('/')
                    },
                    |matched| matched.as_str(),
                );
            if seen.insert(document.to_owned()) {
                links.push(json!({ "date": entry["date"], "text": title.trim(), "url": url }));
            }
        }
    }
    Ok(json!({ "links": links }))
}

fn parse_day(day: &str) -> Option<NaiveDate> {
    (day.len() == 10).then(|| NaiveDate::parse_from_str(day, "%Y-%m-%d").ok())?
}

fn outline(body: &str) -> Vec<(usize, &str)> {
    body.lines()
        .filter_map(|line| {
            let trimmed = line.trim();
            let bullet = trimmed
                .strip_prefix("- ")
                .or_else(|| trimmed.strip_prefix("* "))
                .or_else(|| trimmed.strip_prefix("+ "))
                .or_else(|| {
                    let (index, content) = trimmed.split_once(". ")?;
                    (!index.is_empty() && index.bytes().all(|byte| byte.is_ascii_digit()))
                        .then_some(content)
                });
            bullet.map(|text| (line.len() - line.trim_start().len(), text))
        })
        .collect()
}

pub fn today(settings: &Settings, date: &str) -> Result<Value> {
    if parse_day(date).is_none() {
        return Err(RequestError(400, "Choose a valid date.".into()).into());
    }
    let previous = journal(settings)?
        .into_iter()
        .find(|entry| text(&entry["date"]) < date && !outline(text(&entry["body"])).is_empty());
    let mut summary = Value::Null;
    if let Some(entry) = previous {
        let rows = outline(
            entry["refined"]
                .as_str()
                .unwrap_or_else(|| text(&entry["body"])),
        );
        let top = rows.iter().map(|(indent, _)| *indent).min().unwrap_or(0);
        let mut highlights: Vec<(&str, Vec<&str>)> = Vec::new();
        let mut follow_ups = Vec::new();
        let follow = Regex::new(
            r"(?i)^(wait(ing)? for|follow[- ]?up|request|lanjut|todo|to do|need to|perlu|plan to|next:|pending|blocked)",
        )?;
        let next = Regex::new(r"(?i)\b(next( step| action)?s?|plan|rencana|besok|todo|to do)\b")?;
        let mut under = None;
        for (indent, line) in rows {
            if indent == top {
                highlights.push((line, Vec::new()));
            } else if let Some((_, children)) = highlights.last_mut() {
                if children.len() < 3 {
                    children.push(line);
                }
            }
            if under.is_some_and(|parent| indent <= parent) {
                under = None;
            }
            if under.is_some() || follow.is_match(line) {
                if follow_ups.len() < 12 && !follow_ups.contains(&line) {
                    follow_ups.push(line);
                }
            } else if line.len() < 40 && next.is_match(line) {
                under = Some(indent);
            }
        }
        let highlights = highlights
            .into_iter()
            .take(5)
            .map(|(text, children)| json!({ "text": text, "children": children }))
            .collect::<Vec<_>>();
        summary = json!({ "date": entry["date"], "labels": entry["labels"], "status": entry["status"],
            "highlights": highlights, "followUps": follow_ups });
    }
    let sessions = sessions(settings, 3)?
        .into_iter()
        .map(|session| {
            json!({
                "id": session.id, "folder": session.folder, "at": session.at, "prompt": session.last
            })
        })
        .collect::<Vec<_>>();
    Ok(json!({ "journal": summary, "sessions": sessions }))
}

fn find_files(dir: &Path, depth: usize, skip: &str) -> Result<Vec<PathBuf>> {
    let mut files = Vec::new();
    for path in entries(dir)? {
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        if name.starts_with('.')
            || ["node_modules", "__pycache__"].contains(&name.as_ref())
            || (!skip.is_empty() && name.contains(skip))
        {
            continue;
        }
        let kind = fs::symlink_metadata(&path)?.file_type();
        if kind.is_dir() && depth > 0 {
            files.extend(find_files(&path, depth - 1, skip)?);
        } else if kind.is_file() {
            files.push(path);
        }
    }
    Ok(files)
}

struct Session {
    id: String,
    folder: String,
    start: String,
    at: String,
    first: String,
    last: String,
    prompts: usize,
}

fn sessions(settings: &Settings, limit: usize) -> Result<Vec<Session>> {
    let dir = settings.claude.join("projects");
    let excluded =
        std::env::var("WORKBENCH_SESSION_EXCLUDE").unwrap_or_else(|_| "cache-daily-update".into());
    let mut paths = find_files(&dir, 1, &excluded)?;
    paths.retain(|path| path.extension().is_some_and(|value| value == "jsonl"));
    let mut paths = paths
        .into_iter()
        .filter_map(|path| Some((path.metadata().ok()?.modified().ok()?, path)))
        .collect::<Vec<_>>();
    paths.sort_by(|a, b| b.0.cmp(&a.0));
    let mut sessions = Vec::new();
    for (_, path) in paths {
        let Ok(file) = fs::File::open(&path) else {
            continue;
        };
        let mut session = Session {
            id: path
                .file_stem()
                .unwrap_or_default()
                .to_string_lossy()
                .into(),
            folder: String::new(),
            start: String::new(),
            at: String::new(),
            first: String::new(),
            last: String::new(),
            prompts: 0,
        };
        for line in BufReader::new(file).lines().map_while(Result::ok) {
            let Ok(row) = serde_json::from_str::<Value>(&line) else {
                continue;
            };
            if row["type"] != "user" || row["isMeta"] == true || row["isSidechain"] == true {
                continue;
            }
            let content = &row["message"]["content"];
            let prompt = content.as_str().or_else(|| {
                array(content)
                    .iter()
                    .find(|entry| entry["type"] == "text")
                    .and_then(|entry| entry["text"].as_str())
            });
            let Some(prompt) = prompt
                .map(str::trim)
                .filter(|prompt| !prompt.is_empty() && !prompt.starts_with('<'))
            else {
                continue;
            };
            let at = text(&row["timestamp"]);
            if DateTime::parse_from_rfc3339(at).is_err() {
                continue;
            }
            let prompt = prompt.chars().take(500).collect::<String>();
            if session.prompts == 0 {
                session.folder = text(&row["cwd"]).to_owned();
                session.start = at.to_owned();
                session.first = prompt.clone();
            }
            session.at = at.to_owned();
            session.last = prompt;
            session.prompts += 1;
        }
        if session.prompts > 0 {
            sessions.push(session);
        }
        if sessions.len() == limit {
            break;
        }
    }
    sessions.sort_by(|a, b| b.at.cmp(&a.at));
    Ok(sessions)
}

pub fn project_history(settings: &Settings, project: &Value) -> Result<Value> {
    let id = text(&project["id"]);
    let pattern = text(&project["history"]);
    let pattern = (!pattern.is_empty())
        .then(|| RegexBuilder::new(pattern).case_insensitive(true).build())
        .transpose()?;
    let window_days = std::env::var("WORKBENCH_HISTORY_DAYS")
        .ok()
        .and_then(|value| value.parse::<i64>().ok())
        .unwrap_or(60)
        .clamp(1, 3650);
    let from = (Local::now().date_naive() - TimeDelta::days(window_days - 1)).to_string();
    let mut days = BTreeMap::<String, Vec<Value>>::new();
    let mut add = |at: &str, item| {
        let date = DateTime::parse_from_rfc3339(at)
            .map(|value| value.with_timezone(&Local).date_naive().to_string())
            .unwrap_or_else(|_| at.to_owned());
        if date >= from {
            days.entry(date).or_default().push(item);
        }
    };
    let mut errors = Vec::new();
    let (mut open, mut merged, mut session_count, mut journal_days) = (0, 0, 0, 0);
    if let Some(pattern) = &pattern {
        for session in sessions(settings, 150)? {
            if [&session.folder, &session.first, &session.last]
                .iter()
                .any(|value| pattern.is_match(value))
                && session.at.as_str() >= from.as_str()
            {
                session_count += 1;
                add(
                    &session.at,
                    json!({ "kind": "session", "at": session.at, "folder": session.folder,
                    "start": session.start, "first": session.first, "last": session.last, "prompts": session.prompts }),
                );
            }
        }
        for entry in journal(settings)? {
            let date = text(&entry["date"]);
            if date < from.as_str() {
                continue;
            }
            let lines = outline(text(&entry["body"]))
                .into_iter()
                .filter_map(|(_, line)| pattern.is_match(line).then_some(line))
                .collect::<Vec<_>>();
            if !lines.is_empty() {
                journal_days += 1;
                add(
                    date,
                    json!({ "kind": "journal", "at": date, "lines": lines }),
                );
            }
        }
    }
    let scope = project["match"]
        .as_str()
        .map(|pattern| RegexBuilder::new(pattern).case_insensitive(true).build())
        .transpose()?;
    for repo in crate::storage::project_repos(project) {
        match integrations::authored_prs(repo) {
            Ok(pulls) => {
                for pr in pulls {
                    if scope.as_ref().is_some_and(|pattern| {
                        !["title", "headRefName", "baseRefName"]
                            .iter()
                            .any(|field| pattern.is_match(text(&pr[*field])))
                    }) {
                        continue;
                    }
                    let is_open = pr["state"] == "OPEN";
                    if is_open {
                        open += 1;
                    }
                    if pr["state"] == "MERGED" && text(&pr["mergedAt"]) >= from.as_str() {
                        merged += 1;
                    }
                    for (field, event) in [
                        ("createdAt", "opened"),
                        ("mergedAt", "merged"),
                        ("closedAt", "closed"),
                    ] {
                        if field == "closedAt" && pr["state"] == "MERGED" {
                            continue;
                        }
                        if let Some(at) = pr[field].as_str().filter(|at| !at.is_empty()) {
                            add(
                                at,
                                json!({ "kind": "pr", "at": at, "event": event, "number": pr["number"], "title": pr["title"], "url": pr["url"], "repo": repo, "open": is_open }),
                            );
                        }
                    }
                }
            }
            Err(error) => errors.push(format!("{repo}: {error:#}")),
        }
    }
    let days = days
        .into_iter()
        .rev()
        .map(|(date, mut items)| {
            items.sort_by(|a, b| text(&b["at"]).cmp(text(&a["at"])));
            json!({ "date": date, "items": items })
        })
        .collect::<Vec<_>>();
    Ok(
        json!({ "project": id, "days": days, "errors": errors, "windowDays": window_days,
        "stats": { "open": open, "merged": merged, "sessions": session_count, "journalDays": journal_days } }),
    )
}

pub fn skills(settings: &Settings, selected: Option<&str>) -> Result<Value> {
    let dir = settings.claude.join("skills");
    let router_text = read_text(&dir.join("skill-router/SKILL.md"))?.unwrap_or_default();
    let category_head = Regex::new(r"^##\s+\d+\.\s+(.+)$")?;
    let mention = Regex::new(r"`([a-z0-9][a-z0-9:_-]*)`")?;
    let (mut category, mut categories) = ("", BTreeMap::new());
    for line in router_text.lines() {
        if let Some(head) = category_head.captures(line).and_then(|head| head.get(1)) {
            category = head.as_str();
        } else if line.starts_with("## ") {
            category = "";
        } else if !category.is_empty() {
            for name in mention
                .captures_iter(line)
                .filter_map(|matched| matched.get(1))
            {
                categories.entry(name.as_str()).or_insert(category);
            }
        }
    }
    let mut skills = Vec::new();
    let db = settings.db()?;
    let mut usage =
        db.prepare("SELECT day, uses FROM skill_usage_daily WHERE skill = ? ORDER BY day")?;
    let today = Local::now().date_naive();
    for path in entries(&dir)? {
        let key = path.file_name().unwrap_or_default().to_string_lossy();
        if key.starts_with('.') || !path.is_dir() {
            continue;
        }
        let file = path.join("SKILL.md");
        let Some(source) = read_text(&file)? else {
            continue;
        };
        let (meta, _) = front_matter(&source);
        let name = meta
            .get("name")
            .filter(|value| !value.is_empty())
            .copied()
            .unwrap_or(&key)
            .trim_matches(['"', '\'']);
        if selected.is_some_and(|selected| selected != name && selected != key) {
            continue;
        }
        let files = find_files(&path, 3, "")?;
        if selected.is_some() {
            let files = files
                .iter()
                .filter_map(|file| file.strip_prefix(&path).ok())
                .take(200)
                .collect::<Vec<_>>();
            return Ok(json!({ "name": name, "path": path, "text": source, "files": files }));
        }
        let usage = usage.query_map([name], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?))
        })?;
        let (mut uses, mut weekly, mut last_used) = (0, [0; 8], None);
        for record in usage {
            let (date, count) = record?;
            uses += count;
            if let Some(date) = parse_day(&date) {
                let delta = (today - date).num_days();
                if (0..56).contains(&delta) {
                    weekly[7 - delta as usize / 7] += count;
                }
                if count > 0 {
                    last_used = Some(format!("{date}T12:00:00"));
                }
            }
        }
        let description = meta.get("description").copied().unwrap_or_default();
        let description = if description.starts_with(['|', '>']) {
            source
                .lines()
                .skip_while(|line| !line.starts_with("description:"))
                .skip(1)
                .take_while(|line| line.starts_with([' ', '\t']))
                .map(str::trim)
                .collect::<Vec<_>>()
                .join(" ")
        } else {
            description.trim_matches(['"', '\'']).to_owned()
        };
        let updated = files
            .iter()
            .filter_map(|file| file.metadata().ok()?.modified().ok())
            .max()
            .map(|time| DateTime::<Utc>::from(time).to_rfc3339());
        let scripts = files
            .iter()
            .filter(|file| {
                file.extension()
                    .and_then(|ext| ext.to_str())
                    .is_some_and(|ext| ["sh", "py", "js", "ts", "mjs"].contains(&ext))
            })
            .count();
        skills.push(json!({ "name": name, "description": description, "category": categories.get(name).or_else(|| categories.get(key.as_ref())).unwrap_or(&"Uncategorized"),
            "path": path, "files": files.len(), "scripts": scripts, "lines": source.lines().count(), "updatedAt": updated,
            "uses": uses, "lastUsed": last_used, "weekly": weekly }));
    }
    if selected.is_some() {
        return Err(RequestError(404, "Skill not found.".into()).into());
    }
    Ok(json!({ "skills": skills, "dir": dir }))
}

pub fn week(date: &str) -> (NaiveDate, NaiveDate) {
    let day = parse_day(date).unwrap_or_else(|| Local::now().date_naive());
    let start = day - TimeDelta::days(day.weekday().num_days_from_sunday().into());
    (start, start + TimeDelta::days(6))
}

pub fn report_file(settings: &Settings, start: NaiveDate, end: NaiveDate) -> PathBuf {
    settings
        .data
        .join("weekly")
        .join(format!("weekly_report_{start}_to_{end}.md"))
}

pub fn weekly(settings: &Settings, date: &str) -> Result<Value> {
    let (start, end) = week(date);
    let file = report_file(settings, start, end);
    let report = read_text(&file)?.map(|body| -> Result<Value> {
        let updated = DateTime::<Utc>::from(file.metadata()?.modified()?);
        Ok(json!({ "start": start.to_string(), "end": end.to_string(), "file": file, "text": body, "updatedAt": updated.to_rfc3339() }))
    }).transpose()?;
    let mut weeks = Vec::new();
    for file in entries(&settings.data.join("weekly"))?.into_iter().rev() {
        let Some((start, end)) = file
            .file_name()
            .and_then(|value| value.to_str())
            .and_then(|name| name.strip_prefix("weekly_report_"))
            .and_then(|name| name.strip_suffix(".md"))
            .and_then(|name| name.split_once("_to_"))
        else {
            continue;
        };
        if parse_day(start).is_some() && parse_day(end).is_some() {
            weeks.push(json!({ "start": start, "end": end }));
        }
    }
    Ok(
        json!({ "week": { "start": start.to_string(), "end": end.to_string() }, "report": report, "weeks": weeks }),
    )
}

pub fn reveal(settings: &Settings, date: &str) -> Result<Value> {
    let (start, end) = week(date);
    let file = report_file(settings, start, end);
    if !file.is_file() {
        return Err(
            RequestError(404, "This week's report has not been generated yet.".into()).into(),
        );
    }
    let dir = file.parent().context("Report directory is missing")?;
    let dir = dir.canonicalize()?;
    integrations::checked(integrations::command(
        "xdg-open",
        &[dir.to_str().context("Invalid report directory")?],
        None,
        "10s",
    )?)?;
    Ok(json!({ "shown": file }))
}
