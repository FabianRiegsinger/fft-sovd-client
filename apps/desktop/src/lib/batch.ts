// Batch flashing: plan types and commands. Mirrors crates/fft-core/src/batch.rs.
// `fft-sovd batch PLAN` runs the same plans.

import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import type { FlashEvent, FlashMode } from "./flash";

export interface StepOptions {
  uploadTo?: string;
  category?: string;
  updatesOn?: string;
  mode?: FlashMode;
  pollMs?: number;
  phaseTimeoutSecs?: number;
}

export interface BatchStep extends StepOptions {
  package: string;
  target: string;
  expectVersion?: string;
}

export interface BatchPlan {
  name?: string;
  continueOnError: boolean;
  defaults: StepOptions;
  steps: BatchStep[];
}

export type StepStatus = "completed" | "failed" | "cancelled" | "skipped";

export interface StepResult {
  index: number;
  target: string;
  package: string;
  status: StepStatus;
  updateId?: string;
  before?: string;
  after?: string;
  error?: string;
  elapsedMs: number;
}

export interface BatchReport {
  steps: StepResult[];
  elapsedMs: number;
}

export type BatchEvent =
  | { kind: "stepStarted"; index: number; total: number; target: string; package: string; before?: string | null }
  | { kind: "progress"; index: number; event: FlashEvent }
  | { kind: "stepFinished"; result: StepResult }
  | { kind: "finished"; report: BatchReport };

export const BATCH_EVENT = "sovd://batch";

export function onBatchEvent(cb: (e: BatchEvent) => void): Promise<UnlistenFn> {
  return listen<BatchEvent>(BATCH_EVENT, (e) => cb(e.payload));
}

export const batchApi = {
  /** Reads a plan file; package paths come back absolute. */
  open: (path: string) => invoke<BatchPlan>("batch_open", { path }),
  /** Writes a plan file; packages next to it are stored relative. */
  save: (path: string, plan: BatchPlan) => invoke<void>("batch_save", { path, plan }),
  /** `fft-sovd batch PLAN`. Starts in the background; progress arrives as events. */
  start: (plan: BatchPlan, targets: { uploadTo: string; updatesOn: string }) =>
    invoke<void>("batch_start", { plan, targets }),
  /** Stops the run: the current step stops being followed, the rest are skipped. */
  cancel: () => invoke<void>("flash_cancel"),
};

export function emptyPlan(): BatchPlan {
  return { continueOnError: false, defaults: {}, steps: [] };
}

export function fileName(path: string): string {
  return path.split(/[\\/]/).pop() ?? path;
}
