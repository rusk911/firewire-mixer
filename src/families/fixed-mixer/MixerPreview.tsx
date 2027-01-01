import { invoke } from "@tauri-apps/api/core";
import { Fragment, useEffect, useRef, useState, type CSSProperties } from "react";
import { ChannelLabelInput } from "../../components/ChannelLabelInput";
import { RotaryCellKnob } from "../../components/RotaryCellKnob";
import { Fader, PanControl } from "../dice-eap/tabs/MixerTab";
import {
  busLabel, createPreview, destinationLabel, setBusStereo, setChannelStereo, setMatrixGain, updateBus, updateChannel,
  type PreviewPorts, type PreviewState,
} from "./previewState";

interface PreviewInfo {
  name: string;
  ports: PreviewPorts;
  guid: string;
}

interface MeterLevels {
  sources: (number | null)[];
  destinations: (number | null)[];
}

interface SavedMixer {
  gains: (number | null)[][];
  mixer: PreviewState["mixer"];
}

interface ClockStatus {
  sample_rate: number | null;
  active_source: string;
  configured_source: string | null;
  sources: string[];
  stream_active: boolean | null;
}

function reasonMessage(reason: unknown): string {
  return reason instanceof Error ? reason.message : String(reason);
}

export function FirefaceWorkspace({ node }: { node: string | null }) {
  const [info, setInfo] = useState<PreviewInfo | null>(null);
  const [saved, setSaved] = useState<SavedMixer | null>(null);
  const [error, setError] = useState("");

  useEffect(() => {
    if (!node) {
      setInfo(null);
      setError("");
      return;
    }
    let active = true;
    setInfo(null);
    setError("");
    void invoke<PreviewInfo>("get_fireface_info", { node }).then(async (result) => {
      const snapshot = await invoke<SavedMixer | null>("get_fireface_mixer", { node, guid: result.guid });
      if (active) { setSaved(snapshot); setInfo(result); }
    }).catch(
      (reason: unknown) => { if (active) setError(reasonMessage(reason)); },
    );
    return () => { active = false; };
  }, [node]);

  if (!node) return <main className="launch-state">Select a detected Fireface device from the tray.</main>;
  if (error) return <main className="launch-state launch-state--error" role="alert">Mixer unavailable: {error}</main>;
  if (!info) return <main className="launch-state">Initializing mixer…</main>;
  return <PreviewWorkspace key={node} node={node} info={info} saved={saved} />;
}

