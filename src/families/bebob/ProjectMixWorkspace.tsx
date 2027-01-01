import { invoke } from "@tauri-apps/api/core";
import { writeText } from "@tauri-apps/plugin-clipboard-manager";
import { Headphones } from "lucide-react";
import { memo, useCallback, useEffect, useMemo, useRef, useState } from "react";
import { ChannelLabelInput } from "../../components/ChannelLabelInput";
import { DeviceStartupSettings } from "../../components/DeviceStartupSettings";
import { useControlSurface, type SurfaceCommand, type SurfaceStrip } from "../../surface";
import type { DeviceInfo } from "../../types";

interface MixerInput {
  id: number;
  label: string;
  custom_label: string | null;
  side_labels: [string | null, string | null];
  label_color: string | null;
  side_label_colors: [string | null, string | null];
  levels_db: (number | null)[];
  meter_db: [number, number] | null;
  aux_send_db: (number | null)[];
  pan: number[];
  balance: number;
  linked: boolean;
  pan_available: boolean;
  bus_assignments: boolean[];
  effective_bus_assignments: boolean[];
  muted: boolean;
  solo: boolean;
}

interface MixerBus {
  id: number;
  label: string;
}

interface MixerOutput {
  id: number;
  label: string;
  levels_db: (number | null)[];
  meter_db: [number, number] | null;
  linked: boolean;
  balance: number;
  muted: boolean;
  solo: boolean;
  source: { value: string; label: string };
  source_options: { value: string; label: string }[];
}

type LevelEncoderMode = "sw_return_bus" | "input_bus" | "analog_outputs" | "aux_master" | "aux_send";

interface MixerMaster {
  levels_db: (number | null)[];
  meter_db: [number, number] | null;
  linked: boolean;
  balance: number;
  muted: boolean;
}

interface MixerViewState {
  buses: MixerBus[];
  inputs: MixerInput[];
  aux_master: MixerMaster;
  outputs: MixerOutput[];
  meter_error: string | null;
  level_encoder_mode: LevelEncoderMode;
}

type MixerCommand =
  | { type: "input_gain" | "aux_send"; input: number; side: number | null; value_db: number | null }
  | { type: "input_label"; input: number; side: number | null; label: string | null }
  | { type: "input_label_color"; input: number; side: number | null; color: string | null }
  | { type: "input_pan"; input: number; side: number | null; value: number }
  | { type: "bus_assignment"; input: number; bus: number; enabled: boolean }
  | { type: "mute" | "solo" | "stereo_link"; input: number; enabled: boolean }
  | { type: "aux_master"; side: number | null; value_db: number | null }
  | { type: "output_gain"; output: number; side: number | null; value_db: number | null }
  | { type: "master_stereo" | "master_mute"; output: number | null; enabled: boolean }
  | { type: "master_balance"; output: number | null; value: number }
  | { type: "output_solo"; output: number; enabled: boolean }
  | { type: "level_encoder_mode"; mode: LevelEncoderMode }
  | { type: "output_source"; output: number; source: string };

function displayDb(value: number | null): number {
  return value === null ? -60 : Math.max(-60, value);
}

function averageDb(values: (number | null)[]): number | null {
  return values.some((value) => value === null)
    ? null
    : values.reduce<number>((sum, value) => sum + (value ?? 0), 0) / values.length;
}

function formatDb(value: number | null): string {
  return value === null || value <= -60 ? "−∞" : `${value.toFixed(Number.isInteger(value) ? 0 : 1)} dB`;
}

function formatPan(value: number): string {
  if (value === 0) return "C";
  return `${Math.abs(value)}% ${value < 0 ? "L" : "R"}`;
}

