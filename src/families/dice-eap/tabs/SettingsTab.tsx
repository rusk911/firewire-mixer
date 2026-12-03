import { invoke } from "@tauri-apps/api/core";
import { useEffect, useState } from "react";
import { QRCodeSVG } from "qrcode.react";
import type { DeviceInfo } from "../../../types";
import { useMatrixStore, useRouterState } from "../matrixStore";
import { mixerBusHasDestination, mixerBusTabs } from "../mixerMath";

type SettingsSection = "Device" | "Mixer" | "Preset" | "Web";

export function SettingsTab({ device, node, remoteEnabled, websocketsEnabled, hideUnused, hideUnusedDisabled, onHideUnusedChange }: {
  device: DeviceInfo;
  node: string;
  remoteEnabled: boolean;
  websocketsEnabled: boolean;
  hideUnused: boolean;
  hideUnusedDisabled: boolean;
  onHideUnusedChange: (enabled: boolean) => void;
}) {
  const { matrix, mixer, mixerLoaded, mixerError } = useMatrixStore();
  const routerState = useRouterState();
  const [section, setSection] = useState<SettingsSection>("Device");
  const [selectedBus, setSelectedBus] = useState(0);
  const [remoteLink, setRemoteLink] = useState<{ bus: number; url: string } | null>(null);
  const [remoteError, setRemoteError] = useState("");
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

  const remoteUrl = remoteEnabled && remoteLink?.bus === bus?.index ? remoteLink.url : null;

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
              <div><dt>GUID</dt><dd>{device.guid ?? "Unavailable"}</dd></div>
            </dl>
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
          </section>
        )}
        {section === "Preset" && (
          <section aria-label="Preset settings">
            <h2>Preset</h2>
            <p>Preset management is not available yet.</p>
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