function PreviewWorkspace({ info, node, saved }: { info: PreviewInfo; node: string; saved: SavedMixer | null }) {
  const [state, setState] = useState(() => {
    const initial = createPreview(info.ports);
    return saved ? { matrix: { ...initial.matrix, gains: saved.gains }, mixer: saved.mixer } : initial;
  });
  const [tab, setTab] = useState<"Mixer" | "Matrix">("Mixer");
  const [meters, setMeters] = useState<MeterLevels | null>(null);
  const [meterError, setMeterError] = useState("");
  const [writeError, setWriteError] = useState("");
  const [clock, setClock] = useState<ClockStatus | null>(null);
  const [clockError, setClockError] = useState("");
  const [clockChangeError, setClockChangeError] = useState("");
  const [clockBusy, setClockBusy] = useState(false);
  const [clockChoice, setClockChoice] = useState<string | null>(null);
  const clockPending = useRef(false);
  const lastSent = useRef(state);
  const revision = useRef(Date.now() * 1000);

  useEffect(() => {
    if (state === lastSent.current || writeError) return;
    lastSent.current = state;
    revision.current += 1;
    void invoke("set_fireface_mixer", {
      node, guid: info.guid, revision: revision.current, gains: state.matrix.gains, mixer: state.mixer,
    }).catch((reason: unknown) => setWriteError(reasonMessage(reason)));
  }, [node, info.guid, state, writeError]);

  useEffect(() => {
    let active = true;
    let timer: ReturnType<typeof setTimeout>;
    async function poll() {
      try {
        const levels = await invoke<MeterLevels>("get_fireface_meters", { node, guid: info.guid });
        if (levels.sources.length !== info.ports.sources.length ||
            levels.destinations.length !== info.ports.destinations.length) {
          throw new Error("Meter data does not match the device port layout");
        }
        if (active) {
          setMeters(levels);
          setMeterError("");
        }
      } catch (reason) {
        if (active) {
          setMeters(null);
          setMeterError(reasonMessage(reason));
        }
      } finally {
        if (active) timer = setTimeout(() => { void poll(); }, 500);
      }
    }
    void poll();
    return () => { active = false; clearTimeout(timer); };
  }, [node, info]);

  useEffect(() => {
    let active = true;
    let timer: ReturnType<typeof setTimeout>;
    async function poll() {
      try {
        const status = await invoke<ClockStatus>("get_fireface_clock", { node, guid: info.guid });
        if (active && !clockPending.current) {
          setClock(status);
          setClockError("");
        }
      } catch (reason) {
        if (active && !clockPending.current) {
          setClock(null);
          setClockError(reasonMessage(reason));
        }
      } finally {
        if (active) timer = setTimeout(() => { void poll(); }, 1500);
      }
    }
    void poll();
    return () => { active = false; clearTimeout(timer); };
  }, [node, info.guid]);

  async function changeClock(source: string) {
    if (!window.confirm("Changing clock source rewrites the device configuration. Unreadable settings, including phantom power, nominal levels and digital routing, may reset to defaults. Stop audio first. Continue?")) return;
    clockPending.current = true;
    setClockBusy(true);
    setClockChangeError("");
    try {
      await invoke("set_fireface_clock", { node, guid: info.guid, source });
      setClock(await invoke<ClockStatus>("get_fireface_clock", { node, guid: info.guid }));
      setClockChoice(source);
      setClockChangeError("");
    } catch (reason) {
      setClockChangeError(reasonMessage(reason));
    } finally {
      clockPending.current = false;
      setClockBusy(false);
    }
  }

  return (
    <div className="dice-workspace fixed-mixer-preview">
      <header className="fixed-mixer-preview-header">
        <div className="device-identity">
          <span className="device-family-mark" aria-hidden="true">M</span>
          <div className="identity-copy"><span className="eyebrow">FIREFACE MIXER</span><strong>{info.name}</strong></div>
        </div>
        <div className="fireface-clock">
          <span>Rate: {clock?.sample_rate == null ? "unknown" : `${clock.sample_rate.toLocaleString()} Hz`} (host-controlled)</span>
          <span>Streaming: {clock?.stream_active == null ? "unknown" : clock.stream_active ? "active" : "inactive"}</span>
          <label>Clock:
            <select aria-label="Clock source" value={clock?.configured_source ?? clockChoice ?? ""}
              disabled={!clock || clockBusy || !!writeError} onChange={(event) => { void changeClock(event.currentTarget.value); }}>
              <option value="" disabled>Unknown</option>
              {clock?.sources.map((source) => <option key={source} value={source}>{source}</option>)}
            </select>
          </label>
          {clock && <span>Active: {clock.active_source}</span>}
        </div>
      </header>
      {meterError && <div className="settings-load-error" role="alert">Meter read failed: {meterError}</div>}
      {writeError && <div className="settings-load-error" role="alert">Mixer update failed: {writeError}. Close and reopen the device to reinitialize.</div>}
      {clockError && <div className="settings-load-error" role="alert">Clock status failed: {clockError}</div>}
      {clockChangeError && <div className="settings-load-error" role="alert">Clock change failed: {clockChangeError}</div>}
      <nav className="workspace-tabs" aria-label="Device workspace">
        {(["Mixer", "Matrix"] as const).map((name) =>
          <button key={name} type="button" className={`workspace-tab${tab === name ? " is-active" : ""}`}
            aria-current={tab === name ? "page" : undefined} onClick={() => setTab(name)}>{name}</button>)}
      </nav>
      <main className="workspace-content" inert={!!writeError}>
        {tab === "Mixer" ? <PreviewMixer state={state} setState={setState} meters={meters} /> : <PreviewMatrix state={state} setState={setState} />}
      </main>
    </div>
  );
}

