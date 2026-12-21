"use client";

import { useEffect, useMemo, useState } from "react";
import { PrWorkspace } from "@/lib/client/pr-workspace";
import { useCheckpoints } from "@/lib/client/use-checkpoints";
import { usePullRequests } from "@/lib/client/use-pull-requests";
import type { Project } from "@/lib/config";
import ConnectorsPage from "./connectors/connectors-page";
import DevelopPage from "./develop/develop-page";
import { useStackSelection } from "./develop/use-stack-selection";
import RecentPage from "./recent/recent-page";
import Masthead from "./shell/masthead";
import { useView } from "./shell/use-view";
import { VIEWS, isView, type DevelopSection } from "./shell/views";
import SkillsPage from "./skills/skills-page";
import { Toast, useToast } from "./ui/toast";
import UpdatesPage from "./updates/updates-page";

/* The app shell: top navigation, one page at a time, and the toast. It owns the state more than one page
 * reads: the GitHub PR data (Recent, the Kanban sync, the PR stack), the checkpoints, and which PR the
 * Develop page has selected (the Recent page opens PRs there). */

/** Wait before scrolling to a Develop section, so the board can lay out its synced cards first. */
const JUMP_DELAY_MS = 300;

export default function Workbench({
  projectList,
  onProjectsChange,
  onProfileSettings,
}: {
  projectList: readonly Project[];
  onProjectsChange: (projects: Project[]) => void;
  onProfileSettings: () => void;
}) {
  const [view, setView] = useView();
  const [toast, setToast] = useToast();
  const [jumpTo, setJumpTo] = useState<DevelopSection | "">("");
  const { byRepo, visiblePages, errors, loading, pagination, reload } = usePullRequests(projectList);
  const workspace = useMemo(
    () => new PrWorkspace(projectList, byRepo, errors, visiblePages),
    [projectList, byRepo, errors, visiblePages],
  );
  const recentPrs = useMemo(() => workspace.recent(), [workspace]);
  const selection = useStackSelection(workspace, pagination.showPr);
  const checkpoints = useCheckpoints();

  /** Develop holds every section on one page, so links into it scroll to the section they need. */
  function goDevelop(section: DevelopSection) {
    setView("Develop");
    setJumpTo(section);
  }
  function openPr(n: number, projectId?: string, repo?: string) {
    selection.focus(n, projectId, repo);
    goDevelop("develop-prs");
  }

  useEffect(() => {
    if (!jumpTo || view !== "Develop") return;
    const id = jumpTo;
    setJumpTo("");
    setTimeout(
      () => document.getElementById(id)?.scrollIntoView({ behavior: "smooth", block: "start" }),
      JUMP_DELAY_MS,
    );
  }, [jumpTo, view]);

  const intro = VIEWS.find((v) => v.name === view)!.intro;

  return (
    <div className="app">
      <Masthead view={view} onView={setView} onProfileSettings={onProfileSettings} />
      <div className="workspace">
        <main className={view === "Develop" ? "layout single wide" : "layout single"}>
          <div className="main">
            {view !== "Recent" && (
              <div className="pageHead">
                <div>
                  <h1>{view}</h1>
                  <p>{intro}</p>
                </div>
              </div>
            )}
            {view === "Recent" && (
              <RecentPage
                live={workspace.live}
                loading={loading && !workspace.live}
                recentPrs={recentPrs}
                checkpoint={checkpoints.latest}
                onOpenPr={openPr}
                onGo={(name) => {
                  if (name === "Develop") goDevelop("develop-prs");
                  else if (isView(name)) setView(name);
                }}
                onNewTask={() => goDevelop("develop-board")}
                onToast={setToast}
              />
            )}
            {view === "Develop" && (
              <DevelopPage
                workspace={workspace}
                selection={selection}
                checkpoints={checkpoints}
                loading={loading}
                onReload={reload}
                pagination={pagination}
                onOpenPr={openPr}
                onJump={goDevelop}
                onProjectsChange={onProjectsChange}
                onToast={setToast}
              />
            )}
            {view === "Skills" && <SkillsPage onToast={setToast} />}
            {view === "Updates" && <UpdatesPage onToast={setToast} />}
            {view === "Connectors" && <ConnectorsPage onToast={setToast} />}
          </div>
        </main>
      </div>
      <Toast message={toast} />
    </div>
  );
}
