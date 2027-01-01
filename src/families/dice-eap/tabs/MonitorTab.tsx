import { invoke } from "@tauri-apps/api/core";
import { useEffect, useRef, useState, useSyncExternalStore, type CSSProperties } from "react";
import { matrixStore, useMatrixStore } from "../matrixStore";
import { MonitorQueue } from "../monitorQueue";
import { monitorMeterDb, monitorMeterPercent } from "../monitorMeter";

interface Channel {
  level: number;
  enabled: boolean;
  muted: boolean;
  dim: boolean;
  group_dim: boolean;
  group_mute: boolean;
  meter_port: string;
}

interface MonitorState {
  node: string;
  channels: Channel[];
  group_dim: boolean;
  hardware_mute: boolean;
  hardware_control_available: boolean;
  hardware_control: boolean;
  stereo: boolean[];
  balance: number[];
}

type Command =
  | { type: "level"; channels: number[]; levels: number[]; balance?: number }
  | { type: "enable"; channels: number[]; enabled: boolean }
  | { type: "mute"; channels: number[]; muted: boolean }
  | { type: "dim"; channels: number[]; dim: boolean }
  | { type: "group_assignment"; channels: number[]; assigned: boolean }
  | { type: "group_dim"; enabled: boolean }
  | { type: "hardware_mute"; enabled: boolean }
  | { type: "hardware_control"; enabled: boolean };
type MonitorEdit = Command | { type: "stereo"; pair: number; enabled: boolean };

function Fader({ value, disabled, label, onChange }: {
  value: number; disabled: boolean; label: string; onChange: (value: number) => void;
}) {
  const rail = useRef<HTMLDivElement>(null);
  const latest = useRef(value);
  const change = useRef(onChange);
  useEffect(() => { latest.current = value; }, [value]);
  useEffect(() => { change.current = onChange; }, [onChange]);
  useEffect(() => {
    const element = rail.current;
    if (!element || disabled) return;
    function wheel(event: WheelEvent) {
      if (!event.deltaY) return;
      event.preventDefault();
      latest.current = Math.max(0, Math.min(127, latest.current + (event.deltaY < 0 ? 1 : -1)));
      change.current(latest.current);
    }
    element.addEventListener("wheel", wheel, { passive: false });
    return () => element.removeEventListener("wheel", wheel);
  }, [disabled]);
  const progress = value / 127;
  function move(event: React.PointerEvent<HTMLInputElement>) {
    const bounds = rail.current?.getBoundingClientRect();
    if (!bounds) return;
    onChange(Math.round(127 * Math.max(0, Math.min(1, (bounds.bottom - 15 - event.clientY) / Math.max(1, bounds.height - 30)))));
  }
  return <div className={`strip-fader${disabled ? " monitor-fader-disabled" : ""}`} ref={rail}
    title={disabled ? "Level control is disabled" : "Wheel: adjust level; double-click: maximum; Alt+click: minimum"}>
    <div className="strip-fader-slot" aria-hidden="true" />
    {[0, 25, 50, 75, 100].map((tick) => <span key={tick} className="strip-fader-tick" aria-hidden="true"
      style={{ top: `calc(${100 - tick}% + ${tick * 0.3 - 15}px)` }}><span>{tick}%</span></span>)}
    <span className="strip-fader-cap" aria-hidden="true" style={{ top: `calc(${(1 - progress) * 100}% - ${(1 - progress) * 30}px)` }} />
    <input className="strip-fader-input" type="range" min="0" max="127" value={value}
      disabled={disabled} aria-label={label} aria-valuetext={`${Math.round(progress * 100)}%`}
      onChange={(event) => onChange(Number(event.currentTarget.value))}
      onPointerDown={(event) => {
        if (event.button !== 0) return;
        event.preventDefault();
        event.currentTarget.focus();
        if (event.altKey) { onChange(0); return; }
        event.currentTarget.setPointerCapture(event.pointerId);
        move(event);
      }}
      onPointerMove={(event) => { if (event.currentTarget.hasPointerCapture(event.pointerId)) move(event); }}
      onPointerUp={(event) => { if (event.currentTarget.hasPointerCapture(event.pointerId)) event.currentTarget.releasePointerCapture(event.pointerId); }}
      onDoubleClick={(event) => { event.preventDefault(); onChange(127); }} />
  </div>;
}

