import { invoke } from "@tauri-apps/api/core";
import { emit } from "@tauri-apps/api/event";
import { writeText } from "@tauri-apps/plugin-clipboard-manager";
import { useEffect, useState } from "react";

type SettingsState = {
  compatibility_mode: boolean;
  restart_required: boolean;
  font_size: "small" | "medium" | "large";
  theme: string;
  websockets_enabled: boolean;
  mackie_enabled: boolean;
  mackie_device: string | null;
};

type ThemeInfo = { id: string; name: string; builtin: boolean };
type ThemeSelection = { id: string; css: string };
type SurfaceDevice = { id: string; name: string };
type IntegrationStatus = "unavailable" | "add" | "fix" | "integrated";

function isFontSize(value: string): value is SettingsState["font_size"] {
  return value === "small" || value === "medium" || value === "large";
}

export default function SettingsWindow() {
  const [tab, setTab] = useState<"System" | "Appearance" | "Diagnostics">("System");
  const [settings, setSettings] = useState<SettingsState | null>(null);
  const [error, setError] = useState("");
  const [saving, setSaving] = useState(false);
  const [serverRunning, setServerRunning] = useState<boolean | null>(null);
  const [debugLog, setDebugLog] = useState("");
  const [debugLogLoading, setDebugLogLoading] = useState(false);
  const [copyStatus, setCopyStatus] = useState("");
  const [surfaceDevices, setSurfaceDevices] = useState<SurfaceDevice[]>([]);
  const [integration, setIntegration] = useState<IntegrationStatus>("unavailable");
  const [launchOnStartup, setLaunchOnStartup] = useState<boolean | null>(null);
  const [themes, setThemes] = useState<ThemeInfo[]>([]);
  const [themeName, setThemeName] = useState("");
  const [themeStatus, setThemeStatus] = useState("");

  useEffect(() => {
    let active = true;
    invoke<IntegrationStatus>("get_desktop_integration").then(
      (status) => { if (active) setIntegration(status); },
      (reason) => { if (active) setError(`Desktop integration: ${String(reason)}`); },
    );
    invoke<boolean | null>("get_launch_on_startup").then(
      (enabled) => { if (active) setLaunchOnStartup(enabled); },
      (reason) => { if (active) setError(`Launch on startup: ${String(reason)}`); },
    );
    return () => { active = false; };
  }, []);

  useEffect(() => {
    let active = true;
    invoke<[string, ThemeInfo[]]>("get_theme_catalog").then(
      ([, catalog]) => { if (active) setThemes(catalog); },
      (reason) => { if (active) setError(`Themes: ${String(reason)}`); },
    );
    return () => { active = false; };
  }, []);

  useEffect(() => {
    let active = true;
    async function refresh() {
      try {
        const devices = await invoke<SurfaceDevice[]>("list_surface_devices");
        if (active) setSurfaceDevices(devices);
      } catch (reason) {
        if (active) setError(`MIDI devices: ${String(reason)}`);
      }
    }
    void refresh();
    const timer = setInterval(() => void refresh(), 3000);
    return () => { active = false; clearInterval(timer); };
  }, []);

  useEffect(() => {
    let active = true;
    invoke<SettingsState>("get_app_settings").then(
      (state) => { if (active) setSettings(state); },
      (reason) => { if (active) setError(String(reason)); },
    );
    return () => { active = false; };
  }, []);

  useEffect(() => {
    if (tab !== "Diagnostics") return;
    let active = true;
    async function refreshDebugLog() {
      setDebugLogLoading(true);
      try {
        const log = await invoke<string>("get_debug_log");
        if (active) { setDebugLog(log); setError(""); }
      } catch (reason) {
        if (active) setError(`Debug log: ${String(reason)}`);
      } finally {
        if (active) setDebugLogLoading(false);
      }
    }
    void refreshDebugLog();
    const timer = setInterval(() => void refreshDebugLog(), 1500);
    return () => { active = false; clearInterval(timer); };
  }, [tab]);

  async function copyDebugLog() {
    setCopyStatus("");
    try {
      const log = await invoke<string>("get_debug_log");
      setDebugLog(log);
      await writeText(log);
      setCopyStatus("Debug log copied");
    } catch (reason) {
      setCopyStatus(`Copy failed: ${String(reason)}`);
    }
  }

  useEffect(() => {
    let active = true;
    async function refresh() {
      try {
        const running = await invoke<boolean>("remote_server_running");
        if (active) setServerRunning(running);
      } catch (reason) {
        if (active) setError(`Remote server: ${String(reason)}`);
      }
    }
    void refresh();
    const timer = setInterval(() => void refresh(), 3000);
    return () => { active = false; clearInterval(timer); };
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

  async function updateMackie(command: "set_mackie_enabled" | "set_mackie_device", args: Record<string, unknown>) {
    setSaving(true);
    setError("");
    try {
      setSettings(await invoke<SettingsState>(command, args));
    } catch (reason) {
      setError(`Mackie Control: ${String(reason)}`);
      // The setting is saved even when the device cannot be opened, so refresh what is shown.
      invoke<SettingsState>("get_app_settings").then(setSettings, () => undefined);
    } finally {
      setSaving(false);
    }
  }

  async function setFontSize(size: SettingsState["font_size"]) {
    setSaving(true);
    setError("");
    try {
      const updated = await invoke<SettingsState>("set_font_size", { size });
      setSettings(updated);
      await emit("app-settings-changed", { font_size: updated.font_size });
    } catch (reason) {
      setError(String(reason));
    } finally {
      setSaving(false);
    }
  }

  async function setTheme(id: string) {
    setSaving(true);
    setError("");
    setThemeStatus("");
    try {
      const selected = await invoke<ThemeSelection>("set_theme", { id });
      setSettings((current) => current ? { ...current, theme: selected.id } : current);
      await emit("app-theme-changed", { css: selected.css });
    } catch (reason) {
      setError(`Theme: ${String(reason)}`);
    } finally {
      setSaving(false);
    }
  }

  async function exportTheme() {
    setSaving(true);
    setError("");
    setThemeStatus("");
    try {
      const theme = await invoke<ThemeInfo>("export_theme", {
        sourceId: settings?.theme ?? "green-forest",
        name: themeName,
      });
      setThemes((current) => [...current.filter((entry) => entry.id !== theme.id), theme]
        .sort((left, right) => left.name.localeCompare(right.name)));
      setThemeName("");
      setThemeStatus(`Exported ${theme.name} as ${theme.id}.css in the FireMix themes folder`);
    } catch (reason) {
      setError(`Theme export: ${String(reason)}`);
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
        {(["System", "Appearance", "Diagnostics"] as const).map((name) => (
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
            {(integration === "add" || integration === "fix") && (
              <p>
                <button type="button" className="settings-action" disabled={saving} onClick={() => {
                  setSaving(true);
                  setError("");
                  void invoke<IntegrationStatus>("install_desktop_integration")
                    .then(async (status) => {
                      setIntegration(status);
                      setLaunchOnStartup(await invoke<boolean | null>("get_launch_on_startup"));
                    })
                    .catch((reason: unknown) => setError(`Desktop integration: ${String(reason)}`))
                    .finally(() => setSaving(false));
                }}>
                  {integration === "add" ? "Add desktop integration" : "Fix system integration"}
                </button>
              </p>
            )}
            {launchOnStartup !== null && (
              <p>
                <label className="settings-checkbox">
                  <input type="checkbox" checked={launchOnStartup} disabled={saving}
                    onChange={(event) => {
                      setSaving(true);
                      setError("");
                      void invoke<boolean>("set_launch_on_startup", { enabled: event.currentTarget.checked })
                        .then(setLaunchOnStartup, (reason: unknown) => setError(`Launch on startup: ${String(reason)}`))
                        .finally(() => setSaving(false));
                    }} />
                  <span>Launch on system startup</span>
                </label>
              </p>
            )}
            <label className="settings-checkbox">
              <input type="checkbox" checked={settings?.websockets_enabled ?? false}
                disabled={!settings || saving}
                onChange={(event) => {
                  setSaving(true);
                  setError("");
                  void invoke<SettingsState>("set_websockets_enabled", { enabled: event.currentTarget.checked })
                    .then(setSettings, (reason: unknown) => setError(String(reason)))
                    .finally(() => setSaving(false));
                }} />
              <span>Enable websockets server</span>
            </label>
            <p>Allows anyone on the local network to control shared mixer buses without authentication.</p>
            {settings?.websockets_enabled && serverRunning === false && <p role="alert">Remote server is not running. Disable and enable it again to retry.</p>}
            <label className="settings-checkbox">
              <input type="checkbox" checked={settings?.mackie_enabled ?? false}
                disabled={!settings || saving}
                onChange={(event) => void updateMackie("set_mackie_enabled", { enabled: event.currentTarget.checked })} />
              <span>Enable Mackie Control</span>
            </label>
            <label className="settings-select">
              <span>Control surface</span>
              <select value={settings?.mackie_device ?? ""} disabled={!settings || saving}
                onChange={(event) => void updateMackie("set_mackie_device", { device: event.currentTarget.value || null })}>
                <option value="">None</option>
                {settings?.mackie_device && !surfaceDevices.some((device) => device.id === settings.mackie_device)
                  && <option value={settings.mackie_device}>{settings.mackie_device} (not detected)</option>}
                {surfaceDevices.map((device) => <option key={device.id} value={device.id}>{device.name} ({device.id})</option>)}
              </select>
            </label>
            <p>Lets a Mackie Control compatible MIDI surface drive the faders, pan, aux sends, mute and solo of the last focused mixer window, even in the background.</p>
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
        ) : tab === "Appearance" ? (
          <section aria-label="Appearance settings">
            <label className="settings-select">
              <span>Theme</span>
              <select value={settings?.theme ?? "green-forest"} disabled={!settings || saving}
                onChange={(event) => void setTheme(event.currentTarget.value)}>
                {themes.map((theme) => <option key={theme.id} value={theme.id}>{theme.name}</option>)}
              </select>
            </label>
            <p>
              <button type="button" className="settings-action" disabled={!settings || saving}
                onClick={() => settings && void setTheme(settings.theme)}>Reload theme CSS</button>
            </p>
            <p>Theme changes apply to all FireMix windows. Remote mixers update after refresh.</p>
            <div className="theme-export">
              <label className="settings-select">
                <span>Export selected theme as CSS</span>
                <input value={themeName} disabled={!settings || saving}
                  onChange={(event) => setThemeName(event.currentTarget.value)}
                  placeholder="My theme" />
              </label>
              <button type="button" className="settings-action" disabled={!settings || saving || !themeName.trim()}
                onClick={() => void exportTheme()}>Export</button>
            </div>
            {themeStatus && <p role="status">{themeStatus}</p>}
            <label className="settings-select">
              <span>Interface font size</span>
              <select value={settings?.font_size ?? "small"} disabled={!settings || saving}
                onChange={(event) => {
                  const size = event.currentTarget.value;
                  if (isFontSize(size)) void setFontSize(size);
                }}>
                <option value="small">Small</option>
                <option value="medium">Medium</option>
                <option value="large">Large</option>
              </select>
            </label>
          </section>
        ) : (
          <section className="settings-diagnostics" aria-label="Diagnostics">
            <h2>Debug log</h2>
            <div className="settings-diagnostics-actions">
              <button type="button" disabled={debugLogLoading || !debugLog} onClick={() => void copyDebugLog()}>
                Copy debug log
              </button>
              <button type="button" disabled={debugLogLoading} onClick={() => {
                setDebugLogLoading(true);
                void invoke<string>("get_debug_log").then(setDebugLog, (reason: unknown) => setError(`Debug log: ${String(reason)}`))
                  .finally(() => setDebugLogLoading(false));
              }}>Refresh</button>
              {copyStatus && <span role="status">{copyStatus}</span>}
            </div>
            <textarea className="settings-debug-log" aria-label="FireMix debug log"
              value={debugLogLoading && !debugLog ? "Loading debug log…" : debugLog}
              readOnly spellCheck={false} />
          </section>
        )}
      </main>
    </div>
  );
}
