import type { PrStack } from "@/lib/shared/pr-stack";

/* Positions for the PR map: a tidy tree drawn left to right, base branches in the first column and each PR
 * one column right of its parent. Pure logic, no React. */

/** One project's stack on the map. */
export type MapGroup = { id: string; name: string; repo: string; stack: PrStack; defaultBranch: string };

/** Box sizes and gaps in px: PR box width and height, base-branch box width, column and row gaps, padding. */
export const W = 236;
export const H = 104;
const GX = 44;
const GY = 14;
export const PAD = 6;
/** Extra rows between two base branches of one project, and between two projects. */
const TRUNK_GAP = 0.35;
const GROUP_GAP = 0.7;
/** A placed box: a PR (`pr`) or a base branch (`trunk`, with `count` PRs under it). */
export type Box = {
  key: string;
  group: MapGroup;
  x: number;
  y: number;
  w: number;
} & ({ pr: number } | { branch: string });

/** `top`: a parent sits level with its first child instead of centred on its children, which keeps every
 * root near the top of its project's block when several projects share the canvas. */
export function layoutMap(groups: MapGroup[], top: boolean) {
  const boxes: Box[] = [];
  const edges: { from: string; to: string; group: string; pr: number }[] = [];
  let row = 0;
  const colX = (depth: number) => (depth - 1) * (W + GX);
  groups.forEach((group, gi) => {
    const key = (s: string) => `${group.id}:${s}`;
    const place = (n: number, offset: number): number => {
      const pr = group.stack.prs.get(n)!;
      const ys = pr.children.map((child) => place(child, offset));
      const y = !ys.length ? row++ * (H + GY) : top ? ys[0] : (ys[0] + ys[ys.length - 1]) / 2;
      boxes.push({ key: key(`pr-${n}`), group, x: colX(pr.depth + offset), y, w: W, pr: n });
      pr.children.forEach((c) => edges.push({ from: key(`pr-${n}`), to: key(`pr-${c}`), group: group.id, pr: c }));
      return y;
    };
    group.stack.trunks.forEach((t, i) => {
      if (i) row += TRUNK_GAP;
      else if (gi) row += GROUP_GAP;
      const showBase = t.name !== group.defaultBranch;
      const ys = t.children.map((child) => place(child, showBase ? 1 : 0));
      if (showBase) {
        const from = key(`base-${t.name}`);
        const y = top ? ys[0] : (ys[0] + ys[ys.length - 1]) / 2;
        boxes.push({ key: from, group, x: 0, y, w: W, branch: t.name });
        for (const child of t.children) {
          edges.push({ from, to: key(`pr-${child}`), group: group.id, pr: child });
        }
      }
    });
  });
  const width = Math.max(...boxes.map((b) => b.x + b.w), W) + PAD * 2;
  const height = Math.max(row * (H + GY) - GY, H) + PAD * 2;
  return { boxes, edges, width, height };
}
