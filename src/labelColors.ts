export interface LabelColorPreset {
  id: string;
  background: string;
  color: string;
}

export const LABEL_COLORS: readonly LabelColorPreset[] = [
  { id: "crimson", background: "#8b1e2d", color: "#ffe8eb" },
  { id: "rose", background: "#c2185b", color: "#ffe6f0" },
  { id: "salmon", background: "#f29b88", color: "#2d120c" },
  { id: "terracotta", background: "#b5472a", color: "#fff0eb" },
  { id: "amber", background: "#e0a12b", color: "#231703" },
  { id: "yellow", background: "#ecd64d", color: "#242004" },
  { id: "lime", background: "#a9d14b", color: "#192405" },
  { id: "olive", background: "#5a6b2c", color: "#f1f7dc" },
  { id: "emerald", background: "#1e7a4d", color: "#e3fcef" },
  { id: "mint", background: "#7fd4b0", color: "#0b281d" },
  { id: "teal", background: "#166f78", color: "#e0faff" },
  { id: "cyan", background: "#67c3dc", color: "#06232c" },
  { id: "cobalt", background: "#2155a4", color: "#e6f0ff" },
  { id: "navy", background: "#1e3159", color: "#e2ebff" },
  { id: "periwinkle", background: "#92a7f0", color: "#111834" },
  { id: "indigo", background: "#4b358a", color: "#f0ebff" },
  { id: "purple", background: "#7b2e9b", color: "#fae8ff" },
  { id: "lavender", background: "#c8a8ea", color: "#231136" },
  { id: "charcoal", background: "#48545c", color: "#eef3f6" },
  { id: "sand", background: "#d9ccb6", color: "#241e15" },
] as const;

const LABEL_COLOR_MAP = new Map(LABEL_COLORS.map((preset) => [preset.id, preset]));

export function resolveLabelColor(id: string | null | undefined): LabelColorPreset | null {
  if (!id) return null;
  return LABEL_COLOR_MAP.get(id) ?? null;
}
