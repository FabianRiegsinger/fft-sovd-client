// Typed wrappers around Tauri commands. Every backend call goes through here.
import { invoke } from "@tauri-apps/api/core";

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
};
