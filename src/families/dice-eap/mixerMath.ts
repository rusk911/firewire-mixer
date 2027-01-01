import type { MatrixState, MixerBus, MixerChannel, MixerState, RouterDestination, RouterPort, RouterState } from "../../types";

export type Gain = number | null;

export interface MatrixChange {
  row: number;
  col: number;
  db: Gain;
}

export function mixerBusTabs(buses: MixerBus[]): { index: number; label: string }[] {
  return buses.flatMap((bus, index) => {
    if (index > 0 && buses[index - 1].stereo) return [];
    return [{ index, label: bus.label || (bus.stereo ? `Mix Out ${index + 1}/${index + 2}` : `Mix Out ${index + 1}`) }];
  });
}

export function copySourceBusTabs(
  mixer: MixerState,
  row: number,
  router: RouterState | null,
  hideUnused: boolean,
): { index: number; label: string }[] {
  const destination = mixer.buses[row];
  if (!destination) return [];
  return mixerBusTabs(mixer.buses).filter((tab) =>
    tab.index !== row
    && mixer.buses[tab.index].stereo === destination.stereo
    && (!hideUnused || !router || mixerBusHasDestination(router, mixer, tab.index)),
  );
}

export function copyBusChannels(mixer: MixerState, sourceRow: number, destinationRow: number): MixerState {
  const source = mixer.buses[sourceRow];
  const destination = mixer.buses[destinationRow];
  const roots = new Set(mixerBusTabs(mixer.buses).map((tab) => tab.index));
  if (!source || !destination || sourceRow === destinationRow
    || !roots.has(sourceRow) || !roots.has(destinationRow)
    || source.stereo !== destination.stereo || source.channels.length !== destination.channels.length) {
    throw new Error("Cannot copy between these mixer buses");
  }
  const next = structuredClone(mixer);
  next.buses[destinationRow].channels = destination.channels.map((channel, col) => {
    const copied = source.channels[col];
    return {
      ...channel,
      label: copied.label,
      label_color: copied.label_color,
      stereo: copied.stereo,
      fader_db: copied.fader_db,
      pan: copied.pan,
      muted: copied.muted,
      solo: copied.solo,
      compensation_db: copied.compensation_db,
      matrix_overrides: [...copied.matrix_overrides],
    };
  });
  return next;
}

export function mixerHasRouting(router: RouterState): boolean {
  const outputIds = new Set(router.matrix_output_port_ids);
  return router.matrix_input_port_ids.some((inputId) =>
    router.destinations.some((destination) => destination.port.id === inputId && destination.source_id !== null),
  ) || router.destinations.some((destination) =>
    destination.source_id !== null && outputIds.has(destination.source_id),
  );
}

export function mixerInputIsConnected(router: RouterState, col: number, stereo: boolean): boolean {
  const inputIds = [router.matrix_input_port_ids[col], ...(stereo ? [router.matrix_input_port_ids[col + 1]] : [])];
  return inputIds.some((inputId) =>
    inputId !== undefined
    && router.destinations.some((destination) => destination.port.id === inputId && destination.source_id !== null),
  );
}

export function mixerBusHasDestination(router: RouterState, mixer: MixerState, row: number): boolean {
  const bus = mixer.buses[row];
  if (!bus || (row > 0 && mixer.buses[row - 1].stereo)) return false;
  const outputIds = [router.matrix_output_port_ids[row]];
  if (bus.stereo && mixer.buses[row + 1]) outputIds.push(router.matrix_output_port_ids[row + 1]);
  return outputIds.some((outputId) =>
    outputId !== undefined && router.destinations.some((destination) => destination.source_id === outputId),
  );
}

export interface BusDestinationSelection {
  outputId: string | undefined;
  partnerOutputId: string | undefined;
  destinations: RouterDestination[];
  ports: RouterPort[];
  pairs: RouterPort[];
  selected: string;
  assigned: RouterDestination[];
}

export function busDestinationSelection(
  router: RouterState | null,
  row: number,
  stereo: boolean,
): BusDestinationSelection {
  const outputId = router?.matrix_output_port_ids[row];
  const partnerOutputId = stereo ? router?.matrix_output_port_ids[row + 1] : undefined;
  const destinations = router?.destinations ?? [];
  const ports = destinations.map((destination) => destination.port);
  const pairs = ports.filter(
    (port) => port.stereo_partner_id && ports.some((candidate) => candidate.id === port.stereo_partner_id),
  );
  const leftAssigned = outputId ? destinations.filter((destination) => destination.source_id === outputId) : [];
  const rightAssigned = partnerOutputId
    ? destinations.filter((destination) => destination.source_id === partnerOutputId)
    : [];
  const assigned = [...leftAssigned, ...rightAssigned];

  let selected = "";
  if (stereo) {
    if (leftAssigned.length === 0 && rightAssigned.length === 0) {
      selected = "";
    } else if (
      leftAssigned.length === 1
      && rightAssigned.length === 1
      && pairs.some(
        (port) => port.id === leftAssigned[0].port.id && port.stereo_partner_id === rightAssigned[0].port.id,
      )
    ) {
      selected = leftAssigned[0].port.id;
    } else {
      selected = "__custom__";
    }
  } else if (leftAssigned.length === 0) {
    selected = "";
  } else if (leftAssigned.length === 1) {
    selected = leftAssigned[0].port.id;
  } else {
    selected = "__custom__";
  }

  return { outputId, partnerOutputId, destinations, ports, pairs, selected, assigned };
}

