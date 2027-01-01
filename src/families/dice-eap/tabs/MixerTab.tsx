import { invoke } from "@tauri-apps/api/core";
import { useEffect, useId, useRef, useState, useSyncExternalStore, type CSSProperties } from "react";
import { createPortal } from "react-dom";
import { ChannelLabelInput } from "../../../components/ChannelLabelInput";
import { useControlSurface, type SurfaceCommand, type SurfaceStrip } from "../../../surface";
import type { DeviceInfo, RouterPort, RouterState } from "../../../types";
import {
  busDestinationRouteUpdates,
  busDestinationSelection,
  channelPeak,
  copySourceBusTabs,
  masterPeaks,
  mixerBusHasDestination,
  mixerBusTabs,
  mixerInputIsConnected,
} from "../mixerMath";
import { matrixStore, useMatrixStore, useRouterState } from "../matrixStore";

const MIN_DB = -60;

function displayDb(value: number | null): string {
  return value === null ? "−∞" : `${value.toFixed(1)}`;
}

function meterLevel(db: number | null): number {
  return db === null ? 0 : Math.max(0, Math.min(100, (db + 60) / 60 * 100));
}

function PeakMeter({ read, label }: { read: () => (number | null)[]; label: string }) {
  // Subscribes on its own and re-renders only on a visible (0.5%) change.
  const snapshot = () => read().map((db) => Math.round(meterLevel(db) * 2) / 2).join(",");
  const levels = useSyncExternalStore(matrixStore.subscribeMeters, snapshot, snapshot);
  return (
    <div className="strip-meters" aria-label={label}>
      {levels.split(",").map((level, index) => (
        <div className="strip-meter" key={index}>
          <div className="strip-meter-fill" style={{ "--level": `${level}%` } as CSSProperties} />
        </div>
      ))}
    </div>
  );
}

