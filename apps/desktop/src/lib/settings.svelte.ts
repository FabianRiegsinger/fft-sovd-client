// App settings (Cmd+, / Ctrl+,). Stored by the Rust side in settings.json,
// the same file `fft-sovd config` reads and writes.
import { invoke } from "@tauri-apps/api/core";
import type { EntityKind, EntityRef, FlashMode } from "./flash";

export type Theme = "system" | "light" | "dark";

export interface Settings {
  connection: {
    url: string;
    autoConnect: boolean;
    rememberLastUrl: boolean;
    timeoutSecs: number;
    /** A token, or a reference (`keyring:...`) to one in the system keyring. */
    token: string | null;
    /** Move tokens into the macOS Keychain / Linux keyring when saving. */
    keyring: boolean;
    caCert: string;
    clientCert: string;
    clientKey: string;
    customCaOnly: boolean;
  };
  flash: {
    uploadTo: string;
    category: string;
    updatesOn: string;
    mode: FlashMode;
    pollMs: number;
    phaseTimeoutSecs: number;
    lostContactSecs: number;
    cleanup: boolean;
    validateHex: boolean;
    requireVersionChange: boolean;
    confirm: boolean;
    checkVersion: boolean;
    /** Block sets: regex whose `block` group (or first group) is the hex block id; "" = built-in. */
    blockPattern: string;
    /** Block sets: file extensions holding a block, e.g. ["hex"]. */
    blockExtensions: string[];
    /** Block sets: block ids that must all be there; [] = no check. */
    expectedBlocks: string[];
    /** Block sets: where each block goes; {target} and {block} are filled in. */
    blockTarget: string;
  };
  logging: { enabled: boolean; path: string; details: boolean; cli: boolean };
  appearance: { theme: Theme; showDetails: boolean; autoReadValues: boolean };
  /** Saved servers (`fft-sovd servers`). Missing fields use the settings above. */
  servers: ServerProfile[];
}

export interface ServerProfile {
  name: string;
  url: string;
  token?: string | null;
  uploadTo?: string | null;
  /** "" = vehicle level */
  updatesOn?: string | null;
  caCert?: string | null;
  clientCert?: string | null;
  clientKey?: string | null;
}

/** What people call the system's secret store here. */
export const storeName = navigator.platform.startsWith("Mac")
  ? "macOS Keychain"
  : navigator.platform.startsWith("Win")
    ? "Windows Credential Manager"
    : "system keyring";

/** The saved server the app is connected through, if any. */
export const active = $state<{ server: ServerProfile | null }>({ server: null });

/** Flash targets as they apply now: the active server's, else the settings'. */
export function flashTargets(): { uploadTo: string; updatesOn: string } {
  const f = prefs.value?.flash;
  const s = active.server;
  return {
    uploadTo: s?.uploadTo?.trim() || f?.uploadTo || "apps/update-example",
    updatesOn: s?.updatesOn ?? f?.updatesOn ?? "",
  };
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

/** Saves; returns warnings for tokens that stayed in plain text. */
export async function saveSettings(s: Settings): Promise<string[]> {
  const saved = await invoke<{ settings: Settings; warnings: string[] }>("save_settings", { settings: s });
  prefs.value = saved.settings;
  applyTheme(saved.settings.appearance.theme);
  return saved.warnings;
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
  const [kind, id, ...rest] = text.split("/").filter((p) => p && p !== "subcomponents" && p !== "subareas");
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
