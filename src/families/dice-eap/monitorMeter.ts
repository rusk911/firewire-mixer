export interface MonitorMeterChannel {
  level: number;
  enabled: boolean;
  muted: boolean;
  dim: boolean;
  group_mute: boolean;
}

export function monitorMeterDb(
  peakDb: number | null,
  channel: MonitorMeterChannel,
  hardwareMute: boolean,
): number | null {
  if (peakDb === null) return null;
  if (!channel.enabled) return peakDb;
  if (channel.muted || (hardwareMute && channel.group_mute)) return null;

  const level = channel.dim ? Math.round(channel.level * 0.8) : channel.level;
  if (level <= 0) return null;
  return peakDb + 20 * Math.log10(level / 127);
}

export function monitorMeterPercent(db: number | null): number {
  return db === null ? 0 : Math.max(0, Math.min(100, (db + 60) / 60 * 100));
}