export function Fader({ value, max, label, onChange, intervalMs = 0 }: {
  value: number | null;
  max: number;
  label: string;
  onChange: (value: number | null) => void;
  intervalMs?: number;
}) {
  const rail = useRef<HTMLDivElement>(null);
  const latestValue = useRef(value);
  const changeRef = useRef(onChange);
  const lastEmitAt = useRef(0);
  const pendingTimer = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);
  const dragging = useRef(false);
  const hoverTimer = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);
  const [displayValue, setDisplayValue] = useState(value);
  const [tooltip, setTooltip] = useState<{ x: number; y: number } | null>(null);
  const tooltipId = useId();
  const progress = Math.max(0, Math.min(1, ((displayValue ?? MIN_DB) - MIN_DB) / (max - MIN_DB)));
  const ticks = [...new Set([max, 0, -12, -24, -36, -48, MIN_DB])].filter((tick) => tick <= max);

  useEffect(() => { changeRef.current = onChange; }, [onChange]);
  useEffect(() => {
    if (!dragging.current && !pendingTimer.current) {
      latestValue.current = value;
      setDisplayValue(value);
    }
  }, [value]);

  function clearPendingTimer() {
    if (pendingTimer.current) clearTimeout(pendingTimer.current);
    pendingTimer.current = undefined;
  }

  function emitLatest() {
    clearPendingTimer();
    lastEmitAt.current = Date.now();
    changeRef.current(latestValue.current);
  }

  function setFaderValue(next: number | null, immediate = false) {
    if (!immediate && Object.is(next, latestValue.current)) return;
    latestValue.current = next;
    setDisplayValue(next);

    if (intervalMs <= 0) {
      lastEmitAt.current = Date.now();
      changeRef.current(next);
      return;
    }
    if (immediate) {
      emitLatest();
      return;
    }

    const remaining = intervalMs - (Date.now() - lastEmitAt.current);
    if (remaining <= 0 && !pendingTimer.current) {
      emitLatest();
    } else if (!pendingTimer.current) {
      pendingTimer.current = setTimeout(emitLatest, Math.max(0, remaining));
    }
  }

  useEffect(() => () => {
    clearPendingTimer();
    if (hoverTimer.current) clearTimeout(hoverTimer.current);
  }, []);

  useEffect(() => {
    const element = rail.current;
    if (!element) return;
    function handleWheel(event: WheelEvent) {
      if (event.deltaY === 0) return;
      event.preventDefault();
      const step = 0.5;
      const next = Math.round(Math.max(MIN_DB, Math.min(max,
        (latestValue.current ?? MIN_DB) + (event.deltaY < 0 ? step : -step),
      )) * 10) / 10;
      setFaderValue(next <= MIN_DB ? null : next);
    }
    element.addEventListener("wheel", handleWheel, { passive: false });
    return () => element.removeEventListener("wheel", handleWheel);
  }, [max, intervalMs]);

  function clearTooltip() {
    if (hoverTimer.current) clearTimeout(hoverTimer.current);
    hoverTimer.current = undefined;
    setTooltip(null);
  }

  function queueTooltip(event: React.PointerEvent<HTMLInputElement>) {
    if (event.currentTarget.hasPointerCapture(event.pointerId)) {
      clearTooltip();
      return;
    }
    const { clientX: x, clientY: y } = event;
    if (hoverTimer.current) clearTimeout(hoverTimer.current);
    setTooltip(null);
    hoverTimer.current = setTimeout(() => setTooltip({ x, y }), 1000);
  }

  function positionFor(event: React.PointerEvent<HTMLInputElement>) {
    const bounds = rail.current?.getBoundingClientRect();
    if (!bounds) return;
    const position = Math.max(0, Math.min(1, (bounds.bottom - 15 - event.clientY) / Math.max(1, bounds.height - 30)));
    const next = Math.round((MIN_DB + position * (max - MIN_DB)) * 10) / 10;
    setFaderValue(next <= MIN_DB ? null : next);
  }

  function modifier(event: React.PointerEvent<HTMLInputElement>) {
    if (event.button !== 0) return;
    clearTooltip();
    event.preventDefault();
    dragging.current = true;
    if (event.altKey || event.ctrlKey || event.metaKey || event.shiftKey) {
      setFaderValue(event.altKey ? null : event.ctrlKey || event.metaKey ? -12 : max, true);
    } else {
      event.currentTarget.focus();
      event.currentTarget.setPointerCapture(event.pointerId);
      positionFor(event);
    }
  }
  return (
    <div className="strip-fader" ref={rail}>
      <div className="strip-fader-slot" aria-hidden="true" />
      {ticks.map((tick) => {
        const tickProgress = (tick - MIN_DB) / (max - MIN_DB);
        return <span className="strip-fader-tick" key={tick} aria-hidden="true"
          style={{ top: `calc(${(1 - tickProgress) * 100}% + ${30 * tickProgress - 15}px)` }}>
          <span>{tick === MIN_DB ? "−∞" : tick > 0 ? `+${tick}` : tick}</span>
        </span>;
      })}
      <span className="strip-fader-cap" aria-hidden="true"
        style={{ top: `calc(${(1 - progress) * 100}% - ${(1 - progress) * 30}px)` }} />
      <input
        aria-label={label}
        aria-describedby={tooltip ? tooltipId : undefined}
        aria-valuetext={displayValue === null ? "minus infinity" : `${displayValue.toFixed(1)} dB`}
        className="strip-fader-input"
        type="range"
        min={MIN_DB}
        max={max}
        step={0.1}
        value={displayValue ?? MIN_DB}
        onChange={(event) => {
          const next = Number(event.currentTarget.value);
          setFaderValue(next <= MIN_DB ? null : next);
        }}
        onPointerDown={modifier}
        onPointerEnter={queueTooltip}
        onPointerLeave={clearTooltip}
        onPointerMove={(event) => {
          if (event.currentTarget.hasPointerCapture(event.pointerId)) positionFor(event);
          else queueTooltip(event);
        }}
        onPointerUp={(event) => {
          if (event.currentTarget.hasPointerCapture(event.pointerId)) event.currentTarget.releasePointerCapture(event.pointerId);
          if (intervalMs > 0) emitLatest();
          dragging.current = false;
          queueTooltip(event);
        }}
        onPointerCancel={() => {
          if (intervalMs > 0) emitLatest();
          dragging.current = false;
          clearTooltip();
        }}
        onDoubleClick={(event) => { event.preventDefault(); setFaderValue(0, true); }}
      />
      {tooltip && createPortal(
        <div id={tooltipId} className="rotary-tooltip" role="tooltip" style={{
          left: Math.max(8, Math.min(tooltip.x + 12, window.innerWidth - 214)),
          top: Math.max(8, Math.min(tooltip.y + 12, window.innerHeight - 145)),
        }}>
          <strong>{displayDb(displayValue)} dB</strong>
          <span>Double-click: 0 dB</span>
          <span>Shift + click: {max > 0 ? "+" : ""}{max} dB</span>
          <span>Ctrl + click: −12 dB</span>
          <span>Alt + click: −∞</span>
          <span>Wheel: 0.5 dB</span>
        </div>,
        document.body,
      )}
    </div>
  );
}

