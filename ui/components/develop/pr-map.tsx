"use client";

import { useEffect, useMemo, useRef, useState } from "react";
import { GitBranch, GitPullRequest } from "lucide-react";
import { cleanTitle } from "@/lib/shared/pr-stack";
import { Segmented } from "../ui/segmented";
import { H, PAD, layoutMap, type MapGroup } from "./pr-map-layout";

/* The PR map: a zoomable left-to-right branch map, one project or several on one canvas. It highlights the
 * merge path of the selected PR. Positions come from pr-map-layout.ts. */

type Props = {
  groups: MapGroup[];
  /** The selected PR and the project it belongs to (PR numbers repeat across repositories). */
  selected: { group: string; pr: number | null };
  onSelect: (group: string, n: number) => void;
};

export default function PrMap({ groups, selected, onSelect }: Props) {
  const drawn = useMemo(() => groups.filter((g) => g.stack.trunks.length), [groups]);
  const many = drawn.length > 1;
  const { boxes, edges, width, height } = useMemo(() => layoutMap(drawn, many), [drawn, many]);
  const byKey = useMemo(() => new Map(boxes.map((b) => [b.key, b])), [boxes]);
  /** Merge path of the selected PR as "<group>:<pr>" keys. */
  const path = useMemo(() => {
    const g = drawn.find((d) => d.id === selected.group);
    return new Set(
      g && selected.pr && g.stack.has(selected.pr) ? g.stack.ancestry(selected.pr).map((n) => `${g.id}:${n}`) : [],
    );
  }, [drawn, selected]);
  const frame = useRef<HTMLDivElement>(null);
  const pan = useRef<{ x: number; y: number; left: number; top: number } | null>(null);
  const [fit, setFit] = useState(false);
  const [avail, setAvail] = useState(0);
  const scale = fit && avail ? Math.min(1, avail / width) : 1;

  useEffect(() => {
    const el = frame.current;
    if (!el) return;
    const ro = new ResizeObserver(() => setAvail(el.clientWidth));
    ro.observe(el);
    return () => ro.disconnect();
  }, []);
  /* Bring the selected PR into view. One project: centre it sideways. Several projects: open at the top
   * left so every root is visible, and later scroll only as far as needed to reveal a newly selected PR. */
  const lastReveal = useRef("");
  useEffect(() => {
    const el = frame.current;
    const box = selected.pr ? byKey.get(`${selected.group}:pr-${selected.pr}`) : undefined;
    if (!el || !box) return;
    if (!many) {
      el.scrollTo({ left: fit ? 0 : Math.max(0, box.x - el.clientWidth / 2 + box.w / 2), behavior: "smooth" });
      return;
    }
    /* Only a change of selection scrolls; new data arriving (a re-layout) leaves the view where it is. */
    const key = `${selected.group}:${selected.pr}`;
    const first = !lastReveal.current;
    if (lastReveal.current === key) return;
    lastReveal.current = key;
    if (first) return;
    const reveal = (start: number, size: number, pos: number, view: number) =>
      start < pos ? start : start + size > pos + view ? start + size - view : pos;
    el.scrollTo({
      left: reveal(box.x * scale, (box.w + PAD * 2) * scale + 44, el.scrollLeft, el.clientWidth),
      top: reveal(box.y * scale, (H + PAD * 2) * scale + 26, el.scrollTop, el.clientHeight),
      behavior: "smooth",
    });
  }, [selected, fit, byKey, scale, many]);

  /* Drag the empty canvas with a mouse to pan; touch and trackpads already scroll the frame natively. */
  function panStart(e: React.PointerEvent) {
    if (e.pointerType !== "mouse" || e.button !== 0 || (e.target as HTMLElement).closest("button")) return;
    const el = frame.current!;
    pan.current = { x: e.clientX, y: e.clientY, left: el.scrollLeft, top: el.scrollTop };
    el.setPointerCapture(e.pointerId);
  }
  function panMove(e: React.PointerEvent) {
    const p = pan.current;
    if (!p) return;
    frame.current!.scrollTo({ left: p.left - (e.clientX - p.x), top: p.top - (e.clientY - p.y) });
  }

  if (!drawn.length) return <p className="graphEmpty">No open pull requests in this view.</p>;

  return (
    <div className="graphWrap">
      <div className="graphTools">
        <span className="graphLegend">
          <i className="tone-green" />
          Ready <i className="tone-amber" />
          Approved, blocked <i className="tone-blue" />
          In review <i className="tone-red" />
          Changes <i className="tone-grey" />
          Draft
        </span>
        <Segmented
          label="Zoom"
          compact
          options={["100%", "Fit"] as const}
          value={fit ? "Fit" : "100%"}
          onChange={(z) => setFit(z === "Fit")}
        />
      </div>
      <div
        className={`graphFrame${many ? " tall" : ""}`}
        ref={frame}
        onPointerDown={panStart}
        onPointerMove={panMove}
        onPointerUp={() => {
          pan.current = null;
        }}
        onPointerCancel={() => {
          pan.current = null;
        }}
      >
        <div style={{ width: width * scale, height: height * scale }}>
          <div className="graphCanvas" style={{ width, height, transform: `scale(${scale})` }}>
            <svg className="graphEdges" width={width} height={height} aria-hidden="true">
              {edges.map(({ from, to, group, pr }) => {
                const a = byKey.get(from)!,
                  b = byKey.get(to)!;
                const x1 = a.x + a.w + PAD,
                  y1 = a.y + H / 2 + PAD,
                  x2 = b.x + PAD,
                  y2 = b.y + H / 2 + PAD,
                  xm = (x1 + x2) / 2;
                return (
                  <path
                    key={from + to}
                    className={path.has(`${group}:${pr}`) ? "on" : undefined}
                    d={`M${x1} ${y1} C${xm} ${y1} ${xm} ${y2} ${x2} ${y2}`}
                  />
                );
              })}
            </svg>
            {boxes.map((box) => {
              const style = { left: box.x + PAD, top: box.y + PAD, width: box.w, height: H };
              const { stack, id } = box.group;
              if ("branch" in box) {
                return (
                  <div key={box.key} className="trunkNode" style={style}>
                    <span className="trunkBranch"><GitBranch size={16} /><code title={box.branch}>{box.branch}</code></span>
                    <small>Base branch</small>
                  </div>
                );
              }
              const pr = stack.prs.get(box.pr)!;
              const st = stack.state(pr);
              return (
                <button
                  key={box.key}
                  style={style}
                  className={`prNode tone-${st.tone}${pr.mine ? "" : " others"}${path.has(`${id}:${pr.number}`) ? " onPath" : ""}`}
                  aria-pressed={selected.group === id && selected.pr === pr.number}
                  aria-label={`${box.group.name} PR #${pr.number}: ${pr.title}. ${st.label}. Base ${pr.base}.`}
                  onClick={() => onSelect(id, pr.number)}
                >
                  <span className="prNodeTop">
                    <span className="graphNumber">
                      <GitPullRequest size={14} />#{pr.number}
                    </span>
                    <span className="prNodeState">
                      <i />
                      {st.label}
                    </span>
                  </span>
                  <strong>{cleanTitle(pr.title)}</strong>
                  <span className="prNodeFoot">
                    <span title={pr.head}>{pr.head}</span>
                    {!pr.mine && <em>@{pr.author}</em>}
                  </span>
                </button>
              );
            })}
          </div>
        </div>
      </div>
    </div>
  );
}