function DbInput({ value, label, className, onChange }: {
  value: number; label: string; className?: string; onChange: (value: number) => void;
}) {
  const [editing, setEditing] = useState(false);
  const [text, setText] = useState("");
  const cancelled = useRef(false);
  const initialText = useRef("");

  function apply() {
    if (!cancelled.current && text !== initialText.current) {
      const normalized = text.trim().toLowerCase().replace(/\s*db$/, "").replace("−", "-").replace(",", ".");
      if (normalized === "-inf" || normalized === "-infinity" || normalized === "-∞" || normalized === "∞") {
        onChange(-60);
      } else if (/^[+-]?(?:\d+(?:\.\d*)?|\.\d+)$/.test(normalized)) {
        const next = Number(normalized);
        if (Number.isFinite(next)) onChange(Math.max(-60, Math.min(0, next)));
      }
    }
    cancelled.current = false;
    setEditing(false);
  }

  return <input type="text" inputMode="decimal" className={`projectmix-db-input ${className ?? ""}`}
    aria-label={`${label} value in dB`} value={editing ? text : formatDb(value)}
    onFocus={() => {
      cancelled.current = false;
      initialText.current = formatDb(value);
      setText(initialText.current);
      setEditing(true);
    }}
    onChange={(event) => setText(event.currentTarget.value)}
    onBlur={apply}
    onKeyDown={(event) => {
      if (event.key === "Enter") { event.preventDefault(); event.currentTarget.blur(); }
      if (event.key === "Escape") { event.preventDefault(); cancelled.current = true; event.currentTarget.blur(); }
    }} />;
}

// Length of the 270 degree dial sweep on a circle of radius 18.
const DIAL_ARC = 84.8;

function Dial({ value, min, max, label, displayLabel, valueText, onChange, centerOnDoubleClick = false, editableDb = false }: {
  value: number; min: number; max: number; label: string; displayLabel?: string; valueText: (value: number) => string; onChange: (value: number) => void; centerOnDoubleClick?: boolean; editableDb?: boolean;
}) {
  const [draft, setDraft] = useState(value);
  const drag = useRef<{ y: number; value: number } | null>(null);
  useEffect(() => { if (!drag.current) setDraft(value); }, [value]);
  const progress = Math.max(0, Math.min(1, (draft - min) / (max - min)));
  const angle = -135 + progress * 270;
  // Centered dials (pan/balance) fill from the middle to the current position.
  const arcStart = centerOnDoubleClick ? Math.min(progress, 0.5) : 0;
  const arcLength = centerOnDoubleClick ? Math.abs(progress - 0.5) : progress;

  function update(next: number, precision = 1) {
    const clipped = Math.max(min, Math.min(max, Math.round(next * precision) / precision));
    setDraft(clipped);
    onChange(clipped);
  }

  return <div className="projectmix-dial-control">
    <span className="projectmix-control-label">{displayLabel ?? label}</span>
    <div className="projectmix-dial" role="slider" tabIndex={0} aria-label={label}
      aria-valuemin={min} aria-valuemax={max} aria-valuenow={draft} aria-valuetext={valueText(draft)}
      onPointerDown={(event) => {
        if (event.button !== 0) return;
        event.preventDefault();
        event.currentTarget.setPointerCapture(event.pointerId);
        drag.current = { y: event.clientY, value: draft };
      }}
      onPointerMove={(event) => {
        if (!drag.current || !event.currentTarget.hasPointerCapture(event.pointerId)) return;
        update(drag.current.value + (drag.current.y - event.clientY) * (max - min) / 120);
      }}
      onPointerUp={(event) => {
        if (event.currentTarget.hasPointerCapture(event.pointerId)) event.currentTarget.releasePointerCapture(event.pointerId);
        drag.current = null;
      }}
      onPointerCancel={() => { drag.current = null; }}
      onDoubleClick={(event) => {
        if (!centerOnDoubleClick) return;
        event.preventDefault();
        update(0);
      }}
      onWheel={(event) => {
        if (!event.deltaY) return;
        event.preventDefault();
        update(draft + (event.deltaY < 0 ? 1 : -1) * (max - min) / 100);
      }}
      onKeyDown={(event) => {
        if (event.key === "ArrowUp" || event.key === "ArrowRight") { event.preventDefault(); update(draft + (max - min) / 100); }
        if (event.key === "ArrowDown" || event.key === "ArrowLeft") { event.preventDefault(); update(draft - (max - min) / 100); }
        if (event.key === "Home") { event.preventDefault(); update(min); }
        if (event.key === "End") { event.preventDefault(); update(max); }
      }}>
      <svg viewBox="0 0 48 48" aria-hidden="true">
        <circle className="projectmix-dial-track" cx="24" cy="24" r="18" />
        <circle className="projectmix-dial-progress" cx="24" cy="24" r="18"
          style={{ "--dial-start": `${arcStart * DIAL_ARC}px`, "--dial-progress": `${arcLength * DIAL_ARC}px` } as React.CSSProperties} />
        <circle className="projectmix-dial-face" cx="24" cy="24" r="14" />
        <line className="projectmix-dial-indicator" x1="24" y1="24" x2="24" y2="12"
          transform={`rotate(${angle} 24 24)`} />
      </svg>
    </div>
    {editableDb ? <DbInput value={draft} label={label} onChange={(next) => update(next, 10)} /> : <output>{valueText(draft)}</output>}
  </div>;
}

