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
 * Publishes the strips of the visible workspace to the control surface while this window has focus
 * and routes surface commands for those strips back to `onCommand`.
 */
export function useControlSurface(
  strips: SurfaceStrip[] | null,
  onCommand: (command: SurfaceCommand) => void,
  master: SurfaceStrip | null = null,
) {
  const owner = useRef(crypto.randomUUID());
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
    const unlisten = listen<SurfaceCommand & { owner: string }>("surface-command", ({ payload }) => {
      if (payload.owner === id) handler.current(payload);
    });
    return () => {
      void unlisten.then((stop) => stop());
      void invoke("surface_publish", { owner: id, context: null }).catch(() => undefined);
    };
  }, []);

  useEffect(() => {
    const context = focused && strips ? { strips, master } : null;
    void invoke("surface_publish", { owner: owner.current, context }).catch(() => undefined);
  }, [focused, strips, master]);
}
