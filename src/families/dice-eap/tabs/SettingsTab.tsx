import { invoke } from "@tauri-apps/api/core";
import { useEffect, useState } from "react";
import { QRCodeSVG } from "qrcode.react";
import { DeviceStartupSettings } from "../../../components/DeviceStartupSettings";
import type { DeviceInfo, PresetCatalog } from "../../../types";
import { useMatrixStore, useRouterState } from "../matrixStore";
import { mixerBusHasDestination, mixerBusTabs } from "../mixerMath";

type SettingsSection = "Device" | "Mixer" | "Preset" | "Web";
type ProFire2626Settings = {
  hardware_volume: [boolean, boolean, boolean, boolean];
  adat_b_mode: "adat" | "spdif";
  standalone_mode: "ad_da" | "ad_only";
};
type SaffirePro40Settings = {
  analog_output_1_2_pad: boolean;
  optical_output_mode: "adat" | "spdif";
};

const hardwareVolumeLabels = ["1/2", "3/4", "5/6", "7/8"];

const builtinPresetDescriptions: Record<string, string> = {
  "Full reset": "Disconnects all router destinations and sets every matrix cell to -Inf.",
  "AD/DA": "Disables the mixer and matrix; routes analog inputs to DAW, and DAW outputs to analog, S/PDIF, then ADAT outputs.",
  "Monitoring": "Routes analog inputs to DAW and mixer inputs, and mixer outputs to analog, S/PDIF, then ADAT outputs. Sets the matrix to unity on its diagonal and -Inf elsewhere.",
  "Tracking": "Routes analog inputs to DAW and ADAT outputs, and DAW outputs to analog outputs.",
};

