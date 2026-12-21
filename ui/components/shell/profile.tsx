import { GitBranch } from "lucide-react";
import { useId, useState } from "react";
import { Dialog } from "../ui/dialog";

type FormProps = {
  name?: string;
  onSave: (name: string) => Promise<void>;
};

function ProfileForm({ name = "", onSave }: FormProps) {
  const id = useId();
  const [input, setInput] = useState(name);
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState("");

  return (
    <form
      className="profileForm"
      onSubmit={async (event) => {
        event.preventDefault();
        if (saving || !input.trim()) return;
        setSaving(true);
        setError("");
        try {
          await onSave(input);
        } catch (error) {
          setError(error instanceof Error ? error.message : String(error));
        } finally {
          setSaving(false);
        }
      }}
    >
      <label htmlFor={id}>What should we call you?</label>
      <input
        id={id}
        value={input}
        onChange={(event) => setInput(event.target.value)}
        placeholder="Your name"
        autoComplete="name"
        maxLength={80}
        required
        autoFocus
        disabled={saving}
      />
      {error && <p className="profileError" role="alert">{error}</p>}
      <button className="primary" type="submit" disabled={saving || !input.trim()}>
        {saving ? "Saving…" : name ? "Save name" : "Continue"}
      </button>
    </form>
  );
}

export function Welcome({ onSave }: FormProps) {
  return (
    <main className="profileWelcome">
      <section className="surface profileCard" aria-labelledby="welcome-title">
        <span className="logo" aria-hidden="true"><GitBranch size={19} /></span>
        <h1 id="welcome-title">Welcome to Workbench</h1>
        <p>Your name is saved on this device. No account is needed.</p>
        <ProfileForm onSave={onSave} />
      </section>
    </main>
  );
}

export function ProfileSettings({ name, onSave, onClose }: FormProps & { onClose: () => void }) {
  return (
    <Dialog title="Profile settings" onClose={onClose}>
      <ProfileForm name={name} onSave={onSave} />
    </Dialog>
  );
}
