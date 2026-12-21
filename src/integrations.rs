use crate::{
    storage::timestamp,
    store::{Settings, array, text},
};
use anyhow::{Context, Result, bail, ensure};
use rusqlite::{TransactionBehavior, params};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    ffi::OsStr,
    path::Path,
    process::{Command, Output, Stdio},
};

pub fn command(
    program: impl AsRef<OsStr>,
    args: &[&str],
    cwd: Option<&Path>,
    timeout: &str,
) -> Result<Output> {
    let program = program.as_ref();
    let mut command = Command::new("timeout");
    command
        .args(["--kill-after=5s", timeout])
        .arg(program)
        .args(args)
        .stdin(Stdio::null());
    if let Some(cwd) = cwd {
        command.current_dir(cwd);
    }
    command
        .output()
        .with_context(|| format!("Could not run {}", program.to_string_lossy()))
}

pub fn checked(output: Output) -> Result<Vec<u8>> {
    if !output.status.success() {
        let detail = String::from_utf8_lossy(&output.stderr);
        let detail: String = detail.trim().chars().take(500).collect();
        bail!("Command finished with {}. {}", output.status, detail);
    }
    Ok(output.stdout)
}

fn gh_json<T: serde::de::DeserializeOwned>(args: &[&str]) -> Result<T> {
    gh_json_with_timeout(args, "20s")
}

fn gh_json_with_timeout<T: serde::de::DeserializeOwned>(args: &[&str], timeout: &str) -> Result<T> {
    let output = command("gh", args, None, timeout)?;
    if output.status.code() == Some(124) {
        bail!("GitHub did not respond within {timeout}. Try refreshing.");
    }
    Ok(serde_json::from_slice(&checked(output)?)?)
}

pub fn valid_repo(repo: &str) -> bool {
    repo.split_once('/').is_some_and(|(owner, repo)| {
        [owner, repo].iter().all(|part| {
            !part.is_empty()
                && part
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || b"_.-".contains(&byte))
        })
    })
}

fn validate_repo(repo: &str) -> Result<()> {
    ensure!(valid_repo(repo), "Configure a valid GitHub repository.");
    Ok(())
}

pub fn authored_prs(repo: &str) -> Result<Vec<Value>> {
    validate_repo(repo)?;
    gh_json(&[
        "pr",
        "list",
        "-R",
        repo,
        "--state",
        "all",
        "--author",
        "@me",
        "--limit",
        "150",
        "--json",
        "number,title,url,state,createdAt,mergedAt,closedAt,headRefName,baseRefName",
    ])
}

pub fn open_prs(repo: &str, cursor: &str) -> Result<Value> {
    validate_repo(repo)?;
    let involved = |query| {
        gh_json::<Vec<Value>>(&[
            "pr", "list", "-R", repo, "--state", "open", "--limit", "200", "--search", query,
            "--json", "number",
        ])
        .unwrap_or_default()
    };
    let ((login, raw, next_cursor, default_branch), reviewing) =
        std::thread::scope(|scope| -> Result<_> {
            let reviews = cursor.is_empty().then(|| {
                [
                    scope.spawn(|| involved("reviewed-by:@me -author:@me")),
                    scope.spawn(|| involved("review-requested:@me -author:@me")),
                ]
            });
            let page = open_pr_page(repo, cursor)
                .with_context(|| format!("Could not load open PRs for {repo}"))?;
            let reviewing = reviews
                .into_iter()
                .flatten()
                .flat_map(|job| job.join().unwrap())
                .filter_map(|pr| pr["number"].as_u64())
                .collect::<BTreeSet<_>>();
            Ok((page, reviewing))
        })?;
    let prs = raw.iter().map(|pr| json!({
        "number": pr["number"], "title": pr["title"], "url": pr["url"], "head": pr["headRefName"],
        "base": pr["baseRefName"], "author": text(&pr["author"]["login"]), "isDraft": pr["isDraft"] == true,
        "review": text(&pr["reviewDecision"]), "updatedAt": pr["updatedAt"],
        "additions": pr["additions"].as_i64().unwrap_or(0), "deletions": pr["deletions"].as_i64().unwrap_or(0)
    })).collect::<Vec<_>>();
    Ok(
        json!({ "repo": repo, "login": login, "prs": prs, "reviewing": reviewing,
        "hasMore": next_cursor.is_some(), "complete": cursor.is_empty() && next_cursor.is_none(),
        "nextCursor": next_cursor, "defaultBranch": default_branch, "cached": false, "fetchedAt": timestamp() }),
    )
}

