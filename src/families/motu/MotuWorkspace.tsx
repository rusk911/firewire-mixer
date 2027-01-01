import { invoke } from "@tauri-apps/api/core";
import { useEffect, useRef, useState, type CSSProperties } from "react";
import { ChannelLabelInput } from "../../components/ChannelLabelInput";

interface Channel {
  label: string;
  gain: number;
  pan: number;
  mute: boolean;
  solo: boolean;
  stereo: boolean;
  custom_label: string | null;
  label_color: string | null;
}

interface Bus {
  label: string;
  destination: number;
  gain: number;
  mute: boolean;
  channels: Channel[];
}

interface MixerState {
  name: string;
  guid: string;
  destinations: { value: number; label: string }[];
  buses: Bus[];
}

type MixerCommand =
  | { type: "channel_gain" | "channel_pan" | "pair_gain" | "pair_pan"; bus: number; channel: number; value: number }
  | { type: "channel_mute" | "channel_solo" | "pair_mute" | "pair_solo" | "channel_stereo"; bus: number; channel: number; value: boolean }
  | { type: "channel_label" | "channel_color"; bus: number; channel: number; value: string | null }
  | { type: "bus_label"; bus: number; value: string | null }
  | { type: "bus_gain" | "bus_destination"; bus: number; value: number }
  | { type: "bus_mute"; bus: number; value: boolean };

function message(error: unknown): string {
  return error instanceof Error ? error.message : String(error);
}

function displayValue(value: number): number {
  return Math.round(value * 100 / 128);
}

function hardwareValue(value: number): number {
  return Math.round(value * 128 / 100);
}

