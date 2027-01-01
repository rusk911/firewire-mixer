import { invoke } from "@tauri-apps/api/core";
import { useEffect, useState } from "react";

type DeviceStartupSettings = {
  open_on_startup: boolean;
  start_minimized: boolean;
};

export function DeviceStartupSettings({ guid }: { guid: string | null }) {
  const [settings, setSettings] = useState<DeviceStartupSettings | null>(null);
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState("");

  useEffect(() => {
    let active = true;
    setSettings(null);
    setError("");
    if (guid) {
      invoke<DeviceStartupSettings>("get_device_startup_settings", { guid }).then(
        (value) => { if (active) setSettings(value); },
        (reason) => { if (active) setError(`Startup settings: ${String(reason)}`); },
      );
    }
    return () => { active = false; };
  }, [guid]);

  async function update(next: DeviceStartupSettings) {
    if (!guid) return;
    setSaving(true);
    setError("");
    try {
      setSettings(await invoke<DeviceStartupSettings>("set_device_startup_settings", { guid, settings: next }));
    } catch (reason) {
      setError(`Startup settings: ${String(reason)}`);
    } finally {
      setSaving(false);
    }
  }

  return <div className="device-startup-options">
    {error && <p className="device-settings-error" role="alert">{error}</p>}
    {!guid && <p role="status">Startup settings are unavailable: the device has no GUID.</p>}
    <label className="settings-checkbox">
      <input type="checkbox" checked={settings?.open_on_startup ?? false}
        disabled={!settings || saving}
        onChange={(event) => {
          if (settings) void update({ ...settings, open_on_startup: event.currentTarget.checked });
        }} />
      <span>Open device window on startup</span>
    </label>
    <label className="settings-checkbox settings-suboption">
      <input type="checkbox" checked={settings?.start_minimized ?? false}
        disabled={!settings?.open_on_startup || saving}
        onChange={(event) => {
          if (settings) void update({ ...settings, start_minimized: event.currentTarget.checked });
        }} />
      <span>Start minimized</span>
    </label>
  </div>;
}
