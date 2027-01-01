import { LogicalSize } from "@tauri-apps/api/dpi";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { currentMonitor, getCurrentWindow } from "@tauri-apps/api/window";
import { useEffect, useMemo, useRef, useState } from "react";
import { DiceHeader } from "./DiceHeader";
import { MixerTab } from "./tabs/MixerTab";
import { MatrixTab } from "./tabs/MatrixTab";
import { MonitorTab } from "./tabs/MonitorTab";
import { ReverbTab } from "./tabs/ReverbTab";
import { RouterTab } from "./tabs/RouterTab";
import { SettingsTab } from "./tabs/SettingsTab";
import type { MatrixState, MeterUpdate, PresetCatalog, WorkspaceProps } from "../../types";
import { matrixStore, useMatrixStore, useRouterState } from "./matrixStore";
import { mixerHasRouting } from "./mixerMath";
import { useRemoteBuses } from "./remoteBuses";

type Tab = "Mixer" | "Monitor" | "Matrix" | "Router" | "Reverb" | "Settings";
type WindowPreferences = { width: number; height: number; tab: Tab };

function isTab(value: unknown): value is Tab {
  return value === "Mixer" || value === "Monitor" || value === "Matrix" || value === "Router" || value === "Reverb" || value === "Settings";
}

