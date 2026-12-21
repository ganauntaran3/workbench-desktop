"use client";

import { useEffect, useState } from "react";
import { config } from "@/lib/config";
import { STORAGE_KEYS, store } from "@/lib/client/browser";
import type { PrWorkspace, Scope } from "@/lib/client/pr-workspace";

/* What the Develop page is looking at: the project scope (shared by the board, PR stack, and history) and
 * the selected pull request. The scope is saved in this browser; `?project=<id>` in the URL overrides it. */

export type StackSelection = ReturnType<typeof useStackSelection>;

export function useStackSelection(workspace: PrWorkspace, showPr: (repo: string, number: number) => void) {
  const [scope, setScope] = useState<Scope>("all");
  const [groupId, setGroupId] = useState(workspace.groups[0].id);
  const [pr, setPr] = useState<number | null>(null);

  function pickScope(next: Scope) {
    setScope(next);
    store.setText(STORAGE_KEYS.prScope, next);
    if (next !== "all" && group.project.id !== next) setPr(null);
  }

  /** Select a PR inside a project's stack. */
  function select(group: string, n: number) {
    setGroupId(group);
    setPr(n);
  }

  /** Select a PR opened from elsewhere (Recent page, a Kanban card), widening the scope when it hides it. */
  function focus(n: number, project?: string, repo?: string) {
    const candidates = workspace.groups.filter((g) =>
      (!project || g.project.id === project) && (!repo || g.repo.toLowerCase() === repo.toLowerCase()) && workspace.hasLoadedPr(g, n),
    );
    if (new Set(candidates.map((g) => g.repo.toLowerCase())).size !== 1) return;
    const target = candidates.find((g) => g.id === groupId) ?? candidates[0];
    showPr(target.repo, n);
    if (scope !== "all" && scope !== target.project.id) pickScope(target.project.id);
    select(target.id, n);
  }

  useEffect(() => {
    const fromUrl = new URLSearchParams(window.location.search).get("project");
    const saved = config.hasProject(fromUrl) ? fromUrl : store.text(STORAGE_KEYS.prScope);
    if (saved && (saved === "all" || config.hasProject(saved))) pickScope(saved);
  }, []);

  /* Keep a valid selection: a PR inside one of the visible projects, preferring my own. Wait until every
   * visible project has loaded, so the first repository to answer does not win the selection. */
  useEffect(() => {
    const shown = workspace.inScope(scope);
    if (shown.some((g) => !g.stack && !g.error)) return;
    const visible = shown.filter((g) => g.stack?.size);
    if (!visible.length) return;
    const current = visible.find((g) => g.id === groupId);
    if (pr !== null && current?.stack!.has(pr)) return;
    const group = current ?? visible[0];
    const prs = group.stack!.order().map((n) => group.stack!.get(n)!);
    select(group.id, (prs.find((item) => item.mine) ?? prs[0]).number);
  }, [workspace, scope, groupId, pr]);

  const shown = workspace.inScope(scope);
  const group = shown.find((g) => g.id === groupId) ?? shown[0] ?? workspace.groups[0];
  const selected = (group.id === groupId && pr !== null && group.stack?.get(pr)) || null;

  return { scope, pickScope, pr: selected?.number ?? null, setPr, select, focus, group, selected };
}
