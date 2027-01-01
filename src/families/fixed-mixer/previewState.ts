import { createMixerState, editMatrixGain, projectBus, type MatrixChange } from "../dice-eap/mixerMath.ts";
import type { MatrixState, MixerBus, MixerChannel, MixerState } from "../../types";

export interface PreviewPorts {
  sources: string[];
  destinations: string[];
}

export interface PreviewState {
  matrix: MatrixState;
  mixer: MixerState;
}

export function createPreview(ports: PreviewPorts): PreviewState {
  const rows = ports.destinations.length;
  const cols = ports.sources.length;
  const matrix: MatrixState = {
    node: "preview",
    rows,
    cols,
    row_labels: [...ports.destinations],
    column_labels: [...ports.sources],
    gains: Array.from({ length: rows }, () => Array<number | null>(cols).fill(null)),
    input_peaks_db: Array<number | null>(cols).fill(null),
  };
  const mixer = createMixerState(matrix);
  for (let row = 0; row + 1 < rows; row += 2) mixer.buses[row].stereo = true;
  return { matrix, mixer };
}

function applyChanges(matrix: MatrixState, changes: MatrixChange[]): MatrixState {
  const gains = matrix.gains.map((row) => [...row]);
  for (const { row, col, db } of changes) {
    if (gains[row] && col >= 0 && col < gains[row].length) gains[row][col] = db === null ? null : Math.min(6, db);
  }
  return { ...matrix, gains };
}

export function destinationLabel(state: PreviewState, row: number): string {
  const bus = state.mixer.buses[row];
  if (!bus) return "";
  const name = state.matrix.row_labels[row] ?? `Output ${row + 1}`;
  const partner = bus.stereo ? state.matrix.row_labels[row + 1] : undefined;
  return partner ? `${name} / ${partner}` : name;
}

export function busLabel(state: PreviewState, row: number): string {
  return state.mixer.buses[row]?.label || destinationLabel(state, row);
}

export function updateBus(state: PreviewState, row: number, patch: Partial<Omit<MixerBus, "channels">>): PreviewState {
  if (!state.mixer.buses[row]) return state;
  const mixer = structuredClone(state.mixer);
  Object.assign(mixer.buses[row], patch);
  const changes = "master_db" in patch ? projectBus(mixer, row) : [];
  return { mixer, matrix: applyChanges(state.matrix, changes) };
}

export function updateChannel(state: PreviewState, row: number, col: number, patch: Partial<MixerChannel>): PreviewState {
  if (!state.mixer.buses[row]?.channels[col]) return state;
  const mixer = structuredClone(state.mixer);
  const channel = mixer.buses[row].channels[col];
  Object.assign(channel, patch);
  const affectsAudio = ["fader_db", "pan", "muted", "solo"].some((key) => key in patch);
  if ("fader_db" in patch || "pan" in patch) {
    channel.compensation_db = 0;
    channel.matrix_overrides = [null, null];
  }
  return { mixer, matrix: applyChanges(state.matrix, affectsAudio ? projectBus(mixer, row) : []) };
}

export function setBusStereo(state: PreviewState, row: number, stereo: boolean): PreviewState {
  const buses = state.mixer.buses;
  if (!buses[row] || !buses[row + 1] || buses[row - 1]?.stereo || (stereo && buses[row + 1].stereo)) return state;
  const mixer = structuredClone(state.mixer);
  mixer.buses[row].stereo = stereo;
  const changes = projectBus(mixer, row);
  if (!stereo) changes.push(...projectBus(mixer, row + 1));
  return { mixer, matrix: applyChanges(state.matrix, changes) };
}

export function setChannelStereo(state: PreviewState, row: number, col: number, stereo: boolean): PreviewState {
  const channels = state.mixer.buses[row]?.channels;
  if (!channels?.[col] || !channels[col + 1] || channels[col - 1]?.stereo || (stereo && channels[col + 1].stereo)) return state;
  const mixer = structuredClone(state.mixer);
  mixer.buses[row].channels[col].stereo = stereo;
  return { mixer, matrix: applyChanges(state.matrix, projectBus(mixer, row)) };
}

export function setMatrixGain(state: PreviewState, row: number, col: number, db: number | null): PreviewState {
  if (row < 0 || row >= state.matrix.rows || col < 0 || col >= state.matrix.cols) return state;
  const result = editMatrixGain(state.mixer, state.matrix, row, col, db === null ? null : Math.min(6, db));
  return { mixer: result.mixer, matrix: applyChanges(state.matrix, result.changes) };
}