export function busDestinationRouteUpdates(
  router: RouterState,
  row: number,
  stereo: boolean,
  value: string,
): { destinationId: string; sourceId: string | null }[] {
  const { outputId, partnerOutputId, destinations, ports, assigned } = busDestinationSelection(router, row, stereo);
  if (!outputId) return [];

  const targetIds = new Set<string>();
  const updates: { destinationId: string; sourceId: string | null }[] = [];
  const currentSource = (destinationId: string) =>
    destinations.find((destination) => destination.port.id === destinationId)?.source_id ?? null;

  if (value) {
    const port = ports.find((candidate) => candidate.id === value);
    if (!port) return [];
    const partnerId = stereo ? port.stereo_partner_id : null;
    if (stereo && (!partnerOutputId || !partnerId || !ports.some((candidate) => candidate.id === partnerId))) {
      return [];
    }
    targetIds.add(value);
    if (currentSource(value) !== outputId) {
      updates.push({ destinationId: value, sourceId: outputId });
    }
    if (stereo && partnerOutputId && partnerId) {
      targetIds.add(partnerId);
      if (currentSource(partnerId) !== partnerOutputId) {
        updates.push({ destinationId: partnerId, sourceId: partnerOutputId });
      }
    }
  }

  for (const destination of assigned) {
    if (!targetIds.has(destination.port.id)) {
      updates.push({ destinationId: destination.port.id, sourceId: null });
    }
  }

  return updates;
}

export function panGain(pan: number, side: "left" | "right"): Gain {
  const position = Math.max(-1, Math.min(1, pan));
  const amplitude = side === "left" ? (1 - position) / 2 : (1 + position) / 2;
  return amplitude === 0 ? null : 20 * Math.log10(amplitude);
}

export function balanceGain(pan: number, side: "left" | "right"): Gain {
  const position = Math.max(-1, Math.min(1, pan));
  const amplitude = side === "left" ? Math.min(1, 1 - position) : Math.min(1, 1 + position);
  return amplitude === 0 ? null : 20 * Math.log10(amplitude);
}

export function channelPeak(input: Gain, channel: MixerChannel, bus: MixerBus, col: number, side: number): Gain {
  if (input === null) return null;
  if (channel.pfm) return input;
  const anySolo = bus.channels.some((candidate) => candidate.solo);
  if (channel.muted || (anySolo && !channel.solo) || channel.fader_db === null) return null;
  const override = channel.matrix_overrides[side];
  let gain = override ?? channel.fader_db + channel.compensation_db;
  if (override === null && channel.stereo && !!bus.channels[col + 1]) {
    const pan = balanceGain(channel.pan, side === 0 ? "left" : "right");
    if (pan === null) return null;
    gain += pan;
  }
  return input + gain;
}

export function masterPeaks(
  row: number,
  stereo: boolean,
  router: RouterState | null,
  getPeak: (portId: string) => Gain,
): Gain[] {
  return (stereo ? [row, row + 1] : [row]).map((output) => {
    const sourceId = router?.matrix_output_port_ids[output];
    const peaks = router?.destinations
      .filter((destination) => destination.source_id === sourceId)
      .map((destination) => getPeak(destination.port.id))
      .filter((value): value is number => value !== null) ?? [];
    return peaks.length ? Math.max(...peaks) : null;
  });
}

export function matrixGain(
  fader: Gain,
  master: Gain,
  muted: boolean,
  channelPan?: number,
  side?: "left" | "right",
  isStereoChannel = false,
): Gain {
  if (muted || fader === null || master === null) return null;
  let gain = fader + master;
  if (side !== undefined) {
    const channelOffset = isStereoChannel
      ? balanceGain(channelPan ?? 0, side)
      : panGain(channelPan ?? 0, side);
    if (channelOffset === null) return null;
    gain += channelOffset;
  }
  return gain <= -60 ? null : Math.min(12, gain);
}

export function createMixerState(matrix: MatrixState): MixerState {
  return {
    buses: matrix.gains.map((row) => ({
      label: null,
      stereo: false,
      master_db: 0,
      channels: row.map((gain) => ({
        label: null,
        label_color: null,
        stereo: false,
        fader_db: gain === null ? null : Math.max(-59.9, Math.min(6, gain)),
        pan: 0,
        muted: false,
        solo: false,
        pfm: false,
        compensation_db: gain === null ? 0 : gain - Math.max(-59.9, Math.min(6, gain)),
        matrix_overrides: [null, null],
      })),
    })),
  };
}

