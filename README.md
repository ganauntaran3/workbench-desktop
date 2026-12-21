# Workbench

A personal engineering dashboard for Ubuntu. Tauri runs the React interface
from the web Workbench in a desktop window. SQLite, local files, GitHub, and
Claude integrations are handled by Rust. The installed app serves bundled UI
assets and does not need a local web server.

## Run on Ubuntu 24.04

Install a current stable [Rust toolchain](https://rustup.rs/), Node.js 22.12+
(or 20.19+), and the Tauri build dependencies:

```sh
sudo apt install build-essential pkg-config libwebkit2gtk-4.1-dev libdbus-1-dev
npm ci
npm run dev
```

## Personal configuration

On first launch, Workbench asks what it should call you. It saves your name in
the local SQLite database. Click your initials in the top bar to change it.
An existing name from your local configuration is used until you save a profile.
You do not need an account or a JSON file to set your name.

To add a project, open **Develop → Projects → Add project**. A name is required;
enter a GitHub repository (`owner/name`), or leave it blank. Use **Add
repository** for each additional repo. Each gets its own PR stack inside the project.
Use the full GitHub PR URL when linking a task in a multi-repository project.
The PR stack shows one page of up to 20 open PRs per repository, newest opened
first. Parents still appear before their dependent PRs. Use
**Previous** and **Next** to switch pages; refreshing returns to page 1.
Select a project and use **Edit project** to change it. Saved projects are used immediately and stored in
SQLite. An existing `projects` list in `workbench.json` is imported on first
launch after the update, with the original IDs so tasks stay linked.

For optional journal settings:

Copy `config/workbench.example.json` to `config/workbench.json` and edit it
(remove the example projects if you don't want to import them),
or reuse your web Workbench configuration by setting `WORKBENCH_CONFIG` to its
absolute path. The app reads `.env.local` from the current directory. For an
app-menu installation, put the configuration at
`~/.config/aie-workbench/workbench.json` and set any environment overrides in
your desktop session.

The desktop app uses the same `~/.local/share/aie-workbench` directory as the
web app by default. Set `WORKBENCH_DATA_DIR` if your existing installation uses a
custom directory. No data import is required.

| Page | Features |
| --- | --- |
| Recent | Today's cached agenda, meeting links, yesterday's journal, and daily focus |
| Develop | Project-filtered task board, PR tree and map, checkpoints, and project history |
| Skills | Installed Claude Code skills, categories, and previously recorded usage |
| Updates | Journal calendar, Sync, Draft today, and weekly reports |
| Connectors | On-demand GitHub and Claude connector checks |

`gh`, `claude`, and the daily-update script are optional integrations. Use
`CLAUDE_CONFIG_DIR` or `WORKBENCH_SYNC_SCRIPT` to override their default paths.
Skill usage totals come from existing SQLite records; this build does not
update usage counts from session logs. The [web Workbench fork](https://github.com/ganauntaran3/workbench)
can still be used with the same local data.

## Build and install a local `.deb`

On the Ubuntu machine you want to build for, install `dpkg-dev` in addition to
the build dependencies above. Build from the repository root:

```sh
sudo apt install dpkg-dev
npm ci
sh scripts/build-deb.sh
sudo apt install "./target/deb/workbench_0.2.0_$(dpkg --print-architecture).deb"
```

The script builds a release binary, detects its Ubuntu runtime dependencies,
and writes the package to `target/deb/`. The filename uses the version from
`Cargo.toml`. The package installs the launcher and `/usr/bin/workbench`;
it does not move or overwrite your local data. Build on your Ubuntu release
to avoid requiring newer system libraries than the target machine supplies.
For an upgrade, bump the version in `Cargo.toml` and `tauri.conf.json`, run
`cargo check` to update `Cargo.lock`, then rebuild and install the new `.deb`.