fn open_pr_page(
    repo: &str,
    cursor: &str,
) -> Result<(String, Vec<Value>, Option<String>, Option<String>)> {
    const QUERY: &str = "query=query($owner: String!, $name: String!, $cursor: String) {
        viewer { login }
        repository(owner: $owner, name: $name) {
            defaultBranchRef { name }
            pullRequests(states: OPEN, first: 20, after: $cursor, orderBy: {field: CREATED_AT, direction: DESC}) {
                pageInfo { hasNextPage endCursor }
                nodes {
                    number title url headRefName baseRefName author { login }
                    isDraft reviewDecision updatedAt additions deletions
                }
            }
        }
    }";
    let (owner, name) = repo.split_once('/').context("Invalid GitHub repository")?;
    let owner = format!("owner={owner}");
    let name = format!("name={name}");
    let cursor_arg = format!("cursor={cursor}");
    let mut args = vec!["api", "graphql", "-f", &owner, "-f", &name, "-f", QUERY];
    if !cursor.is_empty() {
        args.extend(["-f", &cursor_arg]);
    }
    let response: Value = gh_json_with_timeout(&args, "30s")?;
    ensure!(
        array(&response["errors"]).is_empty(),
        "GitHub returned an incomplete PR page."
    );
    let data = &response["data"];
    let login = data["viewer"]["login"]
        .as_str()
        .context("GitHub did not return your login")?;
    let page = &data["repository"]["pullRequests"];
    let pulls = page["nodes"]
        .as_array()
        .context("GitHub did not return a PR list")?;
    ensure!(
        pulls.iter().all(|pull| pull["number"].is_u64()),
        "GitHub returned a PR without a number."
    );
    let has_more = page["pageInfo"]["hasNextPage"]
        .as_bool()
        .context("GitHub did not return pagination information")?;
    let next = if has_more {
        Some(
            page["pageInfo"]["endCursor"]
                .as_str()
                .filter(|next| !next.is_empty() && *next != cursor)
                .context("GitHub did not return a new PR page cursor. Refresh and try again.")?
                .to_owned(),
        )
    } else {
        None
    };
    let default_branch = data["repository"]["defaultBranchRef"]["name"]
        .as_str()
        .map(str::to_owned);
    Ok((login.to_owned(), pulls.clone(), next, default_branch))
}

fn review_status(pr: &Value) -> &str {
    if pr["isDraft"] == true {
        return "Draft";
    }
    match text(&pr["review"]) {
        "APPROVED" => "Approved",
        "CHANGES_REQUESTED" => "Changes requested",
        "REVIEW_REQUIRED" => "In review",
        _ => "Open",
    }
}

