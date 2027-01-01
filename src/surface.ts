import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { useEffect, useRef, useState } from "react";

export interface SurfaceStrip {
  id: string;
  name: string;
  /** Fader position in dB; -60 means -inf. */
  fader_db: number;
  /** -1 (left) .. 1 (right); null when the strip has no pan. */
  pan: number | null;
  /** Aux send in dB; null when the strip has no aux send. */
  aux_db: number | null;
  muted: boolean;
  solo: boolean;
  selected: boolean;
  meter_db: number | null;
}

export type SurfaceCommand = { strip: string } & (
  | { type: "fader" | "aux"; value_db: number }
  | { type: "pan"; value: number }
  | { type: "mute" | "solo"; enabled: boolean }
  | { type: "select" }
);

/**
 * Publishes the visible workspace to the control surface. Focus selects a mixer,
 * but losing focus does not release it.
 */
export function useControlSurface(
  strips: SurfaceStrip[] | null,
  onCommand: (command: SurfaceCommand) => void,
  master: SurfaceStrip | null = null,
  // Live meters, one per strip, published without re-rendering the caller.
  meters: { subscribe: (listener: () => void) => () => void; read: () => (number | null)[] } | null = null,
) {
  const owner = useRef(crypto.randomUUID());
  const meterSource = useRef(meters);
  meterSource.current = meters;
  const [focused, setFocused] = useState(() => document.hasFocus());
  const handler = useRef(onCommand);
  handler.current = onCommand;

  useEffect(() => {
    const update = () => setFocused(document.hasFocus());
    window.addEventListener("focus", update);
    window.addEventListener("blur", update);
    return () => {
      window.removeEventListener("focus", update);
      window.removeEventListener("blur", update);
    };
  }, []);

  useEffect(() => {
    const id = owner.current;
    let disposed = false;
    let unlisten: (() => void) | undefined;
    void listen<SurfaceCommand & { owner: string }>("surface-command", ({ payload }) => {
      if (payload.owner === id) handler.current(payload);
    }).then((stop) => {
      if (disposed) stop();
      else unlisten = stop;
    }, (error: unknown) => console.error("Could not listen for surface commands:", error));
    return () => {
      disposed = true;
      unlisten?.();
      void invoke("surface_publish", { owner: id, context: null, focused: false })
        .catch((error: unknown) => console.error("Could not release control surface:", error));
    };
  }, []);

  useEffect(() => {
    let sent = "";
    const publish = (onlyIfChanged: boolean) => {
      const levels = meterSource.current?.read();
      const key = levels?.map((db) => (db === null ? "" : Math.round(db))).join() ?? "";
      if (onlyIfChanged && key === sent) return;
      sent = key;
      const context = strips ? {
        strips: levels ? strips.map((strip, index) => ({ ...strip, meter_db: levels[index] ?? null })) : strips,
        master,
      } : null;
      void invoke("surface_publish", { owner: owner.current, context, focused })
        .catch((error: unknown) => console.error("Could not publish control surface context:", error));
    };
    publish(false);
    return strips ? meterSource.current?.subscribe(() => publish(true)) : undefined;
  }, [focused, strips, master]);
}
