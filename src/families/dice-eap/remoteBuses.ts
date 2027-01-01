import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { useEffect, useState } from "react";
import type { DeviceInfo, MixerState, RouterState } from "../../types";
import { resolveLabelColor } from "../../labelColors";
import { matrixStore } from "./matrixStore";
import { channelPeak, masterPeaks, mixerBusHasDestination, mixerInputIsConnected } from "./mixerMath";

type RemoteAction =
  | { type: "master"; value: number | null }
  | { type: "fader"; channel: number; value: number | null }
  | { type: "pan"; channel: number; value: number }
  | { type: "mute" | "solo" | "pfm"; channel: number; value: boolean };

type RemoteControl = { node: string; bus: number; action: RemoteAction };

function remoteBuses(mixer: MixerState, labels: string[], router: RouterState | null, hideUnused: boolean) {
  return mixer.buses.map((bus, row) => ({
    name: bus.label || (bus.stereo ? `Mix Out ${row + 1}/${row + 2}` : `Mix Out ${row + 1}`),
    stereo: bus.stereo && !!mixer.buses[row + 1],
    selectable: row === 0 || !mixer.buses[row - 1].stereo,
    has_destination: router ? mixerBusHasDestination(router, mixer, row) : true,
    hide_unused: hideUnused,
    master_db: bus.master_db,
    master_peaks_db: masterPeaks(row, bus.stereo && !!mixer.buses[row + 1], router, matrixStore.getDestinationPeak),
    channels: bus.channels.flatMap((channel, index) => {
      if (index > 0 && bus.channels[index - 1].stereo) return [];
      const linked = channel.stereo && !!bus.channels[index + 1];
      const labelColor = resolveLabelColor(channel.label_color);
      return [{
        index,
        name: channel.label || (linked ? `${labels[index]} / ${labels[index + 1]}` : labels[index] || `Input ${index + 1}`),
        label_color: labelColor ? { background: labelColor.background, color: labelColor.color } : null,
        connected: router ? mixerInputIsConnected(router, index, linked) : true,
        fader_db: channel.fader_db,
        peaks_db: (linked ? [index, index + 1] : [index]).map((input, side) =>
          channelPeak(matrixStore.getInputPeak(input), channel, bus, index, bus.stereo && linked ? side : 0)),
        pan: channel.pan,
        muted: channel.muted,
        solo: channel.solo,
        pfm: channel.pfm,
      }];
    }),
  }));
}

export function useRemoteBuses(device: DeviceInfo, onError: (message: string) => void, hideUnused: boolean | null) {
  const [enabled, setEnabled] = useState(false);
  useEffect(() => {
    let disposed = false;
    async function refresh() {
      try {
        const running = await invoke<boolean>("remote_server_running");
        if (!disposed) setEnabled(running);
      } catch (reason) {
        if (!disposed) onError(`Remote server: ${String(reason)}`);
      }
    }
    void refresh();
    const timer = setInterval(() => void refresh(), 3000);
    return () => { disposed = true; clearInterval(timer); };
  }, [onError]);

  useEffect(() => {
    if (!enabled || matrixStore.getRouterState()?.node === device.node_path) return;
    let disposed = false;
    void invoke<RouterState>("get_router_state", { node: device.node_path }).then((router) => {
      if (!disposed) matrixStore.setRouterState(router);
    }).catch((reason: unknown) => {
      if (!disposed) onError(`Remote mixer routing: ${String(reason)}`);
    });
    return () => { disposed = true; };
  }, [device.node_path, enabled, onError]);

  useEffect(() => {
    if (!device.guid) return;
    const guid = device.guid;
    let disposed = false;
    let stopListening: (() => void) | undefined;
    let publishing = false;
    let ready = false;
    let pending: ReturnType<typeof remoteBuses> | undefined;
    let last = "";
    let watched = true;
    let lastMeterUpdate = 0;

    async function publish() {
      if (publishing || !pending) return;
      publishing = true;
      try {
        while (pending && !disposed) {
          const buses = pending;
          pending = undefined;
          watched = await invoke<boolean>("publish_remote_buses", { node: device.node_path, guid, buses });
        }
      } catch (reason) {
        last = "";
        if (!disposed) onError(`Remote mixer: ${String(reason)}`);
      } finally {
        publishing = false;
        if (pending && !disposed) void publish();
      }
    }

    function update() {
      const snapshot = matrixStore.getSnapshot();
      if (!ready || hideUnused === null) return;
      const buses = snapshot.mixerLoaded && snapshot.mixer && snapshot.matrix?.node === device.node_path
        ? remoteBuses(snapshot.mixer, snapshot.matrix.column_labels,
          snapshot.routerState?.node === device.node_path ? snapshot.routerState : null, hideUnused)
        : [];
      const serialized = JSON.stringify(buses);
      if (serialized === last) return;
      last = serialized;
      pending = buses;
      void publish();
    }

    void listen<RemoteControl>("remote-control", ({ payload }) => {
      if (payload.node !== device.node_path) return;
      const { bus, action } = payload;
      const snapshot = matrixStore.getSnapshot();
      if (!snapshot.mixerLoaded || !snapshot.mixer?.buses[bus]) return;
      if (action.type === "master") {
        matrixStore.updateBus(bus, { master_db: action.value });
      } else {
        const channel = snapshot.mixer.buses[bus].channels[action.channel];
        if (!channel || (action.channel > 0 && snapshot.mixer.buses[bus].channels[action.channel - 1].stereo)) return;
        switch (action.type) {
          case "fader": matrixStore.updateChannel(bus, action.channel, { fader_db: action.value }); break;
          case "pan": matrixStore.updateChannel(bus, action.channel, { pan: action.value }); break;
          case "mute": matrixStore.updateChannel(bus, action.channel, { muted: action.value }); break;
          case "solo": matrixStore.updateChannel(bus, action.channel, { solo: action.value }); break;
          case "pfm": matrixStore.updateChannel(bus, action.channel, { pfm: action.value }, false); break;
        }
      }
    }).then((unlisten) => {
      if (disposed) unlisten();
      else { stopListening = unlisten; ready = true; update(); }
    }).catch((reason: unknown) => { if (!disposed) onError(`Remote mixer listener: ${String(reason)}`); });
    const unsubscribe = matrixStore.subscribe(update);
    const updateMeters = () => {
      // Without clients, 1 Hz is enough to keep the first snapshot fresh and to notice a new one.
      if (!watched && Date.now() - lastMeterUpdate < 1000) return;
      lastMeterUpdate = Date.now();
      update();
    };
    const unsubscribeMeters = enabled ? matrixStore.subscribeMeters(updateMeters) : () => {};
    return () => {
      disposed = true;
      unsubscribe();
      unsubscribeMeters();
      stopListening?.();
    };
  }, [device.guid, device.node_path, enabled, hideUnused, onError]);
  return enabled;
}
