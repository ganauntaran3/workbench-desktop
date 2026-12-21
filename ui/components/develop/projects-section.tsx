"use client";

import { useState } from "react";
import { ChevronDown, Plus } from "lucide-react";
import { projects, type Project } from "@/lib/config";
import type { DevelopSection } from "../shell/views";
import { ProjectDialog } from "./project-dialog";

type Props = {
  /** The project picked in the scope bar, highlighted here. */
  current: string;
  /** Pick a project and jump to one of its sections. */
  onOpen: (projectId: string, section: DevelopSection) => void;
  onProjectsChange: (projects: Project[]) => void;
  onToast: (message: string) => void;
};

/** Every configured project as a compact chip; the clicked chip's description and actions open below the row. */
export default function ProjectsSection({ current, onOpen, onProjectsChange, onToast }: Props) {
  const [openId, setOpenId] = useState("");
  const [editing, setEditing] = useState<Project | "new" | null>(null);
  const item = projects.find((p) => p.id === openId);

  return (
    <section id="develop-projects" aria-labelledby="projects-title">
      <div className="projectSectionHeading">
        <h2 id="projects-title" className="pageSection">Projects</h2>
        <button className="primary" onClick={() => setEditing("new")}>
          <Plus size={17} aria-hidden="true" /> Add project
        </button>
      </div>
      <div className="projectChips">
        {projects.map((p) => {
          const open = openId === p.id;
          return (
            <button
              key={p.id}
              className={`projectChip${p.id === current ? " current" : ""}`}
              aria-expanded={open}
              aria-controls="project-detail"
              onClick={() => setOpenId(open ? "" : p.id)}
            >
              <span className="projectChipText">
                <strong>{p.name}</strong>
                <small title={p.repos.join(", ")}>{p.repos.join(", ") || "Local project"}</small>
              </span>
              <ChevronDown size={16} aria-hidden="true" />
            </button>
          );
        })}
      </div>
      {item && (
        <div id="project-detail" className="surface projectDetail">
          {item.description && <p>{item.description}</p>}
          {item.brief && <p><strong>Start here:</strong> {item.brief}</p>}
          <div className="actions">
            {item.repos.length > 0 && (
              <button className="secondary" onClick={() => onOpen(item.id, "develop-prs")}>
                View pull requests
              </button>
            )}
            <button className="textButton" onClick={() => onOpen(item.id, "develop-history")}>
              View history
            </button>
            <button className="textButton" onClick={() => setEditing(item)}>Edit project</button>
          </div>
        </div>
      )}
      {editing && (
        <ProjectDialog
          project={editing === "new" ? undefined : editing}
          onClose={() => setEditing(null)}
          onSaved={({ project, projects }) => {
            onProjectsChange(projects);
            setOpenId(project.id);
            setEditing(null);
            onToast(editing === "new" ? "Project added" : "Project updated");
          }}
        />
      )}
    </section>
  );
}
