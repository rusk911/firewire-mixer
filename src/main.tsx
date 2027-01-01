import React from "react";
import ReactDOM from "react-dom/client";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { useEffect, useState } from "react";
import App from "./App";
import SettingsWindow from "./components/SettingsWindow";
import "./styles.css";

type FontSize = "small" | "medium" | "large";
type SettingsChanged = { font_size: FontSize };
type ThemeChanged = { css: string };

function applyFontSize(size: FontSize) {
  const scale = { small: 1, medium: 1.25, large: 1.5 }[size];
  document.documentElement.style.setProperty("--font-scale", String(scale));
}

function applyTheme(css: string) {
  let style = document.getElementById("firemix-theme") as HTMLStyleElement | null;
  if (!style) {
    style = document.createElement("style");
    style.id = "firemix-theme";
    document.head.append(style);
  }
  style.textContent = css;
}

function Root() {
  const [settingsError, setSettingsError] = useState("");
  const params = new URLSearchParams(window.location.search);
  const windowKind = params.get("window");

  useEffect(() => {
    let active = true;
    let receivedChange = false;
    let receivedThemeChange = false;
    let unlisten: (() => void) | undefined;
    let unlistenTheme: (() => void) | undefined;

    async function initializeAppearance() {
      try {
        const stopListening = await listen<SettingsChanged>("app-settings-changed", ({ payload }) => {
          receivedChange = true;
          applyFontSize(payload.font_size);
        });
        if (!active) {
          stopListening();
          return;
        }
        unlisten = stopListening;
        const stopThemeListening = await listen<ThemeChanged>("app-theme-changed", ({ payload }) => {
          receivedThemeChange = true;
          applyTheme(payload.css);
        });
        if (!active) {
          stopThemeListening();
          return;
        }
        unlistenTheme = stopThemeListening;
        const settings = await invoke<SettingsChanged>("get_app_settings");
        if (active && !receivedChange) applyFontSize(settings.font_size);
        const theme = await invoke<ThemeChanged>("get_selected_theme");
        if (active && !receivedThemeChange) applyTheme(theme.css);
      } catch (reason) {
        if (active) setSettingsError(reason instanceof Error ? reason.message : String(reason));
      }
    }

    void initializeAppearance();
    return () => {
      active = false;
      unlisten?.();
      unlistenTheme?.();
    };
  }, [windowKind]);

  return <>
    {settingsError && <div className="settings-load-error" role="alert">Could not load application settings: {settingsError}</div>}
    {windowKind === "settings" ? <SettingsWindow />
      : <App />}
  </>;
}

ReactDOM.createRoot(document.getElementById("root")!).render(
  <React.StrictMode>
    <Root />
  </React.StrictMode>,
);