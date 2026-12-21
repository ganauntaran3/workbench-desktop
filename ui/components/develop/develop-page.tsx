"use client";

import { useMemo, useState } from "react";
import type { PrWorkspace } from "@/lib/client/pr-workspace";
import type { Checkpoints } from "@/lib/client/use-checkpoints";
import type { PullRequestPagination } from "@/lib/client/use-pull-requests";
import type { Project } from "@/lib/config";
import type { DevelopSection } from "../shell/views";
import Kanban from "./kanban/kanban";
import ProjectHistory from "./project-history";
import ProjectsSection from "./projects-section";
import ScopeBar from "./scope-bar";
import StackSection from "./stack-section";
import TaskContext from "./task-context";
import type { StackSelection } from "./use-stack-selection";

type Props = {
  workspace: PrWorkspace;
  selection: StackSelection;
  checkpoints: Checkpoints;
  loading: boolean;
  onReload: () => void;
  pagination: PullRequestPagination;
  /** Open a PR in the stack (from a Kanban card) and scroll to it. */
  onOpenPr: (n: number, projectId?: string, repo?: string) => void;
  onJump: (section: DevelopSection) => void;
  onToast: (message: string) => void;
  onProjectsChange: (projects: Project[]) => void;
};

/**
 * Develop: one page with the Kanban board, the PR stack with its task context, the project list, and the
 * project history. The scope bar's project choice applies to every section except the project list.
 */
export default function DevelopPage({
  workspace,
  selection,
  checkpoints,
  loading,
  onReload,
  pagination,
  onOpenPr,
  onJump,
  onToast,
  onProjectsChange,
}: Props) {
  const [taskCounts, setTaskCounts] = useState<Record<string, number>>({});
  const prIndex = useMemo(() => workspace.kanbanIndex(), [workspace]);
  const { scope, pickScope } = selection;

  return (
    <div className="projectsPage">
      <ScopeBar scope={scope} onPick={pickScope} counts={taskCounts} />
      <section id="develop-board" aria-labelledby="board-title">
        <Kanban
          scope={scope}
          prIndex={prIndex}
          onOpenPr={onOpenPr}
          onCounts={setTaskCounts}
          heading={
            <h2 id="board-title" className="pageSection">
              Kanban
            </h2>
          }
        />
      </section>
      <section id="develop-prs" aria-labelledby="prs-title">
        <h2 id="prs-title" className="pageSection">
          Pull requests
        </h2>
        <div className="developPr">
          <StackSection workspace={workspace} selection={selection} loading={loading} onReload={onReload} pagination={pagination} />
          <TaskContext
            group={selection.group}
            selected={selection.selected}
            live={workspace.live}
            checkpoints={checkpoints}
            onToast={onToast}
          />
        </div>
      </section>
      <ProjectsSection
        current={scope}
        onProjectsChange={onProjectsChange}
        onToast={onToast}
        onOpen={(projectId, section) => {
          pickScope(projectId);
          onJump(section);
        }}
      />
      <div id="develop-history">
        <ProjectHistory project={scope} />
      </div>
    </div>
  );
}