function ChannelFader({ valueDb, label, meterLevels, onChange }: {
  valueDb: number | null; label: string; meterLevels: (number | null)[]; onChange: (db: number | null) => void;
}) {
  const [draft, setDraft] = useState(displayDb(valueDb));
  const latestValue = useRef(draft);
  const fader = useRef<HTMLLabelElement>(null);
  const drag = useRef<{ y: number; value: number; height: number } | null>(null);
  useEffect(() => {
    if (!drag.current) {
      latestValue.current = displayDb(valueDb);
      setDraft(latestValue.current);
    }
  }, [valueDb]);

  useEffect(() => {
    const element = fader.current;
    if (!element) return;
    function handleWheel(event: WheelEvent) {
      if (!event.deltaY) return;
      event.preventDefault();
      update(latestValue.current + (event.deltaY < 0 ? 0.5 : -0.5), 10);
    }
    element.addEventListener("wheel", handleWheel, { passive: false });
    return () => element.removeEventListener("wheel", handleWheel);
  }, [onChange]);

  function update(value: number, precision = 2) {
    const next = Math.max(-60, Math.min(0, Math.round(value * precision) / precision));
    latestValue.current = next;
    setDraft(next);
    onChange(next <= -60 ? null : next);
  }

  return <div className="projectmix-channel-fader">
    <div className="projectmix-fader-area">
    <div className="projectmix-fader-scale" aria-hidden="true">
      {[0, -12, -24, -36, -48, -60].map((tick) => <span key={tick}
        style={{ top: `calc(${-tick / 60 * 100}% + 11px - ${-tick / 60 * 22}px)` }}>{tick === -60 ? "−∞" : tick}</span>)}
    </div>
    <label ref={fader} className="projectmix-fader" title="Double-click: 0 dB; Shift: 0 dB; Ctrl: -12 dB; Alt: -∞; wheel: 0.5 dB">
      <input type="range" min="-60" max="0" step="0.1" value={draft} aria-label={label}
        onChange={(event) => update(Number(event.currentTarget.value), 10)}
        onPointerDown={(event) => {
          if (event.button !== 0) return;
          event.preventDefault();
          event.currentTarget.focus();
          if (event.altKey || event.ctrlKey || event.metaKey || event.shiftKey) {
            update(event.altKey ? -60 : event.ctrlKey || event.metaKey ? -12 : 0);
            return;
          }
          event.currentTarget.setPointerCapture(event.pointerId);
          drag.current = { y: event.clientY, value: draft, height: Math.max(1, event.currentTarget.clientHeight - 22) };
        }}
        onPointerMove={(event) => {
          if (!drag.current || !event.currentTarget.hasPointerCapture(event.pointerId)) return;
          update(drag.current.value + (drag.current.y - event.clientY) * 60 / drag.current.height);
        }}
        onPointerUp={(event) => {
          if (event.currentTarget.hasPointerCapture(event.pointerId)) event.currentTarget.releasePointerCapture(event.pointerId);
          drag.current = null;
        }}
        onPointerCancel={() => { drag.current = null; }}
        onLostPointerCapture={() => { drag.current = null; }}
        onDoubleClick={(event) => {
          if (event.altKey || event.ctrlKey || event.metaKey || event.shiftKey) return;
          event.preventDefault();
          update(0);
        }} />
      <span className="projectmix-fader-track" aria-hidden="true" />
      <span className="projectmix-fader-cap" aria-hidden="true" style={{ top: `calc(${-draft / 60 * 100}% + 11px - ${-draft / 60 * 22}px)` }} />
    </label>
    <div className="projectmix-meters">
      {meterLevels.map((level, index) => {
        const available = level !== null && Number.isFinite(level);
        const shown = available ? Math.max(-60, Math.min(0, level)) : -60;
        const name = `${label} signal ${meterLevels.length === 2 ? (index === 0 ? "left" : "right") : "meter"}`;
        return <div key={index} className={`projectmix-meter${available ? "" : " is-unavailable"}`}
          role={available ? "meter" : "img"} aria-label={available ? name : `${name} unavailable`}
          aria-valuemin={available ? -60 : undefined} aria-valuemax={available ? 0 : undefined}
          aria-valuenow={available ? shown : undefined} aria-valuetext={available ? `${level.toFixed(1)} dB` : undefined}
          title={available ? `${level.toFixed(1)} dB` : "Level meter unavailable"}>
          {available && <span className="projectmix-meter-fill" style={{ "--meter-level": `${(shown + 60) / 60 * 100}%` } as React.CSSProperties} />}
        </div>;
      })}
    </div>
    </div>
    <DbInput value={draft} label={label} className="projectmix-fader-value" onChange={(next) => update(next, 10)} />
  </div>;
}

