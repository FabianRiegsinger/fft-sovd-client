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
  /** Name of the update on the server; block sets put the block id here. */
  updateName?: string;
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

// ── Block sets: a folder or .tar.gz of hex files, one per flash block.
// Mirrors crates/fft-core/src/blockset.rs; `fft-sovd flash-blocks` does the same.

export interface BlockFile {
  path: string;
  /** Relative to the folder or archive. */
  name: string;
  size: number;
  /** e.g. "0x1A"; missing when the name has no recognizable block id. */
  block?: string;
  detection?: "prefixed" | "hexPart" | "pattern";
  target?: string;
  /** Why this file stops the run. */
  problem?: string;
  /** Set when the file was checked as Intel HEX. */
  hex?: HexSummary;
}

export interface HexSummary {
  start: number;
  /** One past the last address. */
  end: number;
  dataBytes: number;
  records: number;
}

export interface BlockSet {
  source: string;
  archive: boolean;
  /** Recognized files first, in block order (= plan step order), then the rest. */
  files: BlockFile[];
  ignored: string[];
  missing: string[];
  /** Everything that stops the run; empty = ready. */
  problems: string[];
}

export interface OpenedBlocks {
  set: BlockSet;
  plan: BatchPlan;
}

export const blocksApi = {
  /** Maps a folder or .tar.gz / .tgz / .tar of hex files to blocks for `target`. */
  open: (path: string, target: string, pattern?: string) =>
    invoke<OpenedBlocks>("blocks_open", { path, target, pattern: pattern ?? null }),
  /** "dir", "file" or "missing". */
  pathKind: (path: string) => invoke<"dir" | "file" | "missing">("path_kind", { path }),
};

export function isArchive(path: string): boolean {
  return /\.(tar\.gz|tgz|tar)$/i.test(path);
}

export function emptyPlan(): BatchPlan {
  return { continueOnError: false, defaults: {}, steps: [] };
}

export function fileName(path: string): string {
  return path.split(/[\\/]/).pop() ?? path;
}

/** `0x08000000–0x0800FFFF`: the addresses an Intel HEX file writes. */
export function hexSpan(h: HexSummary): string {
  const f = (n: number) => "0x" + n.toString(16).toUpperCase().padStart(8, "0");
  return `${f(h.start)}–${f(Math.max(h.start, h.end - 1))}`;
}
