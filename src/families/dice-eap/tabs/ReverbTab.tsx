import { invoke } from "@tauri-apps/api/core";
import { useEffect, useState } from "react";

type Algorithm = "room1" | "room2" | "room3" | "hall1" | "hall2" | "plate" | "delay" | "echo";
type Parameter = "return_level" | "duration" | "feedback";
type ReverbState = { algorithm: Algorithm; return_level: number; duration: number; feedback: number };
type ReverbCommand = { type: "algorithm"; value: Algorithm } | { type: Parameter; value: number };

const algorithms: [Algorithm, string][] = [
  ["room1", "Room 1"], ["room2", "Room 2"], ["room3", "Room 3"],
  ["hall1", "Hall 1"], ["hall2", "Hall 2"], ["plate", "Plate"],
  ["delay", "Delay"], ["echo", "Echo"],
];
const parameters: [Parameter, string][] = [
  ["return_level", "Return level"], ["duration", "Duration"], ["feedback", "Feedback"],
];

export function ReverbTab({ node, guid }: { node: string; guid: string | null }) {
  const [state, setState] = useState<ReverbState | null>(null);
  const [values, setValues] = useState<Record<Parameter, string>>({ return_level: "", duration: "", feedback: "" });
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");

  useEffect(() => {
    let disposed = false;
    if (!guid) {
      setError("Device GUID is unavailable; reverb controls cannot be used safely.");
      return;
    }
    setBusy(true);
    invoke<ReverbState>("get_reverb_state", { node, guid }).then(
      (next) => {
        if (disposed) return;
        setState(next);
        setValues({ return_level: String(next.return_level), duration: String(next.duration), feedback: String(next.feedback) });
        setError("");
      },
      (reason: unknown) => { if (!disposed) setError(String(reason)); },
    ).finally(() => { if (!disposed) setBusy(false); });
    return () => { disposed = true; };
  }, [node, guid]);

  async function update(command: ReverbCommand) {
    if (!guid || busy) return;
    setBusy(true);
    try {
      const next = await invoke<ReverbState>("set_reverb_control", { node, guid, command });
      setState(next);
      setValues({ return_level: String(next.return_level), duration: String(next.duration), feedback: String(next.feedback) });
      setError("");
    } catch (reason) {
      setError(`${String(reason)}. Reopen this tab to reload the device state.`);
      setState(null);
    } finally {
      setBusy(false);
    }
  }

  return (
    <section className="settings-section reverb-settings" aria-label="Reverb">
      <h1>Reverb</h1>
      <p>Route audio to the reverb inputs and its outputs in the Router tab. Values use the device's 0–255 scale.</p>
      {error && <p className="device-settings-error" role="alert">{error}</p>}
      {busy && <p role="status">Communicating with device…</p>}
      {state && <>
        <label className="settings-select">
          <span>Type</span>
          <select value={state.algorithm} disabled={busy}
            onChange={(event) => {
              const algorithm = algorithms.find(([value]) => value === event.currentTarget.value);
              if (algorithm) void update({ type: "algorithm", value: algorithm[0] });
            }}>
            {algorithms.map(([value, label]) => <option key={value} value={value}>{label}</option>)}
          </select>
        </label>
        {parameters.map(([parameter, label]) => (
          <form key={parameter} className="reverb-parameter" onSubmit={(event) => {
            event.preventDefault();
            const value = Number(values[parameter]);
            if (values[parameter] !== "" && Number.isInteger(value) && value >= 0 && value <= 255) {
              void update({ type: parameter, value });
            }
          }}>
            <label>
              <span>{label}</span>
              <input type="number" min="0" max="255" step="1" required disabled={busy}
                value={values[parameter]}
                onChange={(event) => {
                  const value = event.currentTarget.value;
                  setValues((previous) => ({ ...previous, [parameter]: value }));
                }} />
            </label>
            <button type="submit" disabled={busy}>Apply</button>
          </form>
        ))}
      </>}
    </section>
  );
}