function InputPairStrip({ input, buses, selected, onCommand }: {
  input: MixerInput; buses: MixerBus[]; selected: boolean; onCommand: (key: string, command: MixerCommand) => void;
}) {
  const { id, label, linked, levels_db, aux_send_db, pan, balance, pan_available: panAvailable } = input;
  const linkedGain = averageDb(levels_db);
  const linkedSend = averageDb(aux_send_db);
  const linkedPan = Math.round(balance * 100);

  function setGain(side: number | null, valueDb: number | null) {
    onCommand(`gain-${id}-${side ?? "linked"}`, { type: "input_gain", input: id, side, value_db: valueDb });
  }
  function setSend(side: number | null, valueDb: number | null) {
    onCommand(`send-${id}-${side ?? "linked"}`, { type: "aux_send", input: id, side, value_db: valueDb });
  }
  function setPan(side: number | null, nextPan: number) {
    onCommand(`pan-${id}-${side ?? "linked"}`, { type: "input_pan", input: id, side, value: nextPan / 100 });
  }

  return <article className={`projectmix-input-strip${linked ? " is-linked" : " is-split"}${selected ? " is-selected" : ""}`}>
    <header className="projectmix-strip-heading">
      <strong>{label}</strong>
    </header>
    <div className="projectmix-bus-selectors">
      <button type="button" className="projectmix-stereo-button" aria-pressed={linked}
        onClick={() => onCommand(`stereo-${id}`, { type: "stereo_link", input: id, enabled: !linked })}>Stereo</button>
      {buses.map((bus) => <button key={bus.id} type="button" aria-pressed={input.bus_assignments[bus.id]}
        onClick={() => onCommand(`route-${id}-${bus.id}`, {
          type: "bus_assignment", input: id, bus: bus.id, enabled: !input.bus_assignments[bus.id],
        })}>
        {bus.label}
      </button>)}
    </div>
    <div className="projectmix-dials">
      {linked ? <>
        {panAvailable && <Dial label="Balance" min={-100} max={100} value={linkedPan} valueText={formatPan} centerOnDoubleClick
          onChange={(pan) => setPan(null, pan)} />}
        {!panAvailable && <div className="projectmix-dial-spacer" aria-hidden="true" />}
        <Dial label="Aux send" min={-60} max={0} value={displayDb(linkedSend)} valueText={formatDb} editableDb
          onChange={(db) => setSend(null, db <= -60 ? null : db)} />
      </> : [0, 1].map((side) => <div className="projectmix-channel-dials" key={side}>
        {panAvailable && <Dial label={`${side === 0 ? "L" : "R"} Pan`} min={-100} max={100}
          value={Math.round(pan[side] * 100)} valueText={formatPan} centerOnDoubleClick
          onChange={(nextPan) => setPan(side, nextPan)} />}
        {!panAvailable && <div className="projectmix-dial-spacer" aria-hidden="true" />}
        <Dial label={`${side === 0 ? "L" : "R"} Aux`} min={-60} max={0} editableDb
          value={displayDb(aux_send_db[side])} valueText={formatDb}
          onChange={(db) => setSend(side, db <= -60 ? null : db)} />
      </div>)}
    </div>
    <div className="projectmix-faders">
      {linked ? <ChannelFader valueDb={linkedGain} label={`${label} level`} meterLevels={input.meter_db ?? [null, null]}
        onChange={(db) => setGain(null, db)} />
        : [0, 1].map((side) => <ChannelFader key={side} valueDb={levels_db[side]}
          label={`${label} ${side === 0 ? "left" : "right"} level`} meterLevels={[input.meter_db?.[side] ?? null]}
          onChange={(db) => setGain(side, db)} />)}
    </div>
    <div className="projectmix-strip-actions">
      <button type="button" className="projectmix-mute-button" aria-pressed={input.muted}
        onClick={() => onCommand(`mute-${id}`, { type: "mute", input: id, enabled: !input.muted })}>Mute</button>
      <button type="button" className="projectmix-solo-button" aria-pressed={input.solo}
        onClick={() => onCommand(`solo-${id}`, { type: "solo", input: id, enabled: !input.solo })}>Solo</button>
    </div>
    <div className="projectmix-strip-labels">
      {linked ? <ChannelLabelInput value={input.custom_label ?? label} fallback={label} label={`Channel label ${label}`}
        colorId={input.label_color ?? null}
        onSave={(nextLabel) => onCommand(`label-${id}-linked`, { type: "input_label", input: id, side: null, label: nextLabel || null })}
        onColorChange={(color) => onCommand(`label-color-${id}-linked`, { type: "input_label_color", input: id, side: null, color })} />
        : [0, 1].map((side) => {
          const sideName = side === 0 ? "left" : "right";
          const fallback = `${input.custom_label ?? label} ${side === 0 ? "L" : "R"}`;
          return <ChannelLabelInput key={side} value={input.side_labels?.[side] ?? fallback} fallback={fallback}
            label={`Channel label ${label} ${sideName}`}
            colorId={input.side_label_colors?.[side] ?? null}
            onSave={(nextLabel) => onCommand(`label-${id}-${side}`, { type: "input_label", input: id, side, label: nextLabel || null })}
            onColorChange={(color) => onCommand(`label-color-${id}-${side}`, { type: "input_label_color", input: id, side, color })} />;
        })}
    </div>
  </article>;
}

