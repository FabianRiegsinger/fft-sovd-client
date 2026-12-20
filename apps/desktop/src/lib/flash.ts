// Types and progress events of the flashing flow. Mirrors
// crates/sovd-client/src/flash.rs. The commands are in api.ts.

import { listen, type UnlistenFn } from "@tauri-apps/api/event";

export type EntityKind = "component" | "app" | "area" | "function";
export interface EntityRef {
  kind: EntityKind;
  id: string;
  sub?: string[];
}

export type FlashMode = "stepwise" | "automated";

export interface FlashPlan {
  package: string;
  uploadTo: EntityRef;
  category?: string;
  updateId?: string | null;
  updateName?: string | null;
  targetEntity: string;
  updatesEntity?: EntityRef | null;
  mode?: FlashMode;
  pollIntervalMs?: number;
  phaseTimeoutSecs?: number | null;
  lostContactSecs?: number;
  cleanup?: boolean;
  validateHex?: boolean;
  fileSignature?: string | null;
}

export type FlashStage =
  | "hashing"
  | "uploading"
  | "registering"
  | "preparing"
  | "executing"
  | "completed"
  | "failed"
  | "cancelled";

export interface EntityProgress {
  entity: string;
  status: "pending" | "inProgress" | "failed" | "completed" | string;
  progress?: number | null;
  error?: unknown;
}

export interface FlashEvent {
  stage: FlashStage;
  overallPercent: number;
  stagePercent: number | null;
  message: string | null;
  bytesSent: number | null;
  bytesTotal: number | null;
  entities: EntityProgress[];
  updateId: string | null;
  /** Milliseconds since the flow started. */
  elapsedMs?: number;
  /** Verbose log line (requests, hashes, timings). Such events only add to the log. */
  detail?: string | null;
}

export const FLASH_PROGRESS_EVENT = "sovd://updates/progress";

export function onFlashProgress(cb: (e: FlashEvent) => void): Promise<UnlistenFn> {
  return listen<FlashEvent>(FLASH_PROGRESS_EVENT, (e) => cb(e.payload));
}

/** Opens the native file picker for a package. Needs tauri-plugin-dialog. */
export async function pickPackage(): Promise<string | null> {
  const { open } = await import("@tauri-apps/plugin-dialog");
  const picked = await open({
    multiple: false,
    directory: false,
    title: "Choose an update package",
  });
  return typeof picked === "string" ? picked : null;
}

export function isFinal(stage: FlashStage): boolean {
  return stage === "completed" || stage === "failed" || stage === "cancelled";
}

export function formatBytes(n: number): string {
  if (n < 1024) return `${n} B`;
  const units = ["KB", "MB", "GB"];
  let v = n / 1024;
  let i = 0;
  while (v >= 1024 && i < units.length - 1) {
    v /= 1024;
    i++;
  }
  return `${v.toFixed(v < 10 ? 1 : 0)} ${units[i]}`;
}

/**
 * Why a flash the server completed still did not take, judged by the
 * software version read before and after (same rule as the CLI and batch).
 * `null` when it is fine.
 */
export function versionProblem(
  target: string,
  before: string | null | undefined,
  after: string | null | undefined,
  expect: string | undefined,
  requireChange: boolean,
): string | null {
  if (expect && after !== expect) return `${target} reports ${after ?? "no version"}, expected ${expect}`;
  if (requireChange && (after ?? null) === (before ?? null)) return `${target} still reports ${after ?? "no version"}`;
  return null;
}