export function SettingsTab({
  device,
  node,
  remoteEnabled,
  websocketsEnabled,
  hideUnused,
  hideUnusedDisabled,
  onHideUnusedChange,
  presetCatalog,
  presetLoading,
  presetSaving,
  presetError,
  onLoadPreset,
  onSavePreset,
}: {
  device: DeviceInfo;
  node: string;
  remoteEnabled: boolean;
  websocketsEnabled: boolean;
  hideUnused: boolean;
  hideUnusedDisabled: boolean;
  onHideUnusedChange: (enabled: boolean) => void;
  presetCatalog: PresetCatalog | null;
  presetLoading: boolean;
  presetSaving: boolean;
  presetError: string;
  onLoadPreset: (name: string, builtin: boolean) => void;
  onSavePreset: (name: string, overwrite: boolean) => Promise<void>;
}) {
  const { matrix, mixer, mixerLoaded, mixerError } = useMatrixStore();
  const routerState = useRouterState();
  const [section, setSection] = useState<SettingsSection>("Device");
  const [selectedBus, setSelectedBus] = useState(0);
  const [remoteLink, setRemoteLink] = useState<{ bus: number; url: string } | null>(null);
  const [remoteError, setRemoteError] = useState("");
  const [selectedPreset, setSelectedPreset] = useState("");
  const [presetName, setPresetName] = useState("");
  const [confirmPresetName, setConfirmPresetName] = useState<string | null>(null);
  const [pfireSettings, setPfireSettings] = useState<ProFire2626Settings | null>(null);
  const [pfireLoading, setPfireLoading] = useState(false);
  const [pfireSaving, setPfireSaving] = useState(false);
  const [pfireError, setPfireError] = useState("");
  const [saffireSettings, setSaffireSettings] = useState<SaffirePro40Settings | null>(null);
  const [saffireLoading, setSaffireLoading] = useState(false);
  const [saffireSaving, setSaffireSaving] = useState(false);
  const [saffireError, setSaffireError] = useState("");
  const [guidCopyStatus, setGuidCopyStatus] = useState("");
  const isProFire2626 = device.vendor_id === 0x000d6c && device.model_id === 0x000010;
  const isSaffirePro40 = device.vendor_id === 0x00130e
    && device.model_id !== null
    && [0x000005, 0x000007, 0x0000de].includes(device.model_id);
  const activeRouter = routerState?.node === node ? routerState : null;
  const allBuses = mixerLoaded && matrix?.node === node && mixer ? mixerBusTabs(mixer.buses) : [];
  const buses = hideUnused && activeRouter && mixer
    ? allBuses.filter((candidate) => mixerBusHasDestination(activeRouter, mixer, candidate.index))
    : allBuses;
  const bus = buses.find((candidate) => candidate.index === selectedBus) ?? buses[0];
  const sections: SettingsSection[] = websocketsEnabled
    ? ["Device", "Mixer", "Preset", "Web"]
    : ["Device", "Mixer", "Preset"];

  useEffect(() => {
    if (!sections.includes(section)) setSection("Device");
  }, [section, websocketsEnabled]);

  useEffect(() => {
    if (selectedPreset && !presetCatalog?.user_presets.includes(selectedPreset)) {
      setSelectedPreset("");
    }
  }, [presetCatalog, selectedPreset]);

  useEffect(() => {
    setPfireSettings(null);
    setPfireError("");
    if (!isProFire2626) return;
    let disposed = false;
    setPfireLoading(true);
    invoke<ProFire2626Settings>("get_pfire2626_settings", { node })
      .then((settings) => { if (!disposed) setPfireSettings(settings); })
      .catch((reason: unknown) => { if (!disposed) setPfireError(String(reason)); })
      .finally(() => { if (!disposed) setPfireLoading(false); });
    return () => { disposed = true; };
  }, [node, isProFire2626]);

  useEffect(() => {
    setSaffireSettings(null);
    setSaffireError("");
    if (!isSaffirePro40) return;
    let disposed = false;
    setSaffireLoading(true);
    invoke<SaffirePro40Settings>("get_saffire_pro40_settings", { node })
      .then((settings) => { if (!disposed) setSaffireSettings(settings); })
      .catch((reason: unknown) => { if (!disposed) setSaffireError(String(reason)); })
      .finally(() => { if (!disposed) setSaffireLoading(false); });
    return () => { disposed = true; };
  }, [node, isSaffirePro40]);

  useEffect(() => {
    setRemoteLink(null);
    setRemoteError("");
    if (section !== "Web" || !websocketsEnabled || !remoteEnabled || !device.guid || bus === undefined) return;
    let disposed = false;
    let inFlight = false;
    async function refreshUrl() {
      if (inFlight) return;
      inFlight = true;
      try {
        const url = await invoke<string | null>("remote_url", { guid: device.guid, bus: bus.index });
        if (!disposed) { setRemoteLink(url ? { bus: bus.index, url } : null); setRemoteError(""); }
      } catch (reason) {
        if (!disposed) { setRemoteLink(null); setRemoteError(`Remote link: ${String(reason)}`); }
      } finally {
        inFlight = false;
      }
    }
    void refreshUrl();
    const timer = setInterval(() => void refreshUrl(), 3000);
    return () => { disposed = true; clearInterval(timer); };
  }, [section, websocketsEnabled, remoteEnabled, device.guid, bus?.index, hideUnused]);

  // With no visible bus, `remoteLink?.bus === bus?.index` would match two undefined values.
  const remoteUrl = remoteEnabled && remoteLink && remoteLink.bus === bus?.index ? remoteLink.url : null;

  async function savePfireSettings(settings: ProFire2626Settings) {
    if (pfireSaving) return;
    setPfireSaving(true);
    setPfireError("");
    try {
      const updated = await invoke<ProFire2626Settings>("set_pfire2626_settings", { node, settings });
      setPfireSettings(updated);
    } catch (reason) {
      setPfireError(String(reason));
    } finally {
      setPfireSaving(false);
    }
  }

  async function saveSaffireSettings(settings: SaffirePro40Settings) {
    if (saffireSaving) return;
    setSaffireSaving(true);
    setSaffireError("");
    try {
      const updated = await invoke<SaffirePro40Settings>("set_saffire_pro40_settings", { node, settings });
      setSaffireSettings(updated);
    } catch (reason) {
      setSaffireError(String(reason));
    } finally {
      setSaffireSaving(false);
    }
  }

  async function copyDeviceGuid() {
    if (!device.guid) return;
    let copied = false;
    if (navigator.clipboard?.writeText) {
      try {
        await navigator.clipboard.writeText(device.guid);
        copied = true;
      } catch {
        copied = false;
      }
    }
    if (!copied) {
      const field = document.createElement("textarea");
      field.value = device.guid;
      field.setAttribute("readonly", "");
      field.style.position = "fixed";
      field.style.left = "-9999px";
      field.style.top = "0";
      document.body.appendChild(field);
      try {
        field.focus();
        field.select();
        field.setSelectionRange(0, field.value.length);
        copied = document.execCommand("copy");
      } catch {
        copied = false;
      } finally {
        field.remove();
      }
    }
    setGuidCopyStatus(copied ? "GUID copied" : "Could not copy GUID");
  }

  return (
    <section className="device-settings" aria-label={`${device.name} settings`}>
      <span className="eyebrow">{device.name}</span>
      <h1>Settings</h1>
      <nav className="settings-subtabs workspace-tabs" aria-label="Device settings sections">
        {sections.map((name) => (
          <button key={name} type="button" aria-current={section === name ? "page" : undefined}
            className={section === name ? "workspace-tab is-active" : "workspace-tab"}
            onClick={() => setSection(name)}>
            {name}
          </button>
        ))}
      </nav>
      <div className="settings-section">
        {section === "Device" && (
          <section aria-label="Device settings">
            <h2>Device</h2>
            <dl className="device-details">
              <div><dt>Name</dt><dd>{device.name}</dd></div>
              <div><dt>Protocol</dt><dd>{device.protocol ?? "Unknown"}</dd></div>
              <div><dt>Vendor</dt><dd>{device.vendor_name ?? "Unknown"}</dd></div>
              <div><dt>Model</dt><dd>{device.model_name ?? "Unknown"}</dd></div>
              <div><dt>GUID</dt><dd className="device-guid">
                <span>{device.guid ?? "Unavailable"}</span>
                {device.guid && <button type="button" className="device-guid-copy" onClick={() => void copyDeviceGuid()}>Copy GUID</button>}
                {guidCopyStatus && <span role="status">{guidCopyStatus}</span>}
              </dd></div>
            </dl>
            {isProFire2626 && (
              <section className="pfire-settings" aria-label="ProFire 2626 settings">
                <h2>ProFire 2626</h2>
                {pfireError && <p className="device-settings-error" role="alert">{pfireError}</p>}
                {pfireLoading && <p role="status">Loading device settings…</p>}
                {pfireSettings && <>
                  <fieldset className="pfire-hardware-volume" disabled={pfireLoading || pfireSaving}>
                    <legend>Hardware volume knob</legend>
                    {hardwareVolumeLabels.map((label, index) => (
                      <label className="settings-checkbox" key={label}>
                        <input type="checkbox" checked={pfireSettings.hardware_volume[index]}
                          onChange={(event) => {
                            const hardwareVolume = pfireSettings.hardware_volume.map((enabled, pair) =>
                              pair === index ? event.currentTarget.checked : enabled,
                            ) as ProFire2626Settings["hardware_volume"];
                            void savePfireSettings({ ...pfireSettings, hardware_volume: hardwareVolume });
                          }} />
                        {label}
                      </label>
                    ))}
                  </fieldset>
                  <label className="settings-select">
                    <span>ADAT B mode</span>
                    <select value={pfireSettings.adat_b_mode} disabled={pfireSaving}
                      onChange={(event) => void savePfireSettings({
                        ...pfireSettings,
                        adat_b_mode: event.currentTarget.value as ProFire2626Settings["adat_b_mode"],
                      })}>
                      <option value="adat">ADAT</option>
                      <option value="spdif">S/PDIF</option>
                    </select>
                  </label>
                  <label className="settings-select">
                    <span>Standalone mode</span>
                    <select value={pfireSettings.standalone_mode} disabled={pfireSaving}
                      onChange={(event) => void savePfireSettings({
                        ...pfireSettings,
                        standalone_mode: event.currentTarget.value as ProFire2626Settings["standalone_mode"],
                      })}>
                      <option value="ad_da">AD/DA</option>
                      <option value="ad_only">AD only</option>
                    </select>
                  </label>
                </>}
              </section>
            )}
            {isSaffirePro40 && (
              <section className="saffire-settings" aria-label="Saffire PRO 40 settings">
                <h2>Saffire PRO 40</h2>
                {saffireError && <p className="device-settings-error" role="alert">{saffireError}</p>}
                {saffireLoading && <p role="status">Loading device settings…</p>}
                {saffireSettings && <>
                  <label className="settings-select">
                    <span>Optical output mode</span>
                    <select value={saffireSettings.optical_output_mode} disabled={saffireSaving}
                      onChange={(event) => void saveSaffireSettings({
                        ...saffireSettings,
                        optical_output_mode: event.currentTarget.value as SaffirePro40Settings["optical_output_mode"],
                      })}>
                      <option value="adat">ADAT</option>
                      <option value="spdif">S/PDIF</option>
                    </select>
                  </label>
                </>}
              </section>
            )}
          </section>
        )}
        {section === "Mixer" && (
          <section aria-label="Mixer settings">
            <h2>Mixer</h2>
            <button type="button" className={hideUnused ? "settings-action is-active" : "settings-action"}
              aria-pressed={hideUnused} disabled={hideUnusedDisabled}
              onClick={() => onHideUnusedChange(!hideUnused)}>
              Hide unused
            </button>
            <p>Hide mixer channels that are disconnected and buses that have no destination ports assigned.
              A stereo channel stays visible if either side is connected.</p>
            <DeviceStartupSettings guid={device.guid} />
          </section>
        )}
        {section === "Preset" && (
          <section aria-label="Preset settings">
            <h2>Preset</h2>
            <p>Presets for {presetCatalog?.sample_rate ? `${presetCatalog.sample_rate} Hz` : "the current sample rate"} are stored separately for this device.</p>
            {presetLoading && <p role="status">Loading presets…</p>}
            {presetError && <p className="device-settings-error" role="alert">{presetError}</p>}
            <div className="preset-controls">
              <fieldset className="preset-builtins">
                <legend>Built-in presets</legend>
                {(presetCatalog?.builtin_presets ?? []).map((name) => (
                  <button type="button" key={name} title={builtinPresetDescriptions[name]}
                    disabled={presetLoading || presetSaving}
                    onClick={() => onLoadPreset(name, true)}>{name}</button>
                ))}
              </fieldset>
              <div className="preset-user-load">
                <label className="settings-select">
                  <span>User presets</span>
                  <select value={selectedPreset} disabled={presetLoading || presetSaving || !presetCatalog?.user_presets.length}
                    onChange={(event) => setSelectedPreset(event.currentTarget.value)}>
                    <option value="">Select a preset</option>
                    {(presetCatalog?.user_presets ?? []).map((name) => <option key={name} value={name}>{name}</option>)}
                  </select>
                </label>
                <button type="button" disabled={!selectedPreset || presetLoading || presetSaving}
                  onClick={() => onLoadPreset(selectedPreset, false)}>Load</button>
              </div>
              <form className="preset-user-save" onSubmit={(event) => {
                event.preventDefault();
                const name = presetName.trim();
                if (!name || presetLoading || presetSaving) return;
                if (presetCatalog?.user_presets.includes(name)) setConfirmPresetName(name);
                else void onSavePreset(name, false);
              }}>
                <label>
                  <span>Preset name</span>
                  <input value={presetName} maxLength={80} disabled={presetLoading || presetSaving}
                    onChange={(event) => setPresetName(event.currentTarget.value)} />
                </label>
                <button type="submit" disabled={!presetName.trim() || presetLoading || presetSaving}>Save</button>
              </form>
            </div>
            {confirmPresetName !== null && (
              <div className="preset-confirm-backdrop">
                <section className="preset-confirm" role="alertdialog" aria-modal="true" aria-labelledby="preset-confirm-title">
                  <h3 id="preset-confirm-title">Preset already exists</h3>
                  <p>Overwrite “{confirmPresetName}”?</p>
                  <div>
                    <button type="button" disabled={presetSaving} onClick={() => setConfirmPresetName(null)}>Cancel</button>
                    <button type="button" disabled={presetSaving} onClick={() => {
                      const name = confirmPresetName;
                      setConfirmPresetName(null);
                      void onSavePreset(name, true);
                    }}>Save</button>
                  </div>
                </section>
              </div>
            )}
          </section>
        )}
        {section === "Web" && websocketsEnabled && (
          <section aria-label="Web settings">
            <h2>Remote mixer</h2>
            <p>Keep this device window open, connect your phone or tablet to the same network,
              and scan the QR code to open the selected mixer bus. You can switch buses in the browser.</p>
            <p>The connection is unencrypted and has no authentication. Anyone who can reach the server
              can control the mixer, including from outside the local network if network or firewall rules allow it.
              Use it only on a trusted network.</p>
            {!remoteEnabled ? <p role="status">Remote server is not running. Enable it in application Settings.</p>
              : !device.guid ? <p role="status">Remote control is unavailable: the device has no GUID.</p>
              : !mixerLoaded || matrix?.node !== node ? <p role={mixerError ? "alert" : "status"}>{mixerError || "Reading mixer configuration…"}</p>
              : buses.length === 0 ? <p role="status">No mixer buses are available.</p>
              : <>
                <label className="settings-select">
                  <span>Bus to open</span>
                  <select value={bus?.index} onChange={(event) => setSelectedBus(Number(event.currentTarget.value))}>
                    {buses.map((entry) => <option key={entry.index} value={entry.index}>{entry.label}</option>)}
                  </select>
                </label>
                {remoteError ? <p className="device-settings-error" role="alert">{remoteError}</p>
                  : remoteUrl ? <div className="remote-qr">
                    <QRCodeSVG value={remoteUrl} size={180} marginSize={4} aria-label={`Remote control for ${bus?.label}`} />
                    <span>Or open this address in your browser:</span>
                    <code>{remoteUrl}</code>
                  </div>
                  : <p role="status">Preparing remote link…</p>}
              </>}
          </section>
        )}
      </div>
    </section>
  );
}