function MasterStrip({ label, master, output, onCommand }: {
  label: string; master: MixerMaster; output?: MixerOutput; onCommand: (key: string, command: MixerCommand) => void;
}) {
  const outputId = output?.id ?? null;
  const key = outputId === null ? "aux" : `output-${outputId}`;
  const headphoneNumber = label.match(/^Headphones (\d+)$/)?.[1];
  const balance = Math.round(master.balance * 100);

  function setGain(side: number | null, valueDb: number | null) {
    onCommand(`${key}-gain-${side ?? "linked"}`, outputId === null
      ? { type: "aux_master", side, value_db: valueDb }
      : { type: "output_gain", output: outputId, side, value_db: valueDb });
  }

  return <article className={`projectmix-output-strip${outputId === null ? " projectmix-aux-master" : ""}${master.linked ? " is-linked" : " is-split"}`}>
    <strong aria-label={headphoneNumber ? label : undefined}>
      {headphoneNumber ? <span className="projectmix-headphone-heading"><Headphones aria-hidden="true" />{headphoneNumber}</span> : label}
    </strong>
    <div className="projectmix-output-controls">
      <button type="button" className="projectmix-stereo-button" aria-label={`${label} stereo`} aria-pressed={master.linked}
        onClick={() => onCommand(`${key}-stereo`, { type: "master_stereo", output: outputId, enabled: !master.linked })}>Stereo</button>
      <div className="projectmix-source-buttons" role={output ? "group" : undefined} aria-label={output ? `${label} source` : undefined}>
        {output?.source_options.map(({ value, label: sourceLabel }) => <button key={value} type="button" aria-pressed={output.source.value === value}
          onClick={() => onCommand(`source-${output.id}`, { type: "output_source", output: output.id, source: value })}>{sourceLabel}</button>)}
      </div>
      {master.linked && <Dial label={`${label} balance`} displayLabel="Balance" min={-100} max={100} value={balance} valueText={formatPan} centerOnDoubleClick
        onChange={(next) => onCommand(`${key}-balance`, { type: "master_balance", output: outputId, value: next / 100 })} />}
    </div>
    <div className="projectmix-faders projectmix-output-faders">
      {master.linked ? <ChannelFader valueDb={averageDb(master.levels_db)} label={`${label} level`} meterLevels={master.meter_db ?? [null, null]}
        onChange={(db) => setGain(null, db)} /> : [0, 1].map((side) => <ChannelFader key={side} valueDb={master.levels_db[side]}
          label={`${label} ${side === 0 ? "left" : "right"} level`} meterLevels={[master.meter_db?.[side] ?? null]}
          onChange={(db) => setGain(side, db)} />)}
    </div>
    <div className="projectmix-strip-actions projectmix-output-actions">
      <button type="button" className="projectmix-mute-button" aria-label={`${label} mute`} aria-pressed={master.muted}
        onClick={() => onCommand(`${key}-mute`, { type: "master_mute", output: outputId, enabled: !master.muted })}>Mute</button>
      {output && output.id < 2 && <button type="button" className="projectmix-solo-button" aria-label={`${label} solo`} aria-pressed={output.solo}
        onClick={() => onCommand(`${key}-solo`, { type: "output_solo", output: output.id, enabled: !output.solo })}>Solo</button>}
    </div>
  </article>;
}