type StateSetter = React.Dispatch<React.SetStateAction<PreviewState>>;

function Meters({ values, label }: { values: (number | null | undefined)[]; label: string }) {
  return <div className="strip-meters" aria-label={`${label} hardware peak levels`}>
    {values.map((db, index) => <div className="strip-meter" key={index}
      title={db == null ? "Silent or meter unavailable" : `${db.toFixed(1)} dBFS`}>
      <div className="strip-meter-fill" style={{ "--level": `${db == null ? 0 : Math.max(0, Math.min(100, (db + 60) / 60 * 100))}%` } as CSSProperties} />
    </div>)}
  </div>;
}

function PreviewMixer({ state, setState, meters }: { state: PreviewState; setState: StateSetter; meters: MeterLevels | null }) {
  const [selectedRow, setSelectedRow] = useState(0);
  const [editingBus, setEditingBus] = useState<number | null>(null);
  const [busName, setBusName] = useState("");
  const tabs = state.mixer.buses.flatMap((_, row) =>
    row > 0 && state.mixer.buses[row - 1].stereo ? [] : [{ row, label: busLabel(state, row) }]);
  const selected = tabs.find((entry) => entry.row === selectedRow) ?? tabs[0];
  if (!selected) return <div className="mixer-empty">No output buses are available.</div>;
  const row = selected.row;
  const bus = state.mixer.buses[row];
  const stereo = bus.stereo && !!state.mixer.buses[row + 1];
  const destination = destinationLabel(state, row);
  const displayDb = (db: number | null) => db === null ? "−∞" : db.toFixed(1);

  return (
    <section className="mixer-tab" aria-label="Fixed-routing mixer">
      <div className="mixer-bus-tabs" role="tablist" aria-label="Mix buses">
        {tabs.map((entry) => editingBus === entry.row ? (
          <input key={entry.row} className="mixer-bus-rename" aria-label="Bus name" autoFocus value={busName}
            onChange={(event) => setBusName(event.currentTarget.value)}
            onBlur={() => {
              setState((current) => updateBus(current, entry.row, { label: busName.trim() || null }));
              setEditingBus(null);
            }}
            onKeyDown={(event) => {
              if (event.key === "Enter") event.currentTarget.blur();
              if (event.key === "Escape") setEditingBus(null);
            }} />
        ) : (
          <button key={entry.row} type="button" role="tab" aria-selected={row === entry.row}
            className={`mixer-bus-tab${row === entry.row ? " is-active" : ""}`}
            title={entry.label} onClick={() => setSelectedRow(entry.row)}
            onDoubleClick={() => { setEditingBus(entry.row); setBusName(state.mixer.buses[entry.row].label ?? ""); }}>
            {entry.label}
          </button>
        ))}
      </div>
      <div className="mixer-body">
        <div className="mixer-channels">
          {bus.channels.map((channel, col) => {
            if (col > 0 && bus.channels[col - 1].stereo) return null;
            const linked = channel.stereo && !!bus.channels[col + 1];
            const source = state.matrix.column_labels[col];
            const sourceLabel = linked ? `${source} / ${state.matrix.column_labels[col + 1]}` : source;
            const change = (patch: Partial<typeof channel>) => setState((current) => updateChannel(current, row, col, patch));
            return (
              <article className={`mixer-strip${linked ? " is-stereo" : ""}`} key={col}>
                <div className="strip-source fixed-mixer-source" title={sourceLabel}>{sourceLabel}</div>
                <div className="strip-top-controls">
                  <button type="button" title="Stereo link" aria-label={`Stereo link ${sourceLabel}`} aria-pressed={linked}
                    disabled={col + 1 >= bus.channels.length || (!linked && !!bus.channels[col + 1]?.stereo)}
                    onClick={() => setState((current) => setChannelStereo(current, row, col, !linked))}>Stereo</button>
                </div>
                {stereo ? <PanControl label={`${linked ? "Balance" : "Pan"} ${sourceLabel}`} value={channel.pan}
                  onChange={(pan) => change({ pan })} /> : <div className="strip-pan-spacer" />}
                <div className="strip-fader-area">
                  <Fader label={`Fader ${sourceLabel}`} value={channel.fader_db} max={6} intervalMs={50}
                    onChange={(fader_db) => change({ fader_db })} />
                  <Meters label={sourceLabel} values={linked ? [meters?.sources[col], meters?.sources[col + 1]] : [meters?.sources[col]]} />
                </div>
                <output className="strip-value">{displayDb(channel.fader_db)}</output>
                <div className="strip-actions">
                  <button type="button" aria-label={`Solo ${sourceLabel}`} aria-pressed={channel.solo} onClick={() => change({ solo: !channel.solo })}>S</button>
                  <button type="button" aria-label={`Mute ${sourceLabel}`} aria-pressed={channel.muted} onClick={() => change({ muted: !channel.muted })}>M</button>
                </div>
                <ChannelLabelInput value={channel.label ?? sourceLabel} fallback={sourceLabel} label={`Channel label ${col + 1}`}
                  colorId={channel.label_color ?? null} onSave={(label) => change({ label: label || null })}
                  onColorChange={(label_color) => change({ label_color })} />
              </article>
            );
          })}
        </div>
        <aside className={`mixer-master${stereo ? " is-stereo" : ""}`} aria-label="Master">
          <div className="strip-source fixed-mixer-source" title={destination}>{destination}</div>
          <div className="strip-top-controls">
            <button type="button" title="Stereo bus link" aria-pressed={stereo}
              disabled={row + 1 >= state.mixer.buses.length || (!stereo && !!state.mixer.buses[row + 1]?.stereo)}
              onClick={() => setState((current) => setBusStereo(current, row, !stereo))}>Stereo</button>
          </div>
          <div className="strip-pan-spacer" />
          <div className="strip-fader-area"><Fader label="Master fader" value={bus.master_db} max={6} intervalMs={50}
            onChange={(master_db) => setState((current) => updateBus(current, row, { master_db }))} />
            <Meters label={destination} values={stereo ? [meters?.destinations[row], meters?.destinations[row + 1]] : [meters?.destinations[row]]} /></div>
          <output className="strip-value">{displayDb(bus.master_db)}</output>
          <div aria-hidden="true" />
          <div className="master-footer">MASTER</div>
        </aside>
      </div>
    </section>
  );
}

