// Typed wrappers around Tauri commands. Every backend call goes through here.
import { invoke } from "@tauri-apps/api/core";
import type { FlashPlan } from "./flash";

export type CommandError =
  | { kind: "not_connected"; message?: undefined }
  | { kind: "sovd"; message: string };

export interface ConnectionInfo {
  base_url: string;
  version_info: unknown;
}

export interface Component {
  id: string;
  name: string;
}

export function errorText(e: unknown): string {
  if (typeof e === "object" && e !== null && "kind" in e) {
    const err = e as CommandError;
    return err.kind === "not_connected" ? "Not connected to a SOVD server." : err.message;
  }
  return String(e);
}

export const api = {
  connect: (baseUrl: string) => invoke<ConnectionInfo>("connect", { baseUrl }),
  disconnect: () => invoke<void>("disconnect"),
  connectionStatus: () => invoke<boolean>("connection_status"),
  listComponents: () => invoke<Component[]>("list_components"),
  /** Starts flashing in the background; progress arrives as events (see flash.ts). */
  flashStart: (plan: FlashPlan) => invoke<void>("flash_start", { plan }),
  /** Stops following the running flash. The server may still finish it. */
  flashCancel: () => invoke<void>("flash_cancel"),
  /** The component's installed software version (`sw.version`), or null if it has none. */
  softwareVersion: (component: string) =>
    invoke<string | null>("component_software_version", { component }),
};