function OutputStrip({ output, onCommand }: {
  output: MixerOutput; onCommand: (key: string, command: MixerCommand) => void;
}) {
  return <MasterStrip label={output.label} master={output} output={output} onCommand={onCommand} />;
}

const MemoInputPairStrip = memo(InputPairStrip, (previous, next) =>
  previous.onCommand === next.onCommand && previous.selected === next.selected && JSON.stringify(previous.input) === JSON.stringify(next.input)
  && JSON.stringify(previous.buses) === JSON.stringify(next.buses));
const MemoOutputStrip = memo(OutputStrip, (previous, next) =>
  previous.onCommand === next.onCommand && JSON.stringify(previous.output) === JSON.stringify(next.output));

function ProjectMixMixer({ node }: { node: string }) {
  const [state, setState] = useState<MixerViewState | null>(null);
  const [error, setError] = useState("");
  const alive = useRef(true);
  const polling = useRef(false);
  const inFlight = useRef(false);
  const commandQueue = useRef(new Map<string, MixerCommand>());
  const flushTimer = useRef<number | undefined>(undefined);

  useEffect(() => {
    alive.current = true;
    let disposed = false;
    async function refresh() {
      if (disposed || polling.current || inFlight.current || commandQueue.current.size > 0) return;
      polling.current = true;
      try {
        const next = await invoke<MixerViewState>("get_mixer_state", { node });
        if (!disposed) { setState(next); setError(""); }
      } catch (reason) {
        if (!disposed) setError(reason instanceof Error ? reason.message : String(reason));
      } finally { polling.current = false; }
    }
    void refresh();
    const timer = window.setInterval(() => void refresh(), 160);
    return () => {
      disposed = true;
      alive.current = false;
      window.clearInterval(timer);
      if (flushTimer.current !== undefined) window.clearTimeout(flushTimer.current);
      if (commandQueue.current.size > 0) void flushCommands();
    };
  }, [node]);

  async function flushCommands() {
    if (inFlight.current) return;
    inFlight.current = true;
    try {
      while (commandQueue.current.size > 0) {
        const batch = [...commandQueue.current.values()];
        commandQueue.current.clear();
        for (const command of batch) {
          try {
            const next = await invoke<MixerViewState>("set_mixer_control", { node, command });
            if (alive.current) { setState(next); setError(""); }
          } catch (reason) {
            if (alive.current) setError(reason instanceof Error ? reason.message : String(reason));
          }
        }
      }
    } finally {
      inFlight.current = false;
      if (commandQueue.current.size > 0) {
        flushTimer.current = window.setTimeout(() => { flushTimer.current = undefined; void flushCommands(); }, 0);
      }
    }
  }

  function send(key: string, command: MixerCommand) {
    commandQueue.current.set(key, command);
    if (flushTimer.current !== undefined) window.clearTimeout(flushTimer.current);
    flushTimer.current = window.setTimeout(() => { flushTimer.current = undefined; void flushCommands(); }, 40);
  }

  const sendRef = useRef(send);
  sendRef.current = send;
  const sendStable = useCallback((key: string, command: MixerCommand) => sendRef.current(key, command), []);

  const [selectedId, setSelectedId] = useState<number | null>(null);
  // A split pair exposes one surface strip per fader ("<id>:<side>"); mute and solo stay shared by the pair.
  const surfaceStrips = useMemo<SurfaceStrip[] | null>(() => state && state.inputs.flatMap((input) => {
    const base = { muted: input.muted, solo: input.solo, selected: input.id === selectedId };
    const name = input.custom_label ?? input.label;
    if (input.linked) {
      return [{
        ...base, id: String(input.id), name,
        fader_db: displayDb(averageDb(input.levels_db)),
        pan: input.pan_available ? input.balance : null,
        aux_db: displayDb(averageDb(input.aux_send_db)),
        meter_db: input.meter_db ? Math.max(...input.meter_db) : null,
      }];
    }
    return [0, 1].map((side) => ({
      ...base, id: `${input.id}:${side}`,
      name: input.side_labels?.[side] ?? `${name} ${side === 0 ? "L" : "R"}`,
      fader_db: displayDb(input.levels_db[side]),
      pan: input.pan_available ? input.pan[side] : null,
      aux_db: displayDb(input.aux_send_db[side]),
      meter_db: input.meter_db?.[side] ?? null,
    }));
  }), [state, selectedId]);

  useControlSurface(surfaceStrips, (command: SurfaceCommand) => {
    const [inputId, sideText] = command.strip.split(":");
    const input = state?.inputs.find((candidate) => String(candidate.id) === inputId);
    if (!input) return;
    const id = input.id;
    const side = input.linked || sideText === undefined ? null : Number(sideText);
    const key = side ?? "linked";
    const db = (value: number) => (value <= -60 ? null : value);
    switch (command.type) {
      case "fader":
        sendRef.current(`gain-${id}-${key}`, { type: "input_gain", input: id, side, value_db: db(command.value_db) });
        break;
      case "aux":
        sendRef.current(`send-${id}-${key}`, { type: "aux_send", input: id, side, value_db: db(command.value_db) });
        break;
      case "pan":
        if (input.pan_available) sendRef.current(`pan-${id}-${key}`, { type: "input_pan", input: id, side, value: command.value });
        break;
      case "mute":
        sendRef.current(`mute-${id}`, { type: "mute", input: id, enabled: command.enabled });
        break;
      case "solo":
        sendRef.current(`solo-${id}`, { type: "solo", input: id, enabled: command.enabled });
        break;
      case "select":
        setSelectedId(id);
        break;
    }
  });

  if (!state) return <div className="projectmix-state" role={error ? "alert" : undefined}>{error || "Connecting to ProjectMix I/O…"}</div>;

  return <section className="projectmix-mixer" aria-label="ProjectMix mixer">
    {error && <div className="projectmix-error" role="alert">{error}</div>}
    <div className="projectmix-input-bank">
      <div className="projectmix-bank-heading"><strong>INPUTS</strong><span>{state.inputs.length * 2} channels · {state.inputs.length} stereo pairs</span></div>
      <div className="projectmix-input-scroll">
        {state.inputs.map((input) => <MemoInputPairStrip key={input.id} input={input} buses={state.buses} selected={input.id === selectedId}
          onCommand={sendStable} />)}
      </div>
    </div>
    <aside className="projectmix-output-bank" aria-label="Aux and output masters">
      <div className="projectmix-bank-heading"><strong>OUTPUTS</strong>
        <label className="projectmix-encoder-mode"><span>Level encoder</span>
          <select aria-label="Level encoder" value={state.level_encoder_mode}
            onChange={(event) => sendStable("level-encoder-mode", { type: "level_encoder_mode", mode: event.currentTarget.value as LevelEncoderMode })}>
            <option value="sw_return_bus">sw return bus</option><option value="input_bus">input bus</option>
            <option value="analog_outputs">Analog outputs</option><option value="aux_master">Aux master</option>
            <option value="aux_send">aux send</option>
          </select>
        </label>
        {state.meter_error && <span role="status" title={state.meter_error}>Meters unavailable</span>}
      </div>
      <div className="projectmix-master-grid">
        <MasterStrip label="Aux master" master={state.aux_master} onCommand={sendStable} />
        {state.outputs.map((output) => <MemoOutputStrip key={output.id} output={output} onCommand={sendStable} />)}
      </div>
    </aside>
  </section>;
}

