import { invoke } from "@tauri-apps/api/core";
import { useState } from "react";
import { createRoot } from "react-dom/client";
import "@fontsource-variable/dm-sans/wght.css";
import "@fontsource/ibm-plex-mono/latin-500.css";
import "./styles/tokens.css";
import "./styles/base.css";
import "./styles/shell.css";
import "./styles/recent.css";
import "./styles/develop.css";
import "./styles/kanban.css";
import "./styles/updates.css";
import "./styles/skills.css";
import "./styles/connectors.css";
import "./styles/responsive.css";
import "./styles/profile.css";
import Workbench from "./components/workbench";
import { ProfileSettings, Welcome } from "./components/shell/profile";
import { config, configure, projects, replaceProjects, type Project, type RawConfig } from "./lib/config";
import { STORAGE_KEYS, store } from "./lib/client/browser";
import { openExternal } from "./lib/client/api";

const theme = store.text(STORAGE_KEYS.theme);
document.documentElement.dataset.theme = theme === "light" || theme === "dark"
  ? theme
  : matchMedia("(prefers-color-scheme: dark)").matches ? "dark" : "light";

document.addEventListener("click", (event) => {
  const link = event.target instanceof Element && event.target.closest<HTMLAnchorElement>("a[target='_blank']");
  if (!link || event.defaultPrevented) return;
  event.preventDefault();
  void openExternal(link.href);
});

const root = createRoot(document.getElementById("root")!);

function DesktopWorkbench({ settings }: { settings: Partial<RawConfig> }) {
  const [name, setName] = useState(() => {
    const name = settings.user?.name?.trim() ?? "";
    return name === "Your Name" && settings.user?.greetingName === "there" ? "" : name;
  });
  const [editing, setEditing] = useState(false);
  const [projectList, setProjectList] = useState(projects);

  async function saveProfile(name: string) {
    const saved = await invoke<string>("save_profile", { name });
    Object.assign(config.user, { name: saved, greetingName: saved });
    setName(saved);
    setEditing(false);
  }

  if (!name) return <Welcome onSave={saveProfile} />;
  return (
    <>
      <Workbench
        projectList={projectList}
        onProjectsChange={(next: Project[]) => {
          replaceProjects(next);
          setProjectList(next);
        }}
        onProfileSettings={() => setEditing(true)}
      />
      {editing && <ProfileSettings name={name} onSave={saveProfile} onClose={() => setEditing(false)} />}
    </>
  );
}

invoke<Partial<RawConfig>>("workbench_config")
  .then((settings) => {
    configure(settings);
    root.render(<DesktopWorkbench settings={settings} />);
  })
  .catch((error: unknown) => {
    root.render(<main role="alert">Could not load Workbench: {String(error)}</main>);
  });