export function PanControl({ value, label, onChange }: { value: number; label: string; onChange: (value: number) => void }) {
  const [editing, setEditing] = useState(false);
  const [text, setText] = useState("");
  const [hover, setHover] = useState(false);
  const timer = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);
  useEffect(() => () => { if (timer.current) clearTimeout(timer.current); }, []);
  const percent = Math.round(value * 100);
  const panPosition = (percent + 100) / 2;
  const panStyle = {
    "--pan-start": `${Math.min(50, panPosition)}%`,
    "--pan-end": `${Math.max(50, panPosition)}%`,
  } as CSSProperties;
  const description = percent === 0 ? "C" : `${Math.abs(percent)}% ${percent < 0 ? "L" : "R"}`;
  function apply() {
    const number = Number(text);
    if (text.trim() && Number.isFinite(number)) onChange(Math.max(-100, Math.min(100, number)) / 100);
    setEditing(false);
  }
  return (
    <div className="strip-pan" onMouseEnter={() => { timer.current = setTimeout(() => setHover(true), 1000); }}
      onMouseLeave={() => { if (timer.current) clearTimeout(timer.current); setHover(false); }}>
      {editing ? (
        <input aria-label={`${label} value`} className="strip-pan-editor" type="number" min="-100" max="100"
          value={text} autoFocus onChange={(event) => setText(event.currentTarget.value)} onBlur={apply}
          onKeyDown={(event) => { if (event.key === "Enter") event.currentTarget.blur(); if (event.key === "Escape") setEditing(false); }} />
      ) : (
        <input aria-label={label} className="strip-pan-slider" style={panStyle} type="range" min="-100" max="100" value={percent}
          onChange={(event) => onChange(Number(event.currentTarget.value) / 100)}
          onDoubleClick={() => onChange(0)}
          onContextMenu={(event) => { event.preventDefault(); setHover(false); setText(String(percent)); setEditing(true); }} />
      )}
      {hover && !editing && <span className="strip-pan-tooltip" role="tooltip">{description}</span>}
    </div>
  );
}

function sourceGroups(sources: RouterPort[]): [string, RouterPort[]][] {
  const groups = new Map<string, RouterPort[]>();
  for (const source of sources) {
    const group = groups.get(source.group) ?? [];
    group.push(source);
    groups.set(source.group, group);
  }
  return [...groups.entries()];
}