pub fn record_prs(settings: &Settings, repo: &str, result: &Value) -> Result<()> {
    let mut db = settings.db()?;
    let known = {
        let mut statement =
            db.prepare("SELECT number, title, author, status FROM pr_status WHERE repo = ?")?;
        statement
            .query_map([repo], |row| {
                Ok((
                    row.get::<_, i64>(0)?,
                    (
                        row.get::<_, String>(1)?,
                        row.get::<_, String>(2)?,
                        row.get::<_, String>(3)?,
                    ),
                ))
            })?
            .collect::<rusqlite::Result<BTreeMap<_, _>>>()?
    };
    let pulls = array(&result["prs"]);
    let open: BTreeSet<i64> = pulls
        .iter()
        .filter_map(|pr| pr["number"].as_i64())
        .collect();
    let mut finished = Vec::new();
    for (&number, (title, author, status)) in &known {
        if result["complete"] == true
            && !matches!(status.as_str(), "Merged" | "Closed")
            && !open.contains(&number)
        {
            let id = number.to_string();
            let Ok(pr) = gh_json::<Value>(&["pr", "view", &id, "-R", repo, "--json", "state"])
            else {
                continue;
            };
            let next = match text(&pr["state"]) {
                "MERGED" => "Merged",
                "CLOSED" => "Closed",
                _ => continue,
            };
            finished.push((number, title, author, status, next));
        }
    }
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let at = timestamp();
    let save = |number, title: &str, author: &str, status: &str| -> Result<()> {
        tx.execute("INSERT INTO pr_status VALUES (?, ?, ?, ?, ?, ?) ON CONFLICT(repo, number) DO UPDATE SET title = excluded.title, author = excluded.author, status = excluded.status, seen_at = excluded.seen_at", params![repo, number, title, author, status, at])?;
        Ok(())
    };
    let log = |number, title: &str, change: &str| -> Result<()> {
        tx.execute(
            "INSERT INTO pr_history (at, pr, line) VALUES (?, ?, ?)",
            params![
                at,
                format!("{repo}#{number}"),
                format!("#{number} \"{title}\": {change}")
            ],
        )?;
        Ok(())
    };
    for pr in pulls {
        let Some(number) = pr["number"].as_i64() else {
            continue;
        };
        let (title, status) = (text(&pr["title"]), review_status(pr));
        if let Some((_, _, previous)) = known.get(&number) {
            if previous != status {
                log(number, title, &format!("{previous} → {status}"))?;
            }
        } else if !known.is_empty() {
            log(number, title, &format!("Opened ({status})"))?;
        }
        save(number, title, text(&pr["author"]), status)?;
    }
    if known.is_empty() && !pulls.is_empty() {
        tx.execute(
            "INSERT INTO pr_history (at, pr, line) VALUES (?, ?, ?)",
            params![
                at,
                repo,
                format!("Started tracking {} open PRs", pulls.len())
            ],
        )?;
    }
    for (number, title, author, before, after) in finished {
        log(number, title, &format!("{before} → {after}"))?;
        save(number, title, author, after)?;
    }
    tx.commit()?;
    Ok(())
}

pub fn connector_status() -> Result<Vec<(&'static str, &'static str, String)>> {
    let (github, mcp) = std::thread::scope(|scope| {
        let github = scope.spawn(|| {
            command(
                "gh",
                &["auth", "status", "--hostname", "github.com"],
                None,
                "20s",
            )
        });
        let mcp = command("claude", &["mcp", "list"], None, "90s");
        (github.join().unwrap(), mcp)
    });
    let (status, detail) = match github {
        Ok(output) if output.status.success() => ("ok", "Signed in".into()),
        Ok(output) if output.status.code() == Some(127) => ("missing", "gh is not on PATH.".into()),
        Ok(output) if output.status.code() == Some(1) => {
            ("auth", "Sign in with gh auth login".into())
        }
        Ok(output) => ("error", format!("Check failed ({})", output.status)),
        Err(error) => ("error", error.to_string()),
    };
    let mut result = vec![("github", status, detail)];
    let stdout = mcp
        .as_ref()
        .map(|output| String::from_utf8_lossy(&output.stdout))
        .unwrap_or_default();
    for (id, name) in [
        ("google-calendar", "Google Calendar"),
        ("gmail", "Gmail"),
        ("google-drive", "Google Drive"),
    ] {
        let prefix = format!("claude.ai {name}:");
        let status = stdout.lines().find_map(|line| {
            line.trim()
                .strip_prefix(&prefix)?
                .rsplit_once(" - ")
                .map(|(_, status)| status)
        });
        let (status, detail) = if let Some(status) = status {
            let detail = status.trim_start_matches(|ch: char| !ch.is_alphabetic());
            let lower = detail.to_ascii_lowercase();
            let status = if lower.starts_with("connected") {
                "ok"
            } else if lower.contains("auth") {
                "auth"
            } else {
                "error"
            };
            (status, detail.into())
        } else {
            match &mcp {
                Ok(output) if output.status.code() == Some(127) => {
                    ("missing", "Claude CLI is not on PATH.".into())
                }
                Ok(output) if output.status.success() => ("missing", "Not configured.".into()),
                Ok(output) => (
                    "error",
                    format!("Claude CLI check failed ({})", output.status),
                ),
                Err(error) => ("error", error.to_string()),
            }
        };
        result.push((id, status, detail));
    }
    Ok(result)
}