function NativeSlider({ value, label, vertical = false, disabled, mixed = false, onCommit }: {
  value: number; label: string; vertical?: boolean; disabled: boolean; mixed?: boolean; onCommit: (value: number) => void;
}) {
  const [draft, setDraft] = useState(value);
  const current = useRef(value);
  const dragging = useRef(false);
  const dirty = useRef(false);
  const pointerStart = useRef<{ x: number; y: number; mouse: boolean } | null>(null);
  const pendingClick = useRef<{ timer: ReturnType<typeof setTimeout>; commit: () => void; x: number; y: number; time: number } | null>(null);
  const deferredClick = useRef<(() => void) | null>(null);
  const rail = useRef<HTMLDivElement>(null);
  useEffect(() => {
    if (!dragging.current) { current.current = value; setDraft(value); }
  }, [value, disabled]);
  useEffect(() => () => {
    deferredClick.current?.();
    deferredClick.current = null;
    if (pendingClick.current) {
      clearTimeout(pendingClick.current.timer);
      pendingClick.current.commit();
      pendingClick.current = null;
    }
  }, []);

  function commit(click?: { x: number; y: number }) {
    dragging.current = false;
    const changed = dirty.current && (current.current !== value || mixed);
    const next = current.current;
    if (click) {
      const apply = () => { if (changed) onCommit(next); };
      const timer = setTimeout(() => { pendingClick.current = null; apply(); }, 350);
      pendingClick.current = { timer, commit: apply, ...click, time: Date.now() };
    } else if (changed) {
      onCommit(next);
    }
    dirty.current = false;
  }
  function preset(next: number) {
    if (pendingClick.current) {
      clearTimeout(pendingClick.current.timer);
      pendingClick.current = null;
    }
    dragging.current = false;
    dirty.current = false;
    pointerStart.current = null;
    current.current = next;
    setDraft(next);
    if (next !== value || mixed) onCommit(next);
  }
  function position(y: number) {
    const bounds = rail.current?.getBoundingClientRect();
    if (!bounds) return;
    current.current = Math.round(128 * Math.max(0, Math.min(1, (bounds.bottom - 15 - y) / Math.max(1, bounds.height - 30))));
    dirty.current = true;
    setDraft(current.current);
  }
  const input = <input type="range" min={0} max={100} step={100 / 128} value={draft * 100 / 128} aria-label={label}
    aria-valuetext={`${mixed ? "Mixed, " : ""}${displayValue(draft)} of 100`} disabled={disabled}
    className={vertical ? "strip-fader-input" : "strip-pan-slider"}
    style={vertical ? undefined : { "--pan-start": `${Math.min(50, draft / 128 * 100)}%`, "--pan-end": `${Math.max(50, draft / 128 * 100)}%` } as CSSProperties}
    onPointerDown={(event) => {
      if (event.button !== 0) return;
      if (event.altKey || event.ctrlKey || event.metaKey) {
        event.preventDefault();
        preset(event.altKey ? 0 : 96);
        return;
      }
      if (event.pointerType === "mouse" && pendingClick.current
        && Date.now() - pendingClick.current.time <= 350
        && Math.hypot(event.clientX - pendingClick.current.x, event.clientY - pendingClick.current.y) <= 16) {
        event.preventDefault();
        preset(vertical ? 128 : 64);
        return;
      }
      if (pendingClick.current) {
        clearTimeout(pendingClick.current.timer);
        deferredClick.current = pendingClick.current.commit;
        pendingClick.current = null;
      }
      dragging.current = true;
      pointerStart.current = { x: event.clientX, y: event.clientY, mouse: event.pointerType === "mouse" };
      if (vertical) {
        event.preventDefault();
        event.currentTarget.focus();
        event.currentTarget.setPointerCapture(event.pointerId);
        position(event.clientY);
      }
    }}
    onPointerMove={(event) => { if (vertical && event.currentTarget.hasPointerCapture(event.pointerId)) position(event.clientY); }}
    onPointerUp={(event) => {
      if (event.currentTarget.hasPointerCapture(event.pointerId)) event.currentTarget.releasePointerCapture(event.pointerId);
      const start = pointerStart.current;
      pointerStart.current = null;
      deferredClick.current?.();
      deferredClick.current = null;
      if (start) commit(start.mouse && Math.hypot(event.clientX - start.x, event.clientY - start.y) < 5 ? start : undefined);
    }}
    onPointerCancel={() => {
      deferredClick.current?.(); deferredClick.current = null;
      pointerStart.current = null; dragging.current = false; dirty.current = false; current.current = value; setDraft(value);
    }}
    onDoubleClick={(event) => event.preventDefault()}
    onChange={(event) => { dirty.current = true; current.current = hardwareValue(Number(event.currentTarget.value)); setDraft(current.current); }}
    onKeyDown={(event) => {
      if (pendingClick.current && ["ArrowUp", "ArrowDown", "ArrowLeft", "ArrowRight", "Home", "End", "PageUp", "PageDown"].includes(event.key)) {
        clearTimeout(pendingClick.current.timer);
        pendingClick.current = null;
      }
    }}
    onKeyUp={() => commit()}
    onBlur={() => { if (dirty.current) commit(); }} />;
  if (!vertical) return <div className="strip-pan" title={`${mixed ? "Channel pan values differ" : `Pan ${displayValue(draft)} / 100`}; double-click: center; Alt+click: minimum; Ctrl+click: 75%`}>
    {input}{mixed && <span className="motu-pan-mixed" aria-hidden="true">!</span>}
  </div>;
  const progress = draft / 128;
  return <div className="strip-fader" ref={rail} title="Double-click: maximum; Alt+click: minimum; Ctrl+click: 75%">
    <div className="strip-fader-slot" aria-hidden="true" />
    {[100, 75, 50, 25, 0].map((tick) => <span className="strip-fader-tick" key={tick} aria-hidden="true"
      style={{ top: `calc(${(1 - tick / 100) * 100}% + ${30 * tick / 100 - 15}px)` }}><span>{tick}</span></span>)}
    <span className="strip-fader-cap" aria-hidden="true"
      style={{ top: `calc(${(1 - progress) * 100}% - ${(1 - progress) * 30}px)` }} />
    {input}
  </div>;
}