export function busRoot(mixer: MixerState, row: number): number {
  return row > 0 && mixer.buses[row - 1]?.stereo ? row - 1 : row;
}

function logicalChannel(bus: MixerBus, col: number): MixerChannel {
  return col > 0 && bus.channels[col - 1]?.stereo ? bus.channels[col - 1] : bus.channels[col];
}

export function projectBus(mixer: MixerState, row: number): MatrixChange[] {
  const root = busRoot(mixer, row);
  const bus = mixer.buses[root];
  if (!bus) return [];
  const anySolo = bus.channels.some((_, index) => logicalChannel(bus, index).solo);
  const changes: MatrixChange[] = [];
  const busStereo = bus.stereo && !!mixer.buses[root + 1];
  const sides = busStereo ? 2 : 1;

  for (let col = 0; col < bus.channels.length; col += 1) {
    const channel = logicalChannel(bus, col);
    const channelStereo = col > 0 && bus.channels[col - 1]?.stereo
      ? true
      : !!(channel.stereo && bus.channels[col + 1]);
    const channelSide = col > 0 && bus.channels[col - 1]?.stereo ? 1 : 0;

    const muted = channel.muted || (anySolo && !channel.solo);
    const fader = channel.fader_db === null ? null : channel.fader_db + channel.compensation_db;

    for (let side = 0; side < sides; side += 1) {
      if (busStereo && channelStereo && side !== channelSide) {
        changes.push({ row: root + side, col, db: null });
        continue;
      }
      const direction = busStereo ? (side === 0 ? "left" : "right") : undefined;
      const calculated = matrixGain(fader, bus.master_db, muted, channel.pan, direction, channelStereo);
      const override = channel.matrix_overrides[side];
      const overridden = override !== null && bus.master_db !== null ? override + bus.master_db : null;
      const db = !muted && fader !== null && overridden !== null
        ? (overridden <= -60 ? null : Math.min(12, overridden))
        : calculated;
      changes.push({ row: root + side, col, db });
    }
  }
  return changes;
}

export function editMatrixGain(
  mixer: MixerState,
  matrix: MatrixState,
  row: number,
  col: number,
  target: Gain,
): { mixer: MixerState; changes: MatrixChange[] } {
  if (target !== null && target <= -60) target = null;
  const next = structuredClone(mixer);
  const root = busRoot(next, row);
  const bus = next.buses[root];
  if (!bus || col < 0 || col >= bus.channels.length) return { mixer: next, changes: [] };

  const logicalCol = col > 0 && bus.channels[col - 1]?.stereo ? col - 1 : col;
  const channel = bus.channels[logicalCol];
  const stereo = bus.stereo && !!next.buses[root + 1];
  const channelStereo = channel.stereo && !!bus.channels[logicalCol + 1];
  const side = row - root;
  const colSide = col - logicalCol;

  if (stereo && channelStereo && side !== colSide) {
    return { mixer: next, changes: [] };
  }

  channel.muted = false;
  if (bus.channels.some((candidate) => candidate.solo) && !channel.solo) channel.solo = true;
  channel.matrix_overrides = [null, null];
  const limit = 6;
  let required: Gain = target;

  if (stereo) {
    const values: [Gain, Gain] = channelStereo
      ? [matrix.gains[root]?.[logicalCol] ?? null, matrix.gains[root + 1]?.[logicalCol + 1] ?? null]
      : [matrix.gains[root]?.[logicalCol] ?? null, matrix.gains[root + 1]?.[logicalCol] ?? null];
    values[side] = target;
    const amplitudes = values.map((value) => (value === null ? 0 : 10 ** (value / 20)));
    const [ampLeft, ampRight] = amplitudes;

    if (channelStereo) {
      const peakAmp = Math.max(ampLeft, ampRight);
      if (peakAmp === 0) {
        required = null;
      } else {
        channel.pan = (ampRight - ampLeft) / peakAmp;
        required = 20 * Math.log10(peakAmp);
      }
    } else {
      const total = ampLeft + ampRight;
      if (total === 0) {
        required = null;
      } else {
        channel.pan = (ampRight - ampLeft) / total;
        required = 20 * Math.log10(total);
      }
    }
  }

  if (required === null) {
    channel.fader_db = null;
    channel.compensation_db = 0;
  } else {
    if (bus.master_db === null) bus.master_db = 0;
    let needed = required - bus.master_db;
    if (needed > limit) {
      bus.master_db = Math.min(6, bus.master_db + needed - limit);
      needed = required - bus.master_db;
    }
    channel.fader_db = Math.max(-59.9, Math.min(limit, needed));
    channel.compensation_db = needed - channel.fader_db;
  }

  const changes = projectBus(next, root).filter((change) => {
    const previous = matrix.gains[change.row]?.[change.col] ?? null;
    return previous === null || change.db === null ? previous !== change.db : Math.abs(previous - change.db) > 0.0001;
  });
  return { mixer: next, changes };
}
