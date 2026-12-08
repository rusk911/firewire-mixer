import type { WorkspaceProps } from "../../types";
import { ProjectMixWorkspace } from "./ProjectMixWorkspace";

export function BebobWorkspace({ device, node }: WorkspaceProps) {
  if (device.vendor_id === 0x000d6c && device.model_id === 0x010091) {
    return <ProjectMixWorkspace device={device} node={node} />;
  }

  return (
    <main className="launch-state">
      <span className="eyebrow">BeBoB · {node}</span>
      <h1>{device.name}</h1>
      <p>The BeBoB workspace is registered and ready for its family-specific controls.</p>
    </main>
  );
}