function Meter({ channels, levels, hardwareMute }: { channels: Channel[]; levels: number[]; hardwareMute: boolean }) {
  const snapshot = () => channels.map((channel, index) => {
    const peak = matrixStore.getDestinationPeak(channel.meter_port);
    const db = monitorMeterDb(peak, { ...channel, level: levels[index] }, hardwareMute);
    return Math.round(monitorMeterPercent(db) * 2) / 2;
  }).join(",");
  const percents = useSyncExternalStore(matrixStore.subscribeMeters, snapshot, snapshot).split(",");
  return <div className="strip-meters" aria-label="Estimated post-fader output peaks"
    title="Estimated post-fader level; hardware Group Dim attenuation is not included">
    {channels.map((channel, index) => <div className="strip-meter" key={channel.meter_port}><div className="strip-meter-fill"
      style={{ "--level": `${percents[index]}%` } as CSSProperties} /></div>)}</div>;
}

export function MonitorTab({ node, active, saffirePro40 }: { node: string; active: boolean; saffirePro40: boolean }) {
  const [state, setState] = useState<MonitorState | null>(null);
  const [error, setError] = useState("");
  const [outputPad, setOutputPad] = useState<boolean | null>(null);
  const [padLoading, setPadLoading] = useState(false);
  const [padSaving, setPadSaving] = useState(false);
  const { mixerLoaded, mixerError } = useMatrixStore();
  const [preview, setPreview] = useState<Record<number, number>>({});
  const [previewBalance, setPreviewBalance] = useState<Record<number, number>>({});
  const alive = useRef(true);
  const revision = useRef(0);
  const saveTimer = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);
  const savePending = useRef(false);
  const saveRunning = useRef(false);
  const lastState = useRef<MonitorState | null>(null);
  const queue = useRef<MonitorQueue<MonitorEdit> | null>(null);
  function scheduleSave() {
    savePending.current = true;
    if (saveTimer.current) clearTimeout(saveTimer.current);
    saveTimer.current = setTimeout(() => { void save(); }, 500);
  }
  async function save() {
    if (!savePending.current || saveRunning.current) return;
    saveRunning.current = true;
    savePending.current = false;
    try {
      await invoke("save_monitor_configuration", { node });
    } catch (reason) {
      if (alive.current) setError(`Monitor save: ${reason instanceof Error ? reason.message : String(reason)}`);
      else console.error("Monitor save failed:", reason);
    } finally {
      saveRunning.current = false;
      if (savePending.current) void save();
    }
  }
  if (!queue.current) {
    queue.current = new MonitorQueue<MonitorEdit>(
      async (command) => {
        const next = await invoke<MonitorState>("set_monitor_control", { node, command });
        lastState.current = next;
        if (alive.current) setState(next);
        scheduleSave();
      },
      (reason) => { if (alive.current) setError(reason instanceof Error ? reason.message : String(reason)); },
      () => { if (alive.current) { setPreview({}); setPreviewBalance({}); } },
    );
  }

  function send(command: MonitorEdit) {
    revision.current++;
    queue.current!.enqueue(command, command.type === "level" ? command.channels.join(",") : null);
  }

  function queueLevel(channels: number[], levels: number[], balance?: number) {
    setPreview((old) => ({ ...old, ...Object.fromEntries(channels.map((channel, i) => [channel, levels[i]])) }));
    send({ type: "level", channels, levels, balance });
  }

  useEffect(() => {
    alive.current = true;
    return () => {
      alive.current = false;
      if (saveTimer.current) clearTimeout(saveTimer.current);
      void save();
    };
  }, [node]);

  useEffect(() => {
    if (!active) return;
    let disposed = false;
    let inFlight = false;
    async function refresh() {
      if (inFlight || queue.current?.busy) return;
      inFlight = true;
      const readRevision = revision.current;
      try {
        const next = await invoke<MonitorState>("get_monitor_state", { node });
        if (!disposed && revision.current === readRevision && !queue.current?.busy) {
          if (lastState.current && JSON.stringify(lastState.current) !== JSON.stringify(next)) scheduleSave();
          lastState.current = next;
          setState(next);
        }
      } catch (reason) {
        if (!disposed) setError(reason instanceof Error ? reason.message : String(reason));
      } finally { inFlight = false; }
    }
    void refresh();
    const interval = setInterval(() => void refresh(), 500);
    return () => { disposed = true; clearInterval(interval); };
  }, [active, node]);

  useEffect(() => {
    if (!active || !saffirePro40) return;
    let disposed = false;
    setPadLoading(true);
    invoke<{ analog_output_1_2_pad: boolean }>("get_saffire_pro40_settings", { node })
      .then((settings) => { if (!disposed) setOutputPad(settings.analog_output_1_2_pad); })
      .catch((reason: unknown) => { if (!disposed) setError(`Output pad: ${String(reason)}`); })
      .finally(() => { if (!disposed) setPadLoading(false); });
    return () => { disposed = true; };
  }, [active, node, saffirePro40]);

  if (!state || state.node !== node || !mixerLoaded) return <div className="matrix-state-message" role={error || mixerError ? "alert" : undefined}>{error || mixerError || "Reading monitor controls…"}</div>;

  async function setOutputPadEnabled(enabled: boolean) {
    if (padSaving) return;
    setPadSaving(true);
    setError("");
    try {
      const updated = await invoke<boolean>("set_saffire_pro40_output_pad", { node, enabled });
      setOutputPad(updated);
    } catch (reason) {
      setError(`Output pad: ${reason instanceof Error ? reason.message : String(reason)}`);
    } finally {
      setPadSaving(false);
    }
  }

  function renderStrip(index: number, linked: boolean) {
    const indices = linked ? [index, index + 1] : [index];
    const channels = indices.map((i) => state!.channels[i]);
    const values = channels.map((channel, i) => preview[indices[i]] ?? channel.level);
    const max = Math.max(...values);
    const label = linked ? `Outputs ${index + 1}–${index + 2}` : `Output ${index + 1}`;
    const enabled = channels.every((channel) => channel.enabled);
    const dim = channels.every((channel) => channel.dim);
    const muted = channels.every((channel) => channel.muted);
    const group = channels.every((channel) => channel.group_dim);
    const pan = linked ? previewBalance[index / 2] ?? state!.balance[index / 2] : 0;
    const changeLevel = (value: number, balance: number) => {
      const levels = linked ? [Math.round(value * (1 - Math.max(0, balance))), Math.round(value * (1 + Math.min(0, balance)))] : [value];
      if (linked) setPreviewBalance((old) => ({ ...old, [index / 2]: balance }));
      queueLevel(indices, levels, linked ? balance : undefined);
    };
    return <article className={`mixer-strip monitor-strip${linked ? " is-stereo" : ""}`} key={index}>
      <strong className="monitor-label">{label}</strong>
      <div className="strip-top-controls"><button type="button" aria-pressed={enabled}
        onClick={() => send({ type: "enable", channels: indices, enabled: !enabled })}>Enable</button></div>
      {linked ? <div className="strip-pan"><input className="strip-pan-slider" aria-label={`Balance ${label}`} type="range"
        min="-100" max="100" value={Math.round(pan * 100)} disabled={!enabled || state!.hardware_control}
        style={{ "--pan-start": `${Math.min(50, (pan + 1) * 50)}%`, "--pan-end": `${Math.max(50, (pan + 1) * 50)}%` } as CSSProperties}
        onChange={(event) => {
          const balance = Number(event.currentTarget.value) / 100;
          changeLevel(max, balance);
        }} onDoubleClick={() => changeLevel(max, 0)} /></div> : <div className="strip-pan-spacer" />}
      <div className="strip-fader-area"><Fader label={`Level ${label}`} value={max} disabled={!enabled || state!.hardware_control}
        onChange={(value) => changeLevel(value, pan)} /><Meter channels={channels} levels={values} hardwareMute={state!.hardware_mute} /></div>
      <output className="strip-value">{Math.round(max / 127 * 100)}%</output>
      <div className="strip-actions">
        <button type="button" aria-label={`Mute ${label}`} aria-pressed={muted} disabled={!enabled} onClick={() => send({ type: "mute", channels: indices, muted: !muted })}>Mute</button>
        <button type="button" aria-label={`Per fader Dim ${label}`} title="Per fader Dim: reduce the relative level by 20%" aria-pressed={dim} disabled={!enabled || state!.hardware_control}
          onClick={() => send({ type: "dim", channels: indices, dim: !dim })}>Dim</button>
        <button type="button" aria-label={`Group Dim ${label}`} title="Assign this output to Group Dim and Hardware Mute" aria-pressed={group} disabled={!enabled}
          onClick={() => send({ type: "group_assignment", channels: indices, assigned: !group })}>GD</button>
      </div>
    </article>;
  }

  return <section className="monitor-tab" aria-label="Monitor">
    {error && <div className="mixer-error" role="alert">{error} <button type="button" onClick={() => setError("")}>Dismiss</button></div>}
    <div className="monitor-pairs">{Array.from({ length: state.channels.length / 2 }, (_, pair) => {
      const linked = !!state.stereo[pair];
      return <div className="monitor-pair" key={pair}>
        <div className="monitor-pair-strips">{renderStrip(pair * 2, linked)}{!linked && renderStrip(pair * 2 + 1, false)}</div>
        <div className="strip-top-controls monitor-stereo"><button type="button" aria-pressed={linked}
          aria-label={`Stereo outputs ${pair * 2 + 1} and ${pair * 2 + 2}`}
          onClick={() => {
            if (!linked) {
              const indices = [pair * 2, pair * 2 + 1];
              const [left, right] = indices.map((i) => state.channels[i]);
              if (left.enabled !== right.enabled) send({ type: "enable", channels: indices, enabled: left.enabled });
              if (left.enabled && left.muted !== right.muted) send({ type: "mute", channels: indices, muted: left.muted });
              if (left.dim !== right.dim && left.enabled && !state.hardware_control) send({ type: "dim", channels: indices, dim: left.dim });
              if (left.enabled && left.group_dim !== right.group_dim) send({ type: "group_assignment", channels: indices, assigned: left.group_dim });
            }
            send({ type: "stereo", pair, enabled: !linked });
          }}>Stereo</button></div>
      </div>;
    })}</div>
    <aside className="monitor-global"><strong>GROUP</strong>
      <span className="monitor-note">Group Dim level is fixed by the device.</span>
      <div className="strip-top-controls"><button type="button" aria-pressed={state.group_dim} title="Apply the device's fixed Group Dim attenuation to outputs assigned with GD"
        onClick={() => send({ type: "group_dim", enabled: !state.group_dim })}>Group Dim</button></div>
      <div className="strip-top-controls"><button type="button" aria-pressed={state.hardware_mute} title="Mute outputs assigned with GD using the hardware mute group"
        onClick={() => send({ type: "hardware_mute", enabled: !state.hardware_mute })}>Hardware Mute</button></div>
      {state.hardware_control_available && <div className="strip-top-controls"><button type="button" aria-pressed={state.hardware_control}
        onClick={() => send({ type: "hardware_control", enabled: !state.hardware_control })}>Hardware control</button></div>}
      {saffirePro40 && <div className="strip-top-controls"><button type="button" aria-label="Analog output 1/2 pad"
        title="Toggle the shared analog output pad for outputs 1/2"
        aria-pressed={outputPad ?? false} disabled={padLoading || padSaving || outputPad === null}
        onClick={() => void setOutputPadEnabled(!outputPad)}>Pad 1/2</button></div>}
      <span className="monitor-note">GD assigns outputs to Group Dim and Hardware Mute. Per fader Dim reduces the relative level by 20%.</span>
    </aside>
  </section>;
}
