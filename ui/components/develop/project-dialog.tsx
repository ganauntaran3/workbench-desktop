import { Plus, X } from "lucide-react";
import { useRef, useState } from "react";
import { api, messageOf } from "@/lib/client/api";
import type { Project } from "@/lib/config";
import { Dialog } from "../ui/dialog";

type Saved = { project: Project; projects: Project[] };

export function ProjectDialog({ project, onClose, onSaved }: {
  project?: Project;
  onClose: () => void;
  onSaved: (result: Saved) => void;
}) {
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState("");
  const [repositories, setRepositories] = useState(() =>
    (project?.repos.length ? project.repos : [""]).map((value, id) => ({ id, value })),
  );
  const initialCount = project?.repos.length || 1;
  const nextRepositoryId = useRef(initialCount);
  const title = project ? "Edit project" : "Add project";

  return (
    <Dialog title={title} className="projectDialog" onClose={() => { if (!saving) onClose(); }}>
      <form className="kForm" onSubmit={async (event) => {
        event.preventDefault();
        if (saving) return;
        const form = new FormData(event.currentTarget);
        const repos = form.getAll("repository").map((repo) => String(repo).trim()).filter(Boolean);
        form.delete("repository");
        const fields = Object.fromEntries(form);
        try {
          for (const key of ["history", "match"]) new RegExp(String(fields[key] ?? ""), "i");
        } catch {
          setError("Enter a valid history or pull request filter pattern.");
          return;
        }
        setSaving(true);
        setError("");
        try {
          onSaved(await api.put<Saved>("/api/projects", { ...fields, repos, id: project?.id }));
        } catch (error) {
          setError(messageOf(error, "Could not save the project."));
        } finally {
          setSaving(false);
        }
      }}>
        <label>
          Project name
          <input name="name" type="text" required autoFocus maxLength={80} defaultValue={project?.name} />
        </label>
        <fieldset className="projectRepositories">
          <legend>{repositories.length === 1 ? "GitHub repository (optional)" : "GitHub repositories (optional)"}</legend>
          {repositories.map(({ id, value }, index) => (
            <div className="projectRepositoryRow" key={id}>
              <input
                name="repository"
                type="text"
                aria-label={`GitHub repository ${index + 1}`}
                placeholder="owner/repo"
                autoCapitalize="none"
                spellCheck={false}
                maxLength={150}
                defaultValue={value}
                autoFocus={id >= initialCount}
                readOnly={saving}
              />
              {repositories.length > 1 && (
                <button
                  className="iconButton"
                  type="button"
                  disabled={saving}
                  aria-label={`Remove repository ${index + 1}`}
                  onClick={() => setRepositories((rows) => rows.filter((row) => row.id !== id))}
                >
                  <X size={16} aria-hidden="true" />
                </button>
              )}
            </div>
          ))}
          <button
            className="textButton"
            type="button"
            disabled={saving}
            onClick={() => {
              const id = nextRepositoryId.current++;
              setRepositories((rows) => [...rows, { id, value: "" }]);
            }}
          >
            <Plus size={16} aria-hidden="true" /> Add repository
          </button>
        </fieldset>
        <details className="projectOptions">
          <summary>More options</summary>
          <label>
            Short label
            <input name="short" type="text" maxLength={24} defaultValue={project?.short} />
          </label>
          <label>
            Description
            <input name="description" type="text" maxLength={1000} defaultValue={project?.description} />
          </label>
          <label>
            Start here
            <input name="brief" type="text" maxLength={1000} defaultValue={project?.brief} />
          </label>
          <label>
            History pattern (regular expression)
            <input name="history" type="text" maxLength={300} defaultValue={project?.history} />
          </label>
          <label>
            Pull request filter (regular expression)
            <input name="match" type="text" maxLength={300} defaultValue={project?.match} />
          </label>
        </details>
        {error && <p className="projectError" role="alert">{error}</p>}
        <div className="kActions">
          <span className="kActionsEnd">
            <button type="button" className="textButton" onClick={onClose} disabled={saving}>Cancel</button>
            <button type="submit" className="primary" disabled={saving}>{saving ? "Saving…" : title === "Edit project" ? "Save project" : title}</button>
          </span>
        </div>
      </form>
    </Dialog>
  );
}
