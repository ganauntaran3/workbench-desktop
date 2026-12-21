"use client";

import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import type { Project } from "@/lib/config";
import type { RepoPullRequests } from "@/lib/shared/types";
import { api, messageOf } from "./api";

type PageInfo = { number: number; hasNext: boolean; paged: boolean };

export type PullRequestPagination = {
  pending: Readonly<Record<string, boolean>>;
  errors: Readonly<Record<string, string>>;
  pageInfo: Readonly<Record<string, PageInfo>>;
  next: (repo: string) => void;
  previous: (repo: string) => void;
  showPr: (repo: string, number: number) => void;
};

type RepoPages = { pages: RepoPullRequests[]; active: number };

/**
 * Open PRs for every configured repository, loaded once per repository (projects on the same repository
 * share one request) and refreshed on demand. Each repository fails or succeeds on its own.
 */
export function usePullRequests(projects: readonly Project[]) {
  const [repositories, setRepositories] = useState<Record<string, RepoPages>>({});
  const [errors, setErrors] = useState<Record<string, string>>({});
  const [loading, setLoading] = useState(false);
  const [pending, setPending] = useState<Record<string, boolean>>({});
  const [pageErrors, setPageErrors] = useState<Record<string, string>>({});
  const generation = useRef(0);
  const pagesInFlight = useRef(new Set<string>());

  const load = useCallback(async (refresh = false) => {
    const run = ++generation.current;
    pagesInFlight.current.clear();
    setPending({});
    setPageErrors({});
    setLoading(true);
    const repos = new Map<string, { project: string; repo: string }>();
    for (const project of projects) {
      for (const repo of project.repos) {
        const key = repo.toLowerCase();
        if (!repos.has(key)) repos.set(key, { project: project.id, repo });
      }
    }
    await Promise.all(
      [...repos].map(async ([key, query]) => {
        try {
          const data = await api.get<RepoPullRequests>(
            "/api/prs",
            { ...query, refresh },
            "Could not read pull requests.",
          );
          if (run !== generation.current) return;
          setRepositories((all) => ({ ...all, [key]: { pages: [data], active: 0 } }));
          setErrors(({ [key]: _, ...rest }) => rest);
        } catch (error) {
          if (run !== generation.current) return;
          setErrors((all) => ({ ...all, [key]: messageOf(error, "Could not read pull requests.") }));
        }
      }),
    );
    if (run === generation.current) setLoading(false);
  }, [projects]);

  useEffect(() => {
    load();
    return () => { generation.current += 1; };
  }, [load]);

  async function next(repo: string) {
    const key = repo.toLowerCase();
    const state = repositories[key];
    if (!state || loading || pagesInFlight.current.has(key)) return;
    const current = state.pages[state.active];
    if (state.active + 1 < state.pages.length) {
      moveToPage(key, state.active + 1);
      return;
    }
    if (!current.nextCursor) return;
    const run = generation.current;
    const cursor = current.nextCursor;
    pagesInFlight.current.add(key);
    setPending((all) => ({ ...all, [key]: true }));
    setPageErrors(({ [key]: _, ...rest }) => rest);
    try {
      const page = await api.get<RepoPullRequests>("/api/prs", { project: current.project, repo, cursor });
      if (run !== generation.current) return;
      setRepositories((all) => {
        const previous = all[key];
        if (!previous || previous.pages.at(-1)?.nextCursor !== cursor) return all;
        const active = previous.active === state.active ? previous.pages.length : previous.active;
        return { ...all, [key]: { pages: [...previous.pages, page], active } };
      });
    } catch (error) {
      if (run === generation.current) {
        setPageErrors((all) => ({ ...all, [key]: messageOf(error, "Could not load the next PR page.") }));
      }
    } finally {
      if (run === generation.current) {
        pagesInFlight.current.delete(key);
        setPending(({ [key]: _, ...rest }) => rest);
      }
    }
  }

  function moveToPage(key: string, active: number) {
    setPageErrors(({ [key]: _, ...rest }) => rest);
    setRepositories((all) => {
      const state = all[key];
      if (!state?.pages[active] || active === state.active) return all;
      return { ...all, [key]: { ...state, active } };
    });
  }

  function previous(repo: string) {
    const key = repo.toLowerCase();
    if (!loading && !pagesInFlight.current.has(key)) moveToPage(key, (repositories[key]?.active ?? 0) - 1);
  }

  function showPr(repo: string, number: number) {
    const key = repo.toLowerCase();
    const state = repositories[key];
    if (!state || state.pages[state.active].prs.some((pr) => pr.number === number)) return;
    moveToPage(key, state.pages.findIndex((page) => page.prs.some((pr) => pr.number === number)));
  }

  const { byRepo, visiblePages, pageInfo } = useMemo(() => {
    const byRepo: Record<string, RepoPullRequests> = {};
    const visiblePages: Record<string, RepoPullRequests> = {};
    const pageInfo: Record<string, PageInfo> = {};
    for (const [repo, { pages, active }] of Object.entries(repositories)) {
      const first = pages[0];
      const last = pages[pages.length - 1];
      const current = pages[active];
      const pulls = new Map(pages.flatMap((page) => page.prs.map((pr) => [pr.number, pr] as const)));
      byRepo[repo] = { ...first, prs: [...pulls.values()], hasMore: last.hasMore, nextCursor: last.nextCursor };
      visiblePages[repo] = current;
      pageInfo[repo] = {
        number: active + 1,
        hasNext: active + 1 < pages.length || current.hasMore,
        paged: pages.length > 1 || first.hasMore,
      };
    }
    return { byRepo, visiblePages, pageInfo };
  }, [repositories]);

  const pagination: PullRequestPagination = { pending, errors: pageErrors, pageInfo, next, previous, showPr };
  return { byRepo, visiblePages, errors, loading, pagination, reload: () => load(true) };
}
