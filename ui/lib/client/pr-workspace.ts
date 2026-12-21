import type { Project } from "@/lib/config";
import { PrStack, cleanTitle, type Tone } from "@/lib/shared/pr-stack";
import type { RepoPullRequests } from "@/lib/shared/types";

/* Everything the views derive from the loaded GitHub data: one PR stack per project, the latest PRs for the
 * Recent page, and the PR index the Kanban sync uses. Pure logic, no React: build one with the raw data from
 * usePullRequests() and read from it. */

/** "all" or a project id: which projects the Develop page shows. */
export type Scope = "all" | (string & {});

/** One project's share of the loaded PRs. `stack` is null until its repository answers or when it failed. */
export type ProjectPrs = { id: string; project: Project; repo: string; data: RepoPullRequests | null; error: string; stack: PrStack | null };

/** A row in the Recent page's "Latest pull requests". */
export type RecentPr = {
  number: number;
  title: string;
  url: string;
  label: string;
  tone: Tone;
  project: string;
  repo: string;
  projectShort: string;
  /** "you" for my own PRs, otherwise the GitHub login. */
  author: string;
  updatedAt: string;
};

/** An open PR as GitHub reports it. `project` is the project whose stack shows it, or null when no
 *  project's filter matches. `reviewing`: someone else's PR that I reviewed or was asked to review. */
export type CardPr = {
  number: number;
  title: string;
  url: string;
  label: string;
  tone: string;
  project: string | null;
  mine: boolean;
  reviewing: boolean;
  author: string;
};

/** Loaded PRs keyed by "owner/repo#number"; absence only implies closure in a fully fetched repository. */
export type PrIndex = { completeRepos: string[]; prs: Record<string, CardPr>; order: string[] };

export const prKey = (repo: string, number: number) => `${repo.toLowerCase()}#${number}`;

export class PrWorkspace {
  /** One entry per configured project, in config order. */
  readonly groups: readonly ProjectPrs[];
  private readonly byRepo: Record<string, RepoPullRequests>;
  private readonly errors: Record<string, string>;
  private readonly loadedStacks = new Map<string, PrStack>();

  constructor(
    projects: readonly Project[],
    byRepo: Record<string, RepoPullRequests>,
    errors: Record<string, string>,
    visiblePages: Record<string, RepoPullRequests> = byRepo,
  ) {
    const repositories = new Set(projects.flatMap((project) => project.repos.map((repo) => repo.toLowerCase())));
    this.byRepo = Object.fromEntries(Object.entries(byRepo).filter(([repo]) => repositories.has(repo)));
    this.errors = Object.fromEntries(Object.entries(errors).filter(([repo]) => repositories.has(repo)));
    this.groups = projects.flatMap((project) => (project.repos.length ? project.repos : [""]).map((repo) => {
      const key = repo.toLowerCase();
      const id = JSON.stringify([project.id, key]);
      const loaded = byRepo[key];
      const data = visiblePages[key] ?? null;
      const fullStack = loaded ? PrStack.build(loaded.prs, loaded.login, project.match) : undefined;
      if (fullStack) this.loadedStacks.set(id, fullStack);
      const stack = data
        ? PrStack.build(data.prs.filter((pr) => fullStack?.has(pr.number)), data.login)
        : repo ? null : PrStack.build([], "");
      return { id, project, repo, data, error: errors[key] ?? "", stack };
    }));
  }

  /** True once at least one repository answered. */
  get live() {
    return Object.keys(this.byRepo).length > 0;
  }

  /** The error to show when no repository answered at all, or "". */
  get error() {
    return this.live ? "" : (Object.values(this.errors)[0] ?? "");
  }

  /** The groups a scope shows. */
  inScope(scope: Scope) {
    return scope === "all" ? this.groups : this.groups.filter((g) => g.project.id === scope);
  }

  hasLoadedPr(group: ProjectPrs, number: number) {
    return this.loadedStacks.get(group.id)?.has(number) ?? false;
  }

  /** The most recently updated open PRs across every project. A PR shown by two projects counts once. */
  recent(limit = 3): RecentPr[] {
    const seen = new Set<string>();
    const rows: RecentPr[] = [];
    for (const { id, project, repo } of this.groups) {
      const stack = this.loadedStacks.get(id);
      for (const item of stack?.prs.values() ?? []) {
        const key = prKey(repo, item.number);
        if (seen.has(key)) continue;
        seen.add(key);
        const state = stack!.state(item);
        rows.push({
          number: item.number,
          title: cleanTitle(item.title),
          url: item.url,
          label: state.label,
          tone: state.tone,
          project: project.id,
          repo,
          projectShort: project.short,
          author: item.mine ? "you" : item.author,
          updatedAt: item.updatedAt,
        });
      }
    }
    return rows.sort((a, b) => b.updatedAt.localeCompare(a.updatedAt)).slice(0, limit);
  }

  /** Recently updated open PRs for Kanban sync, or null before any repository answered. */
  kanbanIndex(): PrIndex | null {
    const prs: Record<string, CardPr> = {};
    const order: string[] = [];
    for (const { id, project, repo } of this.groups) {
      const stack = this.loadedStacks.get(id);
      if (!stack) continue;
      const reviewing = new Set(this.byRepo[repo.toLowerCase()]?.reviewing ?? []);
      for (const n of stack.order()) {
        const key = prKey(repo, n);
        if (prs[key]) continue;
        const item = stack.get(n)!;
        const state = stack.state(item);
        prs[key] = {
          number: n,
          title: cleanTitle(item.title),
          url: item.url,
          label: state.label,
          tone: state.tone,
          project: project.id,
          mine: item.mine,
          reviewing: !item.mine && reviewing.has(n),
          author: item.author,
        };
        order.push(key);
      }
    }
    /* PRs no project's filter matches still count as open, so cards linked to them are not moved to Done. */
    for (const data of Object.values(this.byRepo)) {
      for (const item of data.prs) {
        prs[prKey(data.repo, item.number)] ??= {
          number: item.number,
          title: cleanTitle(item.title),
          url: item.url,
          label: item.isDraft ? "Draft" : "Open",
          tone: item.isDraft ? "grey" : "blue",
          project: null,
          mine: item.author === data.login,
          reviewing: false,
          author: item.author,
        };
      }
    }
    const completeRepos = Object.values(this.byRepo)
      .filter((data) => data.complete)
      .map((data) => data.repo.toLowerCase());
    return this.live ? { completeRepos, prs, order } : null;
  }
}