function SourceSelector({ node, router, col, stereo, label, onError }: {
  node: string; router: RouterState | null; col: number; stereo: boolean; label: string; onError: (message: string) => void;
}) {
  const [busy, setBusy] = useState(false);
  const destinationId = router?.matrix_input_port_ids[col];
  const partnerDestination = stereo ? router?.matrix_input_port_ids[col + 1] : undefined;
  const current = router?.destinations.find((destination) => destination.port.id === destinationId)?.source_id ?? "";
  const right = router?.destinations.find((destination) => destination.port.id === partnerDestination)?.source_id ?? "";
  const sources = router?.sources ?? [];
  const pairs = sources.filter((source) => source.stereo_partner_id && sources.some((candidate) => candidate.id === source.stereo_partner_id));
  const validPair = pairs.some((source) => source.id === current && source.stereo_partner_id === right);
  const selected = stereo && (current || right) && !validPair ? "__custom__" : current;

  async function change(value: string) {
    if (!destinationId || !router) return;
    setBusy(true);
    try {
      let updated = router;
      if (current !== value) {
        updated = await invoke<RouterState>("set_route", { node, destinationId, sourceId: value || null });
        matrixStore.setRouterState(updated);
      }
      if (stereo && partnerDestination) {
        const partner = value ? sources.find((source) => source.id === value)?.stereo_partner_id ?? null : null;
        if (right !== (partner ?? "")) {
          updated = await invoke<RouterState>("set_route", { node, destinationId: partnerDestination, sourceId: partner });
          matrixStore.setRouterState(updated);
        }
      }
      matrixStore.persist();
      onError("");
    } catch (reason) {
      onError(reason instanceof Error ? reason.message : String(reason));
      try {
        matrixStore.setRouterState(await invoke<RouterState>("get_router_state", { node }));
        matrixStore.persist();
      } catch (refreshError) {
        onError(`${String(reason)}; ${String(refreshError)}`);
      }
    } finally {
      setBusy(false);
    }
  }

  return (
    <select aria-label={`Source for ${label}`} className="strip-source" disabled={!destinationId || busy}
      value={selected} title={label} onChange={(event) => void change(event.currentTarget.value)}>
      <option value="">Disconnected</option>
      {selected === "__custom__" && <option value="__custom__" disabled>Custom routing</option>}
      {sourceGroups(stereo ? pairs : sources).map(([group, entries]) => (
        <optgroup key={group} label={group}>
          {entries.map((source) => {
            const partner = stereo ? sources.find((candidate) => candidate.id === source.stereo_partner_id) : undefined;
            return <option key={source.id} value={source.id}>{partner ? `${source.label} / ${partner.label}` : source.label}</option>;
          })}
        </optgroup>
      ))}
    </select>
  );
}

function DestinationSelector({ node, router, row, stereo, label, onError }: {
  node: string; router: RouterState | null; row: number; stereo: boolean; label: string; onError: (message: string) => void;
}) {
  const [busy, setBusy] = useState(false);
  const { outputId, ports, pairs, selected } = busDestinationSelection(router, row, stereo);

  async function change(value: string) {
    if (!outputId || !router) return;
    const updates = busDestinationRouteUpdates(router, row, stereo, value);
    if (updates.length === 0) return;
    setBusy(true);
    try {
      for (const update of updates) {
        const updated = await invoke<RouterState>("set_route", {
          node,
          destinationId: update.destinationId,
          sourceId: update.sourceId,
        });
        matrixStore.setRouterState(updated);
      }
      matrixStore.persist();
      onError("");
    } catch (reason) {
      onError(reason instanceof Error ? reason.message : String(reason));
      try {
        matrixStore.setRouterState(await invoke<RouterState>("get_router_state", { node }));
        matrixStore.persist();
      } catch (refreshError) {
        onError(`${String(reason)}; ${String(refreshError)}`);
      }
    } finally {
      setBusy(false);
    }
  }

  return (
    <select aria-label={`Destination for ${label}`} className="strip-source" disabled={!outputId || busy}
      value={selected} title={label} onChange={(event) => void change(event.currentTarget.value)}>
      <option value="">Disconnected</option>
      {selected === "__custom__" && <option value="__custom__" disabled>Custom destination</option>}
      {sourceGroups(stereo ? pairs : ports).map(([group, entries]) => (
        <optgroup key={group} label={group}>
          {entries.map((port) => {
            const partner = stereo ? ports.find((candidate) => candidate.id === port.stereo_partner_id) : undefined;
            return <option key={port.id} value={port.id}>{partner ? `${port.label} / ${partner.label}` : port.label}</option>;
          })}
        </optgroup>
      ))}
    </select>
  );
}

