import { invoke } from "@tauri-apps/api/core";
import { useEffect, useState } from "react";

type SettingsState = {
  compatibility_mode: boolean;
  restart_required: boolean;
};

export default function SettingsWindow() {
  const [tab, setTab] = useState<"System" | "Appearance">("System");
  const [settings, setSettings] = useState<SettingsState | null>(null);
  const [error, setError] = useState("");
  const [saving, setSaving] = useState(false);

  useEffect(() => {
    let active = true;
    invoke<SettingsState>("get_app_settings").then(
      (state) => { if (active) setSettings(state); },
      (reason) => { if (active) setError(String(reason)); },
    );
    return () => { active = false; };
  }, []);

  async function setCompatibilityMode(enabled: boolean) {
    setSaving(true);
    setError("");
    try {
      setSettings(await invoke<SettingsState>("set_compatibility_mode", { enabled }));
    } catch (reason) {
      setError(String(reason));
    } finally {
      setSaving(false);
    }
  }

  return (
    <div className="settings-window">
      <header className="settings-window-header">
        <span className="eyebrow">FireMix</span>
        <h1>Settings</h1>
      </header>
      <nav className="workspace-tabs" aria-label="Application settings">
        {(["System", "Appearance"] as const).map((name) => (
          <button key={name} type="button" aria-current={tab === name ? "page" : undefined}
            className={tab === name ? "workspace-tab is-active" : "workspace-tab"}
            onClick={() => setTab(name)}>
            {name}
          </button>
        ))}
      </nav>
      <main className="settings-window-content">
        {error && <div className="workspace-error" role="alert">{error}</div>}
        {tab === "System" ? (
          <section aria-label="System settings">
            <label className="settings-checkbox">
              <input type="checkbox" checked={settings?.compatibility_mode ?? false}
                disabled={!settings || saving}
                onChange={(event) => void setCompatibilityMode(event.currentTarget.checked)} />
              <span>Compatibility mode</span>
            </label>
            <p>Use an alternative WebKit rendering path to work around graphics driver issues.
              This may reduce rendering performance.</p>
            <p>Changes take effect after quitting FireMix from the tray and starting it again.</p>
            {settings?.restart_required && <p className="settings-restart" role="status">Restart FireMix to apply this change.</p>}
          </section>
        ) : (
          <section aria-label="Appearance settings">
            <p>No appearance settings are available yet.</p>
          </section>
        )}
      </main>
    </div>
  );
}