function MatrixCell({ value, label, disabled, onCommit }: {
  value: number; label: string; disabled: boolean; onCommit: (value: number) => void;
}) {
  const [draft, setDraft] = useState(String(displayValue(value)));
  const [invalid, setInvalid] = useState(false);
  useEffect(() => { setDraft(String(displayValue(value))); setInvalid(false); }, [value, disabled]);
  function commit() {
    const text = draft.trim();
    const next = Number(text);
    if (!/^\d+$/.test(text) || !Number.isInteger(next) || next < 0 || next > 100) {
      setInvalid(true);
    } else if (next !== displayValue(value)) {
      setInvalid(false);
      onCommit(hardwareValue(next));
    } else {
      setInvalid(false);
    }
  }
  return <>
    <input className="motu-matrix-cell" type="number" min={0} max={100} step={1}
      aria-label={label} aria-invalid={invalid} value={draft} disabled={disabled}
      onChange={(e) => setDraft(e.currentTarget.value)}
      onBlur={commit} onKeyDown={(e) => { if (e.key === "Enter") e.currentTarget.blur(); }} />
    {invalid && <span className="motu-matrix-error" role="alert">Enter 0–100</span>}
  </>;
}

export function MotuWorkspace({ node }: { node: string | null }) {
  const [state, setState] = useState<MixerState | null>(null);
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);
  const [tab, setTab] = useState<"Mixer" | "Matrix">("Mixer");
  const [selected, setSelected] = useState(0);
  const [editingBus, setEditingBus] = useState<number | null>(null);
  const [busName, setBusName] = useState("");
  const active = useRef(true);
  const currentNode = useRef(node);
  currentNode.current = node;
  const pending = useRef(false);
  const failed = useRef(false);
  const queued = useRef<{ node: string; guid: string; command: MixerCommand }[]>([]);

  useEffect(() => {
    active.current = true;
    failed.current = false;
    setState(null);
    setError("");
    if (node) {
      void invoke<MixerState>("get_motu_mixer", { node }).then(
        (result) => { if (active.current && currentNode.current === node) setState(result); },
        (reason: unknown) => { if (active.current && currentNode.current === node) setError(message(reason)); },
      );
    }
    return () => { active.current = false; };
  }, [node]);

  async function refresh() {
    if (!node || pending.current) return;
    pending.current = true;
    setBusy(true);
    try {
      const result = await invoke<MixerState>("get_motu_mixer", { node });
      if (currentNode.current !== node) return;
      if (state && result.guid !== state.guid) throw new Error("The FireWire device at this path has changed");
      failed.current = false;
      if (active.current) { setState(result); setError(""); }
    } catch (reason) {
      if (currentNode.current !== node) return;
      failed.current = true;
      const discarded = queued.current.length > 0;
      queued.current = [];
      if (active.current) setError(`${message(reason)}${discarded ? ". Pending changes were not applied" : ""}`);
    } finally {
      pending.current = false;
      if (active.current) setBusy(false);
      void drain();
    }
  }

  async function drain() {
    if (pending.current || failed.current || !active.current || queued.current.length === 0) return;
    pending.current = true;
    setBusy(true);
    let job: { node: string; guid: string; command: MixerCommand } | undefined;
    try {
      while (active.current && queued.current.length > 0) {
        job = queued.current.shift();
        if (!job) break;
        if (job.node !== currentNode.current) continue;
        const result = await invoke<MixerState>("set_motu_mixer", job);
        if (active.current && currentNode.current === job.node) setState(result);
      }
    } catch (reason) {
      if (job?.node === currentNode.current) {
        failed.current = true;
        const discarded = queued.current.length > 0;
        queued.current = [];
        if (active.current) setError(`${message(reason)}${discarded ? ". Pending changes were not applied" : ""}`);
      }
    } finally {
      pending.current = false;
      if (active.current) setBusy(false);
      void drain();
    }
  }

  function update(command: MixerCommand) {
    if (!node || !state || !active.current || currentNode.current !== node) return;
    if (failed.current) {
      setError((current) => current.includes("Pending changes were not applied")
        ? current : `${current}. Pending changes were not applied`);
      return;
    }
    queued.current.push({ node, guid: state.guid, command });
    void drain();
  }

  if (!node) return <main className="launch-state">Select a detected device.</main>;
  if (!state) return <main className={`launch-state${error ? " launch-state--error" : ""}`}>
    {error ? <>Mixer unavailable: {error} <button type="button" onClick={() => { void refresh(); }} disabled={busy}>Retry</button></> : "Reading mixer…"}
  </main>;
  const bus = state.buses[selected];
  if (!bus) return <main className="launch-state launch-state--error">No mixer bus is available.</main>;
  const disabled = busy || !!error;

  return <div className="dice-workspace fixed-mixer-preview motu-workspace">
    <header className="fixed-mixer-preview-header">
      <div className="device-identity">
        <span className="device-family-mark" aria-hidden="true">M</span>
        <div className="identity-copy"><span className="eyebrow">MOTU MIXER · EXPERIMENTAL</span><strong>{state.name}</strong></div>
      </div>
      <button type="button" onClick={() => { void refresh(); }} disabled={busy}>Refresh hardware state</button>
    </header>
    <div className="fireface-notice">
      {error && <div role="alert">Mixer operation failed: {error}. Refresh to retry.</div>}
    </div>
    <nav className="workspace-tabs" aria-label="Device workspace">
      {(["Mixer", "Matrix"] as const).map((name) => <button key={name} type="button"
        className={`workspace-tab${tab === name ? " is-active" : ""}`} aria-current={tab === name ? "page" : undefined}
        onClick={() => setTab(name)}>{name}</button>)}
    </nav>
    <main className="workspace-content">
      {tab === "Mixer" ? <section className="mixer-tab" aria-label="Hardware mixer">
        <div className="mixer-bus-tabs" role="tablist" aria-label="Mix buses">
          {state.buses.map((item, index) => editingBus === index ? <input key={index} className="mixer-bus-rename"
            aria-label="Bus name" autoFocus value={busName} disabled={disabled}
            onChange={(event) => setBusName(event.currentTarget.value)}
            onBlur={() => { setEditingBus(null); if (busName.trim() !== item.label) void update({ type: "bus_label", bus: index, value: busName.trim() || null }); }}
            onKeyDown={(event) => { if (event.key === "Enter") event.currentTarget.blur(); if (event.key === "Escape") setEditingBus(null); }} />
            : <button key={index} type="button" role="tab"
            aria-selected={selected === index} className={`mixer-bus-tab${selected === index ? " is-active" : ""}`}
            onClick={() => setSelected(index)} onDoubleClick={() => { if (!disabled) { setEditingBus(index); setBusName(item.label); } }}
            title="Double-click to rename">{item.label}</button>)}
        </div>
        <div className="mixer-body">
          <div className="mixer-channels">{bus.channels.map((channel, index) => {
            if (index > 0 && bus.channels[index - 1].stereo) return null;
            const partner = channel.stereo ? bus.channels[index + 1] : undefined;
            const linked = !!partner;
            const label = partner ? `${channel.label} / ${partner.label}` : channel.label;
            const balance = partner ? Math.round((channel.pan + partner.pan) / 2) : channel.pan;
            const panMixed = !!partner && (channel.pan !== Math.max(0, balance - 64) * 2 || partner.pan !== Math.min(64, balance) * 2);
            const gainMixed = !!partner && channel.gain !== partner.gain;
            const preciseGain = gainMixed && displayValue(channel.gain) === displayValue(partner.gain);
            const gainLabel = (value: number) => preciseGain ? (value * 100 / 128).toFixed(2) : String(displayValue(value));
            const muteMixed = !!partner && channel.mute !== partner.mute;
            const soloMixed = !!partner && channel.solo !== partner.solo;
            return <article className={`mixer-strip${linked ? " is-stereo" : ""}`} key={index}>
              <div className="strip-source fixed-mixer-source" title={label}>{label}</div>
              <div className="strip-top-controls"><button type="button" title="Stereo link (does not change hardware)"
                aria-label={`Stereo link ${label}`} aria-pressed={linked}
                disabled={disabled || index + 1 >= bus.channels.length || (!linked && !!bus.channels[index + 1]?.stereo)}
                onClick={() => { void update({ type: "channel_stereo", bus: selected, channel: index, value: !linked }); }}>Stereo</button></div>
              <NativeSlider value={balance} label={`${linked ? "Balance" : "Pan"} ${label}`} disabled={disabled} mixed={panMixed}
                onCommit={(value) => { void update({ type: linked ? "pair_pan" : "channel_pan", bus: selected, channel: index, value }); }} />
              <div className="strip-fader-area"><NativeSlider value={channel.gain} label={`Fader ${label}`} vertical disabled={disabled} mixed={gainMixed}
                onCommit={(value) => { void update({ type: linked ? "pair_gain" : "channel_gain", bus: selected, channel: index, value }); }} /></div>
              <output className="strip-value" title={gainMixed ? `Left ${gainLabel(channel.gain)}, right ${gainLabel(partner.gain)}` : undefined}>
                {gainMixed ? `${gainLabel(channel.gain)} / ${gainLabel(partner.gain)}` : gainLabel(channel.gain)}
              </output>
              <div className="strip-actions">
                <button type="button" disabled={disabled} title={soloMixed ? "Solo differs between channels" : "Solo"}
                  aria-label={`Solo ${label}`} aria-pressed={soloMixed ? "mixed" : channel.solo}
                  onClick={() => { void update({ type: linked ? "pair_solo" : "channel_solo", bus: selected, channel: index, value: soloMixed || !channel.solo }); }}>S</button>
                <button type="button" disabled={disabled} title={muteMixed ? "Mute differs between channels" : "Mute"}
                  aria-label={`Mute ${label}`} aria-pressed={muteMixed ? "mixed" : channel.mute}
                  onClick={() => { void update({ type: linked ? "pair_mute" : "channel_mute", bus: selected, channel: index, value: muteMixed || !channel.mute }); }}>M</button>
              </div>
              <ChannelLabelInput value={channel.custom_label ?? label} fallback={label} label={`Channel label ${index + 1}`}
                colorId={channel.label_color} disabled={disabled}
                onSave={(value) => { void update({ type: "channel_label", bus: selected, channel: index, value: value || null }); }}
                onColorChange={(value) => { void update({ type: "channel_color", bus: selected, channel: index, value }); }} />
            </article>;
          })}</div>
          <aside className="mixer-master motu-strip" aria-label={`${bus.label} master`}>
            <select className="strip-source" aria-label={`${bus.label} destination`} value={bus.destination} disabled={disabled}
              onChange={(e) => { void update({ type: "bus_destination", bus: selected, value: Number(e.currentTarget.value) }); }}>
              {state.destinations.map((destination) => <option key={destination.value} value={destination.value}>{destination.label}</option>)}
            </select>
            <div className="strip-top-controls"><button type="button" aria-pressed="true" disabled
              title="This hardware mix bus is always stereo">Stereo</button></div>
            <div className="strip-pan-spacer" />
            <div className="strip-fader-area"><NativeSlider value={bus.gain} label={`${bus.label} master fader`} vertical disabled={disabled}
              onCommit={(value) => { void update({ type: "bus_gain", bus: selected, value }); }} /></div>
            <output className="strip-value">{displayValue(bus.gain)}</output>
            <div className="strip-actions"><button type="button" disabled={disabled} aria-pressed={bus.mute}
              onClick={() => { void update({ type: "bus_mute", bus: selected, value: !bus.mute }); }}>Mute</button></div>
            <div className="master-footer">MASTER</div>
          </aside>
        </div>
      </section> : <section className="matrix-tab" aria-label="Mixer gain matrix">
        <div className="matrix-toolbar"><div><strong>Mixer gain matrix</strong>
          <span>Each row is a stereo mix bus; pan and mute are adjusted in Mixer.</span></div></div>
        <div className="matrix-viewport"><table className="motu-matrix">
          <thead><tr><th>Mix / Input</th>{state.buses[0]?.channels.map((channel, col) => <th key={col}>{channel.label}</th>)}</tr></thead>
          <tbody>{state.buses.map((item, row) => <tr key={row}><th>{item.label}</th>
            {item.channels.map((channel, col) => <td key={col}><MatrixCell value={channel.gain}
              label={`${item.label}, ${channel.label} gain`} disabled={disabled}
              onCommit={(value) => { void update({ type: "channel_gain", bus: row, channel: col, value }); }} /></td>)}</tr>)}</tbody>
        </table></div>
      </section>}
    </main>
  </div>;
}