function PreviewMatrix({ state, setState }: { state: PreviewState; setState: StateSetter }) {
  const { matrix } = state;
  const style = {
    "--matrix-cols": matrix.cols,
    "--matrix-rows": matrix.rows,
    "--matrix-min-width": `${110 + matrix.cols * 36}px`,
    "--matrix-min-height": `${48 + matrix.rows * 36}px`,
  } as CSSProperties;
  return (
    <section className="matrix-tab" aria-label="Mixer matrix">
      <div className="matrix-toolbar"><div><strong>Crosspoint matrix</strong>
        <span>{matrix.rows} outputs × {matrix.cols} inputs</span></div></div>
      <div className="matrix-viewport">
        <div className="matrix-grid" style={style}>
          <div className="matrix-corner" aria-hidden="true">OUT / IN</div>
          {matrix.column_labels.map((label, col) => <div className="matrix-column-label" key={col} title={label}>{label}</div>)}
          {matrix.row_labels.map((label, row) => <Fragment key={row}>
            <div className="matrix-row-label" title={label}>{label}</div>
            {matrix.column_labels.map((_, col) => <RotaryCellKnob key={col} row={row} col={col} meter={false} maxDb={6}
              db={matrix.gains[row][col]}
              onChange={(db) => setState((current) => setMatrixGain(current, row, col, db))}
              onCommit={() => {}} />)}
          </Fragment>)}
        </div>
      </div>
      <div className="matrix-footer"><span>Maximum gain +6 dB</span></div>
    </section>
  );
}
