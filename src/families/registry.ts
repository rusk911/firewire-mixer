import type { ComponentType } from "react";
import { BebobWorkspace } from "./bebob/BebobWorkspace";
import { DiceWorkspace } from "./dice-eap/DiceWorkspace";
import { FirefaceWorkspace } from "./fixed-mixer/MixerPreview";
import { MotuWorkspace } from "./motu/MotuWorkspace";
import type { DeviceFamily, WorkspaceProps } from "../types";

export const familyWorkspaceRegistry: Record<DeviceFamily, ComponentType<WorkspaceProps>> = {
  dice_eap: DiceWorkspace,
  bebob: BebobWorkspace,
  fireface: FirefaceWorkspace,
  motu: MotuWorkspace,
};