function CopyBusControl({ choices, row, onError }: {
  choices: { index: number; label: string }[]; row: number; onError: (message: string) => void;
}) {
  const [choosing, setChoosing] = useState(false);
  if (!choosing) {
    return <div className="strip-actions"><button type="button" disabled={choices.length === 0}
      title={choices.length ? "Copy input channel settings from another bus" : "No matching visible buses"}
      onClick={() => setChoosing(true)}>Copy from…</button></div>;
  }
  return <select className="strip-source" aria-label="Copy from bus" autoFocus defaultValue=""
    onBlur={() => setChoosing(false)}
    onChange={(event) => {
      const value = event.currentTarget.value;
      if (!value) return;
      try {
        matrixStore.copyBusChannels(Number(value), row);
        onError("");
      } catch (reason) {
        onError(reason instanceof Error ? reason.message : String(reason));
      }
      setChoosing(false);
    }}>
    <option value="" disabled>Copy from…</option>
    {choices.map((choice) => <option key={choice.index} value={choice.index}>{choice.label}</option>)}
  </select>;
}

export function MixerTab({ active, device, node, hideUnused = false }: {
  active: boolean; device: DeviceInfo; node: string; hideUnused?: boolean;
}) {
  const { matrix, mixer, mixerLoaded, mixerError } = useMatrixStore();
  const routerState = useRouterState();
  const [selectedRow, setSelectedRow] = useState(0);
  const [routeError, setRouteError] = useState("");
  const [editingBus, setEditingBus] = useState<number | null>(null);
  const [busName, setBusName] = useState("");
  const router = routerState?.node === node ? routerState : null;
  const [selectedCol, setSelectedCol] = useState<number | null>(null);

  const surface = mixer && matrix && mixerLoaded && active ? (() => {
    const tabs = mixerBusTabs(mixer.buses);
    const visible = hideUnused && router ? tabs.filter((tab) => mixerBusHasDestination(router, mixer, tab.index)) : tabs;
    const row = (visible.find((tab) => tab.index === selectedRow) ?? visible[0])?.index;
    const bus = row === undefined ? undefined : mixer.buses[row];
    if (row === undefined || !bus) return null;
    const busStereo = bus.stereo && !!mixer.buses[row + 1];
    const strips: SurfaceStrip[] = [];
    const meters: (() => number | null)[] = [];
    bus.channels.forEach((channel, col) => {
      if (col > 0 && bus.channels[col - 1].stereo) return;
      const linked = channel.stereo && !!bus.channels[col + 1];
      if (hideUnused && router && !mixerInputIsConnected(router, col, linked)) return;
      const names = matrix.column_labels;
      const sourceLabel = linked ? `${names[col]} / ${names[col + 1]}` : names[col];
      meters.push(() => {
        const peaks = (linked ? [col, col + 1] : [col]).map((input, index) => channelPeak(
          matrixStore.getInputPeak(input), channel, bus, col, busStereo && linked && index === 1 ? 1 : 0,
        )).filter((peak): peak is number => peak !== null);
        return peaks.length ? Math.max(...peaks) : null;
      });
      strips.push({
        id: String(col), name: channel.label ?? sourceLabel,
        fader_db: channel.fader_db ?? MIN_DB,
        pan: busStereo ? channel.pan : null,
        aux_db: null,
        muted: channel.muted, solo: channel.solo, selected: selectedCol === col,
        meter_db: null,
      });
    });
    const master: SurfaceStrip = {
      id: "master", name: "Master", fader_db: bus.master_db ?? MIN_DB, pan: null, aux_db: null,
      muted: false, solo: false, selected: false, meter_db: null,
    };
    return { row, strips, master, readMeters: () => meters.map((read) => read()) };
  })() : null;

  useControlSurface(surface?.strips ?? null, (command: SurfaceCommand) => {
    if (!surface) return;
    const { row } = surface;
    const db = (value: number) => (value <= MIN_DB ? null : value);
    if (command.strip === "master") {
      if (command.type === "fader") matrixStore.updateBus(row, { master_db: db(command.value_db) });
      return;
    }
    const col = Number(command.strip);
    switch (command.type) {
      case "fader": matrixStore.updateChannel(row, col, { fader_db: db(command.value_db) }); break;
      case "pan": matrixStore.updateChannel(row, col, { pan: command.value }); break;
      case "mute": matrixStore.updateChannel(row, col, { muted: command.enabled }); break;
      case "solo": matrixStore.updateChannel(row, col, { solo: command.enabled }); break;
      case "select": setSelectedCol(col); break;
    }
  }, surface?.master ?? null, surface && { subscribe: matrixStore.subscribeMeters, read: surface.readMeters });

  useEffect(() => {
    if (!active) return;
    let disposed = false;
    void invoke<RouterState>("get_router_state", { node }).then((state) => {
      if (!disposed) matrixStore.setRouterState(state);
    }).catch((reason: unknown) => {
      if (!disposed) setRouteError(reason instanceof Error ? reason.message : String(reason));
    });
    return () => { disposed = true; };
  }, [active, node]);

  if (!matrix || !mixer || !mixerLoaded) {
    return <div className={`matrix-state-message${mixerError ? " matrix-state-message--error" : ""}`} role={mixerError ? "alert" : undefined}>
      {mixerError ? <><strong>Mixer unavailable</strong><span>{mixerError}</span></> : "Reading mixer configuration…"}
    </div>;
  }
  const allTabs = mixerBusTabs(mixer.buses);
  const tabs = hideUnused && router
    ? allTabs.filter((tab) => mixerBusHasDestination(router, mixer, tab.index))
    : allTabs;
  const selectedTab = tabs.find((tab) => tab.index === selectedRow) ?? tabs[0];
  if (!selectedTab) {
    return (
      <section className="mixer-tab" aria-label={`${device.name} mixer`}>
        <div className="mixer-empty" role="status">
          {hideUnused && router ? "No mixer buses have destination ports assigned." : "No mixer buses are available."}
        </div>
      </section>
    );
  }
  const row = selectedTab.index;
  const bus = mixer.buses[row];
  if (!bus) return null;
  const stereo = bus.stereo && !!mixer.buses[row + 1];
  const sourceNames = matrix.column_labels;
  const readMasterLevels = () => masterPeaks(row, stereo, router, matrixStore.getDestinationPeak);

  return (
    <section className="mixer-tab" aria-label={`${device.name} mixer`}>
      <div className="mixer-bus-tabs" role="tablist" aria-label="Mix buses">
        {tabs.map((tab) => editingBus === tab.index ? (
          <input key={tab.index} className="mixer-bus-rename" aria-label="Bus name" autoFocus value={busName}
            onChange={(event) => setBusName(event.currentTarget.value)}
            onBlur={() => { matrixStore.updateBus(tab.index, { label: busName.trim() || null }, false); setEditingBus(null); }}
            onKeyDown={(event) => { if (event.key === "Enter") event.currentTarget.blur(); if (event.key === "Escape") setEditingBus(null); }} />
        ) : (
          <button type="button" role="tab" key={tab.index} aria-selected={row === tab.index}
            className={row === tab.index ? "mixer-bus-tab is-active" : "mixer-bus-tab"}
            onClick={() => setSelectedRow(tab.index)} onDoubleClick={() => { setEditingBus(tab.index); setBusName(mixer.buses[tab.index].label ?? ""); }}
            title={tab.label}>{tab.label}</button>
        ))}
      </div>
      {(mixerError || routeError) && <div className="mixer-error" role="alert">{mixerError || routeError}</div>}
      <div className="mixer-body">
        <div className="mixer-channels">
          {bus.channels.map((channel, col) => {
            if (col > 0 && bus.channels[col - 1].stereo) return null;
            const linked = channel.stereo && !!bus.channels[col + 1];
            if (hideUnused && router && !mixerInputIsConnected(router, col, linked)) return null;
            const sourceLabel = linked ? `${sourceNames[col]} / ${sourceNames[col + 1]}` : sourceNames[col];
            const readLevels = () => (linked ? [col, col + 1] : [col]).map((input, idx) => {
              const targetRow = stereo && linked && idx === 1 ? row + 1 : row;
              return channelPeak(
                matrixStore.getInputPeak(input),
                channel,
                bus,
                col,
                targetRow - row,
              );
            });
            return (
              <article className={`mixer-strip${linked ? " is-stereo" : ""}${selectedCol === col ? " is-selected" : ""}`} key={col}>
                <SourceSelector node={node} router={router} col={col} stereo={linked} label={sourceLabel} onError={setRouteError} />
                <div className="strip-top-controls">
                  <button type="button" title="Stereo link" aria-label={`Stereo link ${sourceLabel}`} aria-pressed={linked}
                    disabled={col + 1 >= bus.channels.length || (!linked && !!bus.channels[col + 1]?.stereo)}
                    onClick={() => matrixStore.setChannelStereo(row, col, !linked)}>Stereo</button>
                  <button type="button" title="Pre-Fader Meter" aria-label={`Pre-Fader Meter ${sourceLabel}`} aria-pressed={channel.pfm}
                    onClick={() => matrixStore.updateChannel(row, col, { pfm: !channel.pfm }, false)}>PFM</button>
                </div>
                {stereo ? <PanControl label={`${linked ? "Balance" : "Pan"} ${sourceLabel}`} value={channel.pan} onChange={(pan) => matrixStore.updateChannel(row, col, { pan })} /> : <div className="strip-pan-spacer" />}
                <div className="strip-fader-area">
                  <Fader label={`Fader ${sourceLabel}`} value={channel.fader_db} max={6}
                    onChange={(fader_db) => matrixStore.updateChannel(row, col, { fader_db })} />
                  <PeakMeter read={readLevels} label={`Level ${sourceLabel}`} />
                </div>
                <output className="strip-value">{displayDb(channel.fader_db)}</output>
                <div className="strip-actions">
                  <button type="button" title="Solo" aria-label={`Solo ${sourceLabel}`} aria-pressed={channel.solo}
                    onClick={() => matrixStore.updateChannel(row, col, { solo: !channel.solo })}>S</button>
                  <button type="button" title="Mute" aria-label={`Mute ${sourceLabel}`} aria-pressed={channel.muted}
                    onClick={() => matrixStore.updateChannel(row, col, { muted: !channel.muted })}>M</button>
                </div>
                <ChannelLabelInput value={channel.label ?? sourceLabel} label={`Channel label ${col + 1}`}
                  colorId={channel.label_color ?? null}
                  onSave={(label) => matrixStore.updateChannel(row, col, { label: label || null }, false)}
                  onColorChange={(label_color) => matrixStore.updateChannel(row, col, { label_color }, false)} />
              </article>
            );
          })}
        </div>
        <aside className={`mixer-master${stereo ? " is-stereo" : ""}`} aria-label="Master">
          <DestinationSelector node={node} router={router} row={row} stereo={stereo} label={selectedTab.label} onError={setRouteError} />
          <div className="strip-top-controls">
            <button type="button" title="Stereo bus link" aria-pressed={stereo} disabled={row + 1 >= mixer.buses.length || (!stereo && !!mixer.buses[row + 1]?.stereo)}
              onClick={() => matrixStore.setBusStereo(row, !stereo)}>Stereo</button>
          </div>
          <div className="strip-pan-spacer" />
          <div className="strip-fader-area">
            <Fader label="Master fader" value={bus.master_db} max={6} intervalMs={100} onChange={(master_db) => matrixStore.updateBus(row, { master_db })} />
            <PeakMeter read={readMasterLevels} label="Master level" />
          </div>
          <output className="strip-value">{displayDb(bus.master_db)}</output>
          <CopyBusControl key={row} row={row} choices={copySourceBusTabs(mixer, row, router, hideUnused)} onError={setRouteError} />
          <div className="master-footer">MASTER</div>
        </aside>
      </div>
    </section>
  );
}