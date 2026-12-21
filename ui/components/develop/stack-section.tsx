"use client";

import { useMemo, useState } from "react";
import { GitBranch, RefreshCw } from "lucide-react";
import { ago } from "@/lib/shared/format";
import type { PrWorkspace, ProjectPrs } from "@/lib/client/pr-workspace";
import type { PullRequestPagination } from "@/lib/client/use-pull-requests";
import { Segmented } from "../ui/segmented";
import PrMap from "./pr-map";
import PrTree from "./pr-tree";
import type { StackSelection } from "./use-stack-selection";

const STACK_VIEWS = ["Tree", "Map"] as const;

type Props = {
  workspace: PrWorkspace;
  selection: StackSelection;
  loading: boolean;
  onReload: () => void;
  pagination: PullRequestPagination;
};

const repoName = (g: ProjectPrs) => g.repo.split("/")[1] || g.project.name;

/** Open PRs of the projects in scope, as an indented tree or a branch map, with the selected PR's merge order. */
export default function StackSection({ workspace, selection, loading, onReload, pagination }: Props) {
  const [stackView, setStackView] = useState<(typeof STACK_VIEWS)[number]>("Tree");
  const { scope, group, pr, selected, select, setPr } = selection;
  const { live, error } = workspace;

  const shown = useMemo(() => workspace.inScope(scope), [workspace, scope]);
  const one = shown.length === 1 ? shown[0] : null;
  const projectCount = new Set(shown.map((g) => g.project.id)).size;
  const hasRepos = shown.some((g) => g.repo);
  const path = selected && group.stack ? group.stack.ancestry(selected.number) : [];

  return (
    <section className="stackDeck">
      <div className="surface sectionHead stackOverview">
        <div>
          <h2>Pull request stack</h2>
          <p>
            <GitBranch size={14} /> {one ? repoName(one) : projectCount === 1 ? `${shown.length} repositories` : `${projectCount} projects`} <span className="slash">/</span>{" "}
            {summary(workspace, shown, one)}
          </p>
        </div>
        <div className="stackControls">
          <Segmented label="Stack view" compact options={STACK_VIEWS} value={stackView} onChange={setStackView} />
          <button
            className="iconButton"
            onClick={onReload}
            disabled={loading}
            aria-label="Refresh from GitHub"
            title="Refresh from GitHub"
          >
            <RefreshCw size={16} className={loading ? "spin" : undefined} />
          </button>
        </div>
      </div>

      {error && (
        <p className="stackNotice">
          {error}. Check <code>gh auth status</code> on the Connectors page.
        </p>
      )}
      {!hasRepos && <p className="graphEmpty">Add a GitHub repository to see its pull requests.</p>}
      {hasRepos && !live && !error && <p className="graphEmpty">Loading pull requests…</p>}

      {live && shown.map((g) => {
        const key = g.repo.toLowerCase();
        const page = pagination.pageInfo[key];
        const pending = pagination.pending[key];
        const defaultBranch = g.data?.defaultBranch ?? "main";
        return (
          <section key={g.id} className="surface stack stackGroup" aria-label={g.repo || g.project.name}>
            <header className="stackGroupHead">
              <div>
                <h3>{repoName(g)}</h3>
                <p>
                  {g.repo && `${g.project.name} · `}
                  {g.stack ? `${g.stack.size} shown` : g.error ? "unavailable" : "loading…"}
                </p>
                {g.data && (
                  <p className="stackBases">
                    Default branch: <code>{defaultBranch}</code>
                  </p>
                )}
              </div>
            </header>
            <div key={page?.number ?? 1} className={stackView === "Tree" && (!one || page?.paged) ? "stackRepoTree" : undefined}>
              <StackBody group={g} defaultBranch={defaultBranch} view={stackView} selected={g.id === group.id ? pr : null} onSelect={select} />
            </div>
            {g.id === group.id && path.length > 0 && (
              <div className="mergePath" aria-label="Merge order for the selected pull request">
                <span>Merge order</span>
                <ol>
                  {path.map((n) => (
                    <li key={n}>
                      <button onClick={() => setPr(n)} aria-current={n === pr ? "true" : undefined}>#{n}</button>
                    </li>
                  ))}
                </ol>
              </div>
            )}
            {page?.paged && (
              <nav className="stackPagination" aria-label={`Pull request pages for ${g.repo}`}>
                <button className="secondary" disabled={loading || pending || page.number === 1} onClick={() => pagination.previous(g.repo)}>
                  Previous
                </button>
                <span aria-live="polite">Page {page.number}</span>
                <button className="secondary" disabled={loading || pending || !page.hasNext} onClick={() => pagination.next(g.repo)} aria-busy={pending}>
                  {pending ? "Loading…" : "Next"}
                </button>
                {pagination.errors[key] && <p className="stackNotice" role="alert">{pagination.errors[key]}</p>}
              </nav>
            )}
          </section>
        );
      })}

    </section>
  );
}

function StackBody({
  group: g,
  defaultBranch,
  view,
  selected,
  onSelect,
}: {
  group: ProjectPrs;
  defaultBranch: string;
  view: (typeof STACK_VIEWS)[number];
  selected: number | null;
  onSelect: (project: string, n: number) => void;
}) {
  const mapGroups = useMemo(
    () => g.stack ? [{ id: g.id, name: g.project.name, repo: g.repo, stack: g.stack, defaultBranch }] : [],
    [g.id, g.project.name, g.repo, g.stack, defaultBranch],
  );
  const mapSelected = useMemo(() => ({ group: g.id, pr: selected }), [g.id, selected]);
  if (g.error && !g.stack) return <p className="stackNotice">{g.error}</p>;
  if (!g.stack) return <p className="graphEmpty">Loading {repoName(g)}…</p>;
  if (!g.stack.size) return <p className="graphEmpty">No open pull requests in {repoName(g)}.</p>;
  if (view === "Map") return <PrMap groups={mapGroups} selected={mapSelected} onSelect={onSelect} />;
  return <PrTree stack={g.stack} defaultBranch={defaultBranch} selected={selected} onSelect={(n) => onSelect(g.id, n)} />;
}

/** "12 open · 2 base branches · synced 3m ago", or the loading/error state. */
function summary(workspace: PrWorkspace, shown: readonly ProjectPrs[], one: ProjectPrs | null) {
  if (!shown.some((g) => g.repo)) return "No repositories";
  if (!workspace.live) return workspace.error ? "GitHub unavailable" : "Loading from GitHub…";
  const open = shown.reduce((n, g) => n + (g.stack?.size ?? 0), 0);
  const fetched = shown
    .map((g) => g.data?.fetchedAt)
    .filter(Boolean)
    .sort()[0];
  const trunks = one?.stack?.trunks.length;
  return [
    `${open} open`,
    trunks !== undefined && `${trunks} base ${trunks === 1 ? "branch" : "branches"}`,
    fetched && `synced ${ago(fetched)}`,
  ]
    .filter(Boolean)
    .join(" · ");
}