export function DiceWorkspace({
  device,
  node,
  globalState,
  globalStateError,
  onNicknameChange,
  onClockSourceChange,
  onSampleRateChange,
}: WorkspaceProps) {
  const { mixer, mixerLoaded } = useMatrixStore();
  const routerState = useRouterState();
  const [activeTab, setActiveTab] = useState<Tab>("Mixer");
  const [error, setError] = useState("");
  const [settingsError, setSettingsError] = useState("");
  const [devicePreferencesError, setDevicePreferencesError] = useState("");
  const [websocketsEnabled, setWebsocketsEnabled] = useState(false);
  const [hideUnused, setHideUnused] = useState(false);
  const [hideUnusedLoaded, setHideUnusedLoaded] = useState(false);
  const [hideUnusedSaving, setHideUnusedSaving] = useState(false);
  const [loadedPreset, setLoadedPreset] = useState<string | null>(null);
  const [presetCatalog, setPresetCatalog] = useState<PresetCatalog | null>(null);
  const [presetLoading, setPresetLoading] = useState(false);
  const [presetSaving, setPresetSaving] = useState(false);
  const [presetError, setPresetError] = useState("");
  const loadedPresetForCurrentRate = globalState?.sample_rate != null
    && presetCatalog?.sample_rate === globalState.sample_rate
    ? loadedPreset
    : null;
  const remoteEnabled = useRemoteBuses(device, setError, hideUnusedLoaded ? hideUnused : null);
  const [meterError, setMeterError] = useState("");
  const [meterListenerNode, setMeterListenerNode] = useState<string | null>(null);
  const [meterGeneration, setMeterGeneration] = useState(0);
  const meterCommands = useRef<Promise<void>>(Promise.resolve());
  const windowPreferencesInitialized = useRef<string | null>(null);
  const activeTabRef = useRef(activeTab);
  activeTabRef.current = activeTab;
  const router = routerState?.node === node ? routerState : null;
  const mixerConnected = router ? mixerHasRouting(router) : null;
  const saffirePro40 = device.vendor_id === 0x00130e
    && device.model_id !== null
    && [0x000005, 0x000007, 0x0000de].includes(device.model_id);
  const metersActive = remoteEnabled || activeTab === "Mixer" || activeTab === "Monitor" || activeTab === "Matrix" || activeTab === "Router";
  const tabs = useMemo<Tab[]>(
    () => [
      ...(mixerConnected === false ? [] : ["Mixer" as const]),
      ...(device.monitor_available ? ["Monitor" as const] : []),
      ...(mixerConnected === false ? [] : ["Matrix" as const]),
      "Router",
      ...(device.reverb_available ? ["Reverb" as const] : []),
      "Settings",
    ],
    [device.monitor_available, device.reverb_available, mixerConnected],
  );
  const tabsRef = useRef(tabs);
  tabsRef.current = tabs;
  const channelWidths = mixer?.buses[0]?.channels.reduce((width, channel, index, channels) => {
    if (index > 0 && channels[index - 1].stereo) return width;
    return width + (channel.stereo && channels[index + 1] ? 110 : 82);
  }, 0) ?? 0;
  const initialWidth = Math.max(744, channelWidths + 140);
  const initialWidthRef = useRef(initialWidth);
  initialWidthRef.current = initialWidth;

  useEffect(() => {
    let disposed = false;
    invoke<{ hide_unused: boolean; loaded_preset: string | null }>("get_device_preferences", { node }).then(
      (preferences) => {
        if (!disposed) {
          setHideUnused(preferences.hide_unused);
          setLoadedPreset(preferences.loaded_preset);
          setHideUnusedLoaded(true);
          setDevicePreferencesError("");
        }
      },
      (reason: unknown) => {
        if (!disposed) setDevicePreferencesError(reason instanceof Error ? reason.message : String(reason));
      },
    );
    return () => { disposed = true; };
  }, [node]);

  useEffect(() => {
    let disposed = false;
    setPresetLoading(true);
    invoke<PresetCatalog>("get_device_preset_catalog", { node }).then(
      (catalog) => {
        if (disposed) return;
        setPresetCatalog(catalog);
        setLoadedPreset(catalog.loaded_preset);
        setPresetError("");
      },
      (reason: unknown) => {
        if (!disposed) setPresetError(reason instanceof Error ? reason.message : String(reason));
      },
    ).finally(() => {
      if (!disposed) setPresetLoading(false);
    });
    return () => { disposed = true; };
  }, [node, globalState?.sample_rate]);

  useEffect(() => {
    let disposed = false;
    let refreshing = false;
    async function refreshSettings() {
      if (refreshing) return;
      refreshing = true;
      try {
        const settings = await invoke<{ websockets_enabled: boolean }>("get_app_settings");
        if (!disposed) {
          setWebsocketsEnabled(settings.websockets_enabled);
          setSettingsError("");
        }
      } catch (reason) {
        if (!disposed) setSettingsError(reason instanceof Error ? reason.message : String(reason));
      } finally {
        refreshing = false;
      }
    }
    void refreshSettings();
    const timer = window.setInterval(() => void refreshSettings(), 3000);
    return () => {
      disposed = true;
      window.clearInterval(timer);
    };
  }, []);

  useEffect(() => {
    if (!tabs.includes(activeTab)) setActiveTab("Settings");
  }, [activeTab, tabs]);

  useEffect(() => {
    if (!mixerLoaded || windowPreferencesInitialized.current === node) return;

    let disposed = false;
    let unlisten: (() => void)[] = [];
    let saveTimer: ReturnType<typeof setTimeout> | undefined;
    let currentPreferences: WindowPreferences | undefined;
    let persistPreferences: ((next: WindowPreferences) => void) | undefined;
    const key = `firemix.window-state:${encodeURIComponent(node)}`;

    async function initializeWindow() {
      try {
        const window = getCurrentWindow();
        const monitor = await currentMonitor();
        if (disposed) return;
        const scaleFactor = await window.scaleFactor();
        const currentSize = await window.innerSize();
        const saved = localStorage.getItem(key);
        let preferences: WindowPreferences | null = null;
        if (saved) {
          const parsed: unknown = JSON.parse(saved);
          if (parsed && typeof parsed === "object") {
            const value = parsed as Partial<WindowPreferences>;
            if (Number.isFinite(value.width) && Number.isFinite(value.height)
              && Number(value.width) > 0 && Number(value.height) > 0 && isTab(value.tab)) {
              preferences = { width: Number(value.width), height: Number(value.height), tab: value.tab };
            }
          }
        }
        if (preferences && tabsRef.current.includes(preferences.tab)) {
          setActiveTab(preferences.tab);
        } else if (preferences) {
          preferences.tab = "Mixer";
          localStorage.setItem(key, JSON.stringify(preferences));
        }

        const maxWidth = monitor ? Math.floor(monitor.workArea.size.width / monitor.scaleFactor) : Math.floor(currentSize.width / scaleFactor);
        const maxHeight = monitor ? Math.floor(monitor.workArea.size.height / monitor.scaleFactor) : Math.floor(currentSize.height / scaleFactor);
        const width = Math.min(maxWidth, preferences?.width ?? initialWidthRef.current);
        const height = Math.min(maxHeight, preferences?.height ?? 700);
        await window.setSize(new LogicalSize(width, height));
        if (disposed) return;
        windowPreferencesInitialized.current = node;

        const initialTab = preferences && tabsRef.current.includes(preferences.tab) ? preferences.tab : "Mixer";
        const preferencesToSave: WindowPreferences = {
          width: preferences?.width ?? width,
          height: preferences?.height ?? height,
          tab: initialTab,
        };
        currentPreferences = preferencesToSave;
        const savePreferences = (next: WindowPreferences) => {
          try {
            localStorage.setItem(key, JSON.stringify(next));
          } catch (reason) {
            setError(`Could not save window size and tab: ${reason instanceof Error ? reason.message : String(reason)}`);
          }
        };
        persistPreferences = savePreferences;
        savePreferences(preferencesToSave);
        const scheduleSave = () => {
          if (saveTimer) clearTimeout(saveTimer);
          saveTimer = setTimeout(() => savePreferences(preferencesToSave), 300);
        };

        const stopResize = await window.onResized(({ payload }) => {
          preferencesToSave.width = payload.width / scaleFactor;
          preferencesToSave.height = payload.height / scaleFactor;
          preferencesToSave.tab = activeTabRef.current;
          scheduleSave();
        });
        if (disposed) stopResize();
        else unlisten.push(stopResize);
      } catch (reason) {
        if (!disposed) setError(`Could not restore window size and tab: ${reason instanceof Error ? reason.message : String(reason)}`);
      }
    }

    void initializeWindow();
    return () => {
      disposed = true;
      if (saveTimer) clearTimeout(saveTimer);
      if (currentPreferences) {
        currentPreferences.tab = activeTabRef.current;
        persistPreferences?.(currentPreferences);
      }
      unlisten.forEach((stop) => stop());
    };
  }, [mixerLoaded, node]);

  useEffect(() => {
    if (windowPreferencesInitialized.current !== node) return;
    const key = `firemix.window-state:${encodeURIComponent(node)}`;
    try {
      const stored = localStorage.getItem(key);
      if (!stored) return;
      const preferences: unknown = JSON.parse(stored);
      if (!preferences || typeof preferences !== "object") return;
      const value = preferences as Partial<WindowPreferences>;
      if (Number.isFinite(value.width) && Number.isFinite(value.height)
        && Number(value.width) > 0 && Number(value.height) > 0) {
        localStorage.setItem(key, JSON.stringify({ width: value.width, height: value.height, tab: activeTab }));
      }
    } catch (reason) {
      setError(`Could not save the selected tab: ${reason instanceof Error ? reason.message : String(reason)}`);
    }
  }, [activeTab, node]);

  useEffect(() => {
    let disposed = false;
    let unlisten: (() => void) | undefined;
    void listen<MeterUpdate>("meter-update", ({ payload }) => {
      if (payload.node !== node) return;
      setMeterError(payload.error ?? "");
      matrixStore.setMeters(node, payload.input_peaks_db, payload.destination_peaks, payload.error !== null);
    }).then((stopListening) => {
      if (disposed) stopListening();
      else {
        unlisten = stopListening;
        setMeterListenerNode(node);
      }
    }).catch((reason: unknown) => {
      if (!disposed) {
        setMeterError(reason instanceof Error ? reason.message : String(reason));
      }
    });
    return () => {
      disposed = true;
      unlisten?.();
    };
  }, [node]);

  useEffect(() => {
    let disposed = false;
    void invoke<MatrixState>("get_matrix_state", { node })
      .then((state) => {
        if (disposed) return;
        matrixStore.setMatrix(state);
        void matrixStore.loadMixer(node);
      })
      .catch((reason: unknown) => {
        if (!disposed) setError(reason instanceof Error ? reason.message : String(reason));
      });
    return () => { disposed = true; };
  }, [node]);

  useEffect(() => {
    if (!metersActive || meterListenerNode !== node) return;
    meterCommands.current = meterCommands.current.then(() => invoke<void>("start_meter_polling", { node }))
      .catch((reason: unknown) => {
        setError(reason instanceof Error ? reason.message : String(reason));
      });
    return () => {
      meterCommands.current = meterCommands.current.then(() => invoke<void>("stop_meter_polling", { node }))
        .catch((reason: unknown) => {
          setError(reason instanceof Error ? reason.message : String(reason));
        });
    };
  }, [metersActive, meterListenerNode, node, meterGeneration]);

  async function safelyUpdate<T>(operation: ((value: T) => Promise<unknown>) | undefined, value: T) {
    if (!operation || value === undefined) return;
    try {
      await operation(value);
      matrixStore.persist();
      setError("");
    } catch (reason) {
      setError(reason instanceof Error ? reason.message : String(reason));
    }
  }

  async function updateHideUnused(enabled: boolean) {
    if (!mixer || !hideUnusedLoaded || hideUnusedSaving) return;
    setHideUnusedSaving(true);
    try {
      const preferences = await invoke<{ hide_unused: boolean }>("set_device_hide_unused", {
        node,
        mixerState: mixer,
        hideUnused: enabled,
      });
      setHideUnused(preferences.hide_unused);
      setDevicePreferencesError("");
    } catch (reason) {
      setDevicePreferencesError(reason instanceof Error ? reason.message : String(reason));
    } finally {
      setHideUnusedSaving(false);
    }
  }

  async function refreshPresetCatalog() {
    const catalog = await invoke<PresetCatalog>("get_device_preset_catalog", { node });
    setPresetCatalog(catalog);
    setLoadedPreset(catalog.loaded_preset);
    setPresetError("");
  }

  async function savePreset(name: string, overwrite: boolean) {
    if (!mixer || presetSaving) return;
    setPresetSaving(true);
    setPresetError("");
    try {
      await matrixStore.flush();
      await invoke<string>("save_device_preset", {
        node,
        mixerState: matrixStore.getSnapshot().mixer ?? mixer,
        name,
        overwrite,
      });
      await refreshPresetCatalog();
    } catch (reason) {
      setPresetError(reason instanceof Error ? reason.message : String(reason));
    } finally {
      setPresetSaving(false);
    }
  }

  async function loadPreset(name: string, builtin: boolean) {
    if (!mixer || presetLoading) return;
    setPresetLoading(true);
    setPresetError("");
    try {
      await matrixStore.flush();
      const loaded = await invoke<{
        sample_rate: number | null;
        loaded_preset: string | null;
        hide_unused: boolean;
        mixer: NonNullable<typeof mixer>;
        revision: number;
        matrix: MatrixState;
      }>("load_device_preset", {
        node,
        mixerState: matrixStore.getSnapshot().mixer ?? mixer,
        name,
        builtin,
      });
      matrixStore.replaceFromPreset(loaded.matrix, loaded.mixer, loaded.revision);
      setHideUnused(loaded.hide_unused);
      setLoadedPreset(loaded.loaded_preset);
      matrixStore.setRouterState(await invoke("get_router_state", { node }));
      await refreshPresetCatalog();
    } catch (reason) {
      setPresetError(reason instanceof Error ? reason.message : String(reason));
    } finally {
      // Restoring a preset invalidates the matrix cache and stops its poller, even on failure.
      setMeterGeneration((generation) => generation + 1);
      setPresetLoading(false);
    }
  }

  async function quickSaveLoadedPreset() {
    if (!loadedPresetForCurrentRate) return;
    await savePreset(loadedPresetForCurrentRate, true);
  }

  useEffect(() => {
    function handleShortcut(event: KeyboardEvent) {
      if (!(event.ctrlKey || event.metaKey) || event.key.toLowerCase() !== "s" || !loadedPresetForCurrentRate) return;
      const target = event.target;
      if (target instanceof HTMLElement && (target.isContentEditable || ["INPUT", "TEXTAREA", "SELECT"].includes(target.tagName))) return;
      event.preventDefault();
      void quickSaveLoadedPreset();
    }
    window.addEventListener("keydown", handleShortcut);
    return () => window.removeEventListener("keydown", handleShortcut);
  }, [loadedPresetForCurrentRate, presetSaving, mixer]);

  if (!globalState) {
    return <main className="launch-state">Reading DICE Global Section…</main>;
  }

  return (
    <div className="dice-workspace">
      <DiceHeader
        device={device}
        state={globalState}
        statusUnavailable={!!globalStateError}
        onNicknameSave={(name) => safelyUpdate(onNicknameChange, name)}
        onClockSourceSelect={(source) => safelyUpdate(onClockSourceChange, source)}
        onSampleRateSelect={(rate) => safelyUpdate(onSampleRateChange, rate)}
      />
      <nav className="workspace-tabs" aria-label="Device workspace">
        {tabs.map((tab) => (
          <button
            aria-current={activeTab === tab ? "page" : undefined}
            className={activeTab === tab ? "workspace-tab is-active" : "workspace-tab"}
            key={tab}
            onClick={() => setActiveTab(tab)}
            type="button"
          >
            {tab}
          </button>
        ))}
        {loadedPresetForCurrentRate && (
          <div className="workspace-tabs-actions">
            <span title={loadedPresetForCurrentRate}>Preset: {loadedPresetForCurrentRate}</span>
            <button type="button" title="Save preset (Ctrl+S)"
              disabled={presetSaving || presetLoading} onClick={() => void quickSaveLoadedPreset()}>
              Save
            </button>
          </div>
        )}
      </nav>
      <main className="workspace-content">
        {globalStateError && <div className="workspace-error" role="alert">Device status refresh: {globalStateError}</div>}
        {error && <div className="workspace-error" role="alert">{error}</div>}
        {settingsError && <div className="workspace-error" role="alert">Application settings: {settingsError}</div>}
        {devicePreferencesError && <div className="workspace-error" role="alert">Device preferences: {devicePreferencesError}</div>}
        {!error && metersActive && meterError && (
          <div className="workspace-error" role="alert">Meter polling: {meterError}</div>
        )}
        {activeTab === "Mixer" && (
          <div className="workspace-pane">
            <MixerTab active device={device} node={node} hideUnused={hideUnused} />
          </div>
        )}
        {device.monitor_available && (
          <div className="workspace-pane" hidden={activeTab !== "Monitor"}>
            <MonitorTab key={node} active={activeTab === "Monitor"} node={node} saffirePro40={saffirePro40} />
          </div>
        )}
        {activeTab === "Matrix" && (
          <div className="workspace-pane">
            <MatrixTab device={device} node={node} />
          </div>
        )}
        {activeTab === "Router" && (
          <div className="workspace-pane">
            <RouterTab active device={device} node={node} />
          </div>
        )}
        {activeTab === "Reverb" && device.reverb_available && (
          <div className="workspace-pane">
            <ReverbTab key={node} node={node} guid={device.guid} />
          </div>
        )}
        {activeTab === "Settings" && (
          <div className="workspace-pane">
            <SettingsTab device={device} node={node} remoteEnabled={remoteEnabled}
              websocketsEnabled={websocketsEnabled && mixerConnected !== false}
              hideUnused={hideUnused} hideUnusedDisabled={!hideUnusedLoaded || hideUnusedSaving}
              onHideUnusedChange={(enabled) => void updateHideUnused(enabled)}
              presetCatalog={presetCatalog} presetLoading={presetLoading} presetSaving={presetSaving}
              presetError={presetError} onLoadPreset={(name, builtin) => void loadPreset(name, builtin)}
              onSavePreset={savePreset} />
          </div>
        )}
      </main>
    </div>
  );
}