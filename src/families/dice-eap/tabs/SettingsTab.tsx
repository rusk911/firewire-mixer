import { invoke } from "@tauri-apps/api/core";
import { useEffect, useState } from "react";
import { QRCodeSVG } from "qrcode.react";
import type { DeviceInfo } from "../../../types";
import { useMatrixStore } from "../matrixStore";
import { mixerBusTabs } from "../mixerMath";

export function SettingsTab({ device, node, remoteEnabled }: { device: DeviceInfo; node: string; remoteEnabled: boolean }) {
  const { matrix, mixer, mixerLoaded, mixerError } = useMatrixStore();
  const [selectedBus, setSelectedBus] = useState(0);
  const [remoteLink, setRemoteLink] = useState<{ bus: number; url: string } | null>(null);
  const [remoteError, setRemoteError] = useState("");
  const buses = mixerLoaded && matrix?.node === node && mixer ? mixerBusTabs(mixer.buses) : [];
  const bus = buses.find((candidate) => candidate.index === selectedBus) ?? buses[0];

  useEffect(() => {
    setRemoteLink(null);
    setRemoteError("");
    if (!remoteEnabled || !device.guid || bus === undefined) return;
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
  }, [remoteEnabled, device.guid, bus?.index]);

  const remoteUrl = remoteEnabled && remoteLink?.bus === bus?.index ? remoteLink.url : null;

  return (
    <section className="device-settings" aria-label={`${device.name} settings`}>
      <span className="eyebrow">{device.name}</span>
      <h1>Settings</h1>
      <h2>Remote mixer</h2>
      <p>Enable the server in application Settings → System → Enable websockets server.
        Keep this device window open, connect your phone or tablet to the same network,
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
  );
}