function ProjectMixSettings({ device, node }: { device: DeviceInfo; node: string }) {
  const [copyStatus, setCopyStatus] = useState("");
  const [section, setSection] = useState<"Device" | "Mixer">("Device");

  async function copyDebugLog() {
    setCopyStatus("");
    try {
      const log = await invoke<string>("get_debug_log");
      await writeText(log);
      setCopyStatus("Debug log copied");
    } catch (reason) {
      setCopyStatus(`Copy failed: ${String(reason)}`);
    }
  }

  return <section className="projectmix-settings" aria-label="ProjectMix device settings">
    <nav className="workspace-tabs" aria-label="Settings sections">
      {(["Device", "Mixer"] as const).map((name) => <button key={name} type="button"
        className={section === name ? "workspace-tab is-active" : "workspace-tab"}
        aria-current={section === name ? "page" : undefined} onClick={() => setSection(name)}>{name}</button>)}
    </nav>
    {section === "Device" ? <>
    <h2>Device</h2>
    <dl>
      <div><dt>Name</dt><dd>{device.name}</dd></div>
      <div><dt>Protocol</dt><dd>{device.protocol ?? "Unknown"}</dd></div>
      <div><dt>Vendor</dt><dd>{device.vendor_name ?? "M-Audio"}</dd></div>
      <div><dt>Model</dt><dd>{device.model_name ?? "ProjectMix I/O"}</dd></div>
      <div><dt>GUID</dt><dd>{device.guid ?? "Unavailable"}</dd></div>
      <div><dt>Node</dt><dd>{node}</dd></div>
    </dl>
    <div className="projectmix-diagnostics-copy">
      <button type="button" onClick={() => void copyDebugLog()}>Copy debug log</button>
      {copyStatus && <span role="status">{copyStatus}</span>}
    </div>
    </> : <section aria-label="Mixer settings">
      <h2>Mixer</h2>
      <DeviceStartupSettings guid={device.guid} />
    </section>}
  </section>;
}

export function ProjectMixWorkspace({ device, node }: { device: DeviceInfo; node: string }) {
  const [tab, setTab] = useState<"Mixer" | "Settings">("Mixer");
  return <div className="projectmix-workspace">
    <header className="projectmix-header">
      <span className="projectmix-mark">PM</span>
      <div><strong>{device.name}</strong><span>FireWire control surface</span></div>
    </header>
    <nav className="workspace-tabs" aria-label="ProjectMix workspace">
      {(["Mixer", "Settings"] as const).map((name) => <button key={name} type="button"
        className={tab === name ? "workspace-tab is-active" : "workspace-tab"}
        aria-current={tab === name ? "page" : undefined} onClick={() => setTab(name)}>{name}</button>)}
    </nav>
    <main className="projectmix-content">
      {tab === "Mixer" ? <ProjectMixMixer key={node} node={node} /> : <ProjectMixSettings device={device} node={node} />}
    </main>
  </div>;
}