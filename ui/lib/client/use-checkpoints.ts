"use client";

import { useEffect, useMemo, useState } from "react";
import { api } from "./api";
import { STORAGE_KEYS, store } from "./browser";
import { prKey } from "./pr-workspace";
import { projects } from "@/lib/config";

/* Checkpoints: a short note per PR number ("what should my next session know?"), saved through
 * /api/checkpoints in Workbench's SQLite file (see lib/server/checkpoints.ts). Notes saved in this
 * browser's localStorage by older versions are moved over on first load. */

type Saved = { notes: Record<string, string>; noteAt: Record<string, string> };
export type Checkpoint = { repo?: string; pr: number; note: string };

export type Checkpoints = {
  /** The note for a PR, or "". */
  noteFor: (repo: string, pr: number) => string;
  /** The most recently saved note, for "Continue from last time". */
  latest: Checkpoint | null;
  /** Saves a note; resolves false when the server could not save it. */
  save: (repo: string, pr: number, note: string) => Promise<boolean>;
};

export function useCheckpoints(): Checkpoints {
  const [saved, setSaved] = useState<Saved>({ notes: {}, noteAt: {} });
  const repos = [...new Set(projects.flatMap((project) => project.repos.map((repo) => repo.toLowerCase())))];
  const onlyRepo = repos.length === 1 ? repos[0] : undefined;

  useEffect(() => {
    (async () => {
      let data = await api.get<Saved>("/api/checkpoints");
      const legacy = store.json<Partial<Saved>>(STORAGE_KEYS.checkpoints, {});
      if (Object.keys(data.notes).length === 0 && Object.values(legacy.notes ?? {}).some(Boolean)) {
        await api.put("/api/checkpoints", { ...legacy, imported: true });
        data = await api.get<Saved>("/api/checkpoints");
      }
      setSaved(data);
    })().catch(() => {});
  }, []);

  const latest = useMemo(() => {
    const { notes, noteAt } = saved;
    const key = Object.keys(notes)
      .filter((key) => notes[key] && (key.includes("#") || !onlyRepo || !(prKey(onlyRepo, Number(key)) in notes)))
      .sort((a, b) => (noteAt[b] ?? "").localeCompare(noteAt[a] ?? ""))[0];
    if (!key) return null;
    const split = key.lastIndexOf("#");
    return { repo: split < 0 ? undefined : key.slice(0, split), pr: Number(key.slice(split + 1)), note: notes[key] };
  }, [saved, onlyRepo]);

  return {
    noteFor: (repo, pr) => saved.notes[prKey(repo, pr)] ?? (onlyRepo === repo.toLowerCase() ? saved.notes[pr] : "") ?? "",
    latest,
    async save(repo, pr, note) {
      try {
        await api.put("/api/checkpoints", { repo, pr, note });
        const key = prKey(repo, pr);
        setSaved((s) => ({
          notes: { ...s.notes, [key]: note },
          noteAt: { ...s.noteAt, [key]: new Date().toISOString() },
        }));
        return true;
      } catch {
        return false;
      }
    },
  };
}
