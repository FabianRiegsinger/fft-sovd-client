// App settings (Cmd+, / Ctrl+,). Stored by the Rust side in settings.json,
// the same file `fft-sovd config` reads and writes.
import { invoke } from "@tauri-apps/api/core";
import type { EntityKind, EntityRef } from "./flash";

export type Theme = "system" | "light" | "dark";

export interface Settings {
  connection: {
    url: string;
    autoConnect: boolean;
    rememberLastUrl: boolean;
    timeoutSecs: number;
    token: string | null;
  };
  flash: {
    uploadTo: string;
    category: string;
    updatesOn: string;
    mode: "stepwise" | "automated";
    pollMs: number;
    phaseTimeoutSecs: number;
    confirm: boolean;
    checkVersion: boolean;
  };
  logging: { enabled: boolean; path: string; details: boolean; cli: boolean };
  appearance: { theme: Theme; showDetails: boolean; autoReadValues: boolean };
}

interface SettingsInfo {
  settings: Settings;
  path: string | null;
  defaultLogFile: string | null;
}

export const prefs = $state<{
  value: Settings | null;
  path: string | null;
  defaultLogFile: string | null;
  open: boolean;
}>({ value: null, path: null, defaultLogFile: null, open: false });

export async function loadSettings(): Promise<Settings> {
  const info = await invoke<SettingsInfo>("get_settings");
  prefs.value = info.settings;
  prefs.path = info.path;
  prefs.defaultLogFile = info.defaultLogFile;
  applyTheme(info.settings.appearance.theme);
  return info.settings;
}

export async function saveSettings(s: Settings) {
  await invoke<void>("save_settings", { settings: s });
  prefs.value = structuredClone(s);
  applyTheme(s.appearance.theme);
}

export async function resetSettings(): Promise<Settings> {
  const s = await invoke<Settings>("reset_settings");
  prefs.value = s;
  applyTheme(s.appearance.theme);
  return s;
}

export function applyTheme(theme: Theme) {
  if (theme === "system") delete document.documentElement.dataset.theme;
  else document.documentElement.dataset.theme = theme;
}

/** `apps/update-example` -> { kind: "app", id: "update-example" }; null if it does not parse. */
export function parseEntity(text: string): EntityRef | null {
  const [kind, id, ...rest] = text.split("/").filter(Boolean);
  const kinds: Record<string, EntityKind> = {
    components: "component", component: "component", c: "component",
    apps: "app", app: "app", a: "app",
    areas: "area", area: "area",
    functions: "function", function: "function", f: "function",
  };
  const k = kinds[kind?.toLowerCase() ?? ""];
  if (!k || !id) return null;
  // Same form as the CLI: kind/id[/sub...].
  return rest.length ? { kind: k, id, sub: rest } : { kind: k, id };
}
