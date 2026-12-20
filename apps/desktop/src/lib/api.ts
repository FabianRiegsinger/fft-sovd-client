// Typed wrappers around Tauri commands. Every backend call goes through here.
// Each call has a CLI twin, named in its comment.
import { invoke } from "@tauri-apps/api/core";
import type { EntityKind, EntityRef, FlashPlan } from "./flash";

export type CommandError =
  | { kind: "not_connected"; message?: undefined }
  | { kind: "sovd"; message: string };

export interface PackageInfo {
  name: string;
  size: number;
  sha256: string;
  hex?: { start: number; end: number; dataBytes: number; records: number };
  hexError?: string;
}

export interface ConnectionInfo {
  base_url: string;
  version_info: unknown;
  /** The token is sent over plain http to another machine. */
  token_in_clear: boolean;
  capabilities: Record<string, unknown> | null;
}

export interface Component {
  id: string;
  name: string;
  href?: string;
  tags?: string[];
}

export interface EntityDetails {
  id: string;
  name: string;
  variant?: Record<string, unknown>;
  [collection: string]: unknown;
}

export interface DataMeta {
  id: string;
  name: string;
  category: string;
  groups?: string[];
  tags?: string[];
}

/** One row of `fft-sovd data values`: metadata plus the value or why it failed. */
export interface DataEntry extends DataMeta {
  value?: unknown;
  error?: string;
}

/** One file in a bulk-data category (`fft-sovd bulk-data list --json`). */
export interface BulkFile {
  id: string;
  mimetype: string;
  name?: string;
  size?: number;
  creation_date?: string;
  last_modified?: string;
  hash?: string;
  hash_algorithm?: string;
  tags?: string[];
}

export interface BulkCategory {
  category: string;
  files: BulkFile[];
  error: string | null;
}

export interface DeleteBulkResult {
  deleted_ids: string[];
  errors: { id: string; error: { message: string } }[];
}

/** One difference between two snapshots (`fft-sovd diff --json`). */
export interface DiffItem {
  id: string;
  name?: string;
  change: "added" | "removed" | "changed";
  before: unknown;
  after: unknown;
}

export interface SnapshotDiff {
  entity: [string, string];
  takenAt: [string, string];
  swVersion: [string | null, string | null] | null;
  data: DiffItem[];
  faults: DiffItem[];
  offers: DiffItem[];
}

/** One activity log line (`fft-sovd log show --json`). */
export interface ActivityEntry {
  time: string;
  source: string;
  category: string;
  text: string;
}

export interface ActivityView {
  path: string | null;
  enabled: boolean;
  entries: ActivityEntry[];
}

export interface OperationSummary {
  id: string;
  name: string;
  proximity_proof_required: boolean;
  asynchronous_execution: boolean;
}

export type Started = { kind: "done"; parameters?: unknown } | { kind: "running"; id: string };

export interface ExecutionStatus {
  status: string;
  capability?: string;
  parameters?: unknown;
  error?: { path?: string; error?: { message?: string } }[];
}

/** `key=value, key2=3` or a JSON object, like `--param`/`--params` in the CLI. */
export function parseParameters(text: string): unknown {
  const t = text.trim();
  if (!t) return null;
  if (t.startsWith("{")) return JSON.parse(t);
  const out: Record<string, unknown> = {};
  for (const part of t.split(/[,\s]+/).filter(Boolean)) {
    const i = part.indexOf("=");
    if (i <= 0) throw new Error(`expected key=value, got "${part}"`);
    const v = part.slice(i + 1);
    try {
      out[part.slice(0, i)] = JSON.parse(v);
    } catch {
      out[part.slice(0, i)] = v;
    }
  }
  return out;
}

export interface DataValue {
  id: string;
  data: unknown;
  errors?: { path: string; error?: { message: string } }[];
}

export interface Fault {
  code: string;
  display_code?: string;
  fault_name: string;
  severity?: number;
  scope?: string;
  status?: Record<string, unknown>;
  symptom?: string;
}

export interface FaultDetail {
  item: Fault;
  environment_data?: unknown;
}

export interface UpdateSummary {
  id: string;
  detail: { update_name: string; size: number; updated_components?: string[] | null } | null;
  status: { phase: "prepare" | "execute"; status: string; progress?: number | null; step?: string | null } | null;
}

export function errorText(e: unknown): string {
  if (typeof e === "object" && e !== null && "kind" in e) {
    const err = e as CommandError;
    return err.kind === "not_connected" ? "Not connected to a SOVD server." : err.message;
  }
  return String(e);
}

export const component = (id: string): EntityRef => ({ kind: "component", id });

/** Entity from a SOVD href, e.g. `.../v1/apps/engine_control` -> app engine_control. */
export function refFromHref(href: string | undefined | null): EntityRef | null {
  const m = /\/(components|apps|areas|functions)\/([^/?#]+)\/?$/.exec(href ?? "");
  if (!m) return null;
  const kind = ({ components: "component", apps: "app", areas: "area", functions: "function" } as const)[
    m[1] as "components" | "apps" | "areas" | "functions"
  ];
  return { kind, id: decodeURIComponent(m[2]) };
}

export const api = {
  /** `fft-sovd info`. `url` is the server root or the versioned base URI. */
  /** `fft-sovd info [--server NAME]`: with a saved server's name, its token is used. */
  connect: (baseUrl: string, server: string | null = null) =>
    invoke<ConnectionInfo>("connect", { baseUrl, server }),
  disconnect: () => invoke<void>("disconnect"),
  connectionStatus: () => invoke<boolean>("connection_status"),
  /** `fft-sovd list components` */
  listComponents: () => invoke<Component[]>("list_components"),
  /** `fft-sovd list components|apps|areas` */
  listEntities: (kind: EntityKind) => invoke<Component[]>("list_entities", { kind }),
  /** `fft-sovd children ENTITY subcomponents|hosts|contains` */
  listChildren: (entity: EntityRef, relation: "subcomponents" | "hosts" | "contains") =>
    invoke<Component[]>("list_children", { entity, relation }),
  /** `fft-sovd entity ENTITY` */
  entityDetails: (entity: EntityRef) => invoke<EntityDetails>("entity_details", { entity }),
  /** `fft-sovd data list ENTITY` */
  listData: (entity: EntityRef) => invoke<DataMeta[]>("list_data", { entity }),
  /** `fft-sovd data read ENTITY ID` */
  readData: (entity: EntityRef, id: string) => invoke<DataValue>("read_data", { entity, id }),
  /** `fft-sovd data values ENTITY`; `live` reads are kept out of the activity log. */
  readValues: (entity: EntityRef, live = false) => invoke<DataEntry[]>("read_values", { entity, live }),
  /** `fft-sovd faults list ENTITY` */
  listFaults: (entity: EntityRef) => invoke<Fault[]>("list_faults", { entity }),
  /** `fft-sovd faults clear ENTITY CODE...` (all when `codes` is empty); returns the cleared codes. */
  clearFaults: (entity: EntityRef, codes: string[]) => invoke<string[]>("clear_faults", { entity, codes }),
  /** `fft-sovd operations list ENTITY` */
  listOperations: (entity: EntityRef) => invoke<OperationSummary[]>("list_operations", { entity }),
  /** `fft-sovd operations run ENTITY ID --no-wait` */
  startOperation: (entity: EntityRef, id: string, parameters: unknown) =>
    invoke<Started>("start_operation", { entity, id, parameters }),
  /** `fft-sovd operations status ENTITY ID EXEC` */
  operationStatus: (entity: EntityRef, id: string, execution: string) =>
    invoke<ExecutionStatus>("operation_status", { entity, id, execution }),
  /** `fft-sovd operations stop ENTITY ID EXEC` */
  stopOperation: (entity: EntityRef, id: string, execution: string) =>
    invoke<void>("stop_operation", { entity, id, execution }),
  /** `fft-sovd faults get ENTITY CODE` */
  getFault: (entity: EntityRef, code: string) => invoke<FaultDetail>("get_fault", { entity, code }),
  /** `fft-sovd flash`. Starts in the background; progress arrives as events (see flash.ts). */
  flashStart: (plan: FlashPlan) => invoke<void>("flash_start", { plan }),
  /** Stops following the running flash (Ctrl-C in the CLI). The server may still finish it. */
  flashCancel: () => invoke<void>("flash_cancel"),
  /** `fft-sovd flash --dry-run` */
  packageInfo: (path: string) => invoke<PackageInfo>("package_info", { path }),
  /** `fft-sovd sw-version COMPONENT`: `sw.version`, or null if it has none. */
  /** `fft-sovd snapshot ENTITY -o PATH`: everything about the entity as JSON. */
  saveSnapshot: (entity: EntityRef, path: string) => invoke<string>("save_snapshot", { entity, path }),
  /** `fft-sovd diff PATH --entity ENTITY`: changes since the snapshot at PATH. */
  compareSnapshot: (entity: EntityRef, path: string) =>
    invoke<SnapshotDiff>("compare_snapshot", { entity, path }),
  /** `fft-sovd updates list [--on ENTITY]` */
  listUpdates: (on: EntityRef | null) => invoke<UpdateSummary[]>("list_updates", { on }),
  /** `fft-sovd updates delete ID` */
  deleteUpdate: (on: EntityRef | null, id: string) => invoke<void>("delete_update", { on, id }),
  /** `fft-sovd updates prune`: deletes completed and failed updates, returns their ids. */
  pruneUpdates: (on: EntityRef | null) => invoke<string[]>("prune_updates", { on }),
  /** Where the activity log goes (`--log-file` in the CLI), or null if off. */
  logFilePath: () => invoke<string | null>("log_file_path"),
  /** Shows the activity log in Finder / the file manager. */
  revealLogFile: () => invoke<void>("reveal_log_file"),
  /** `fft-sovd bulk-data list --on ENTITY`: every category with its files. */
  listBulkData: (entity: EntityRef) => invoke<BulkCategory[]>("list_bulk_data", { entity }),
  /** `fft-sovd bulk-data download CATEGORY ID -o PATH`: returns the bytes written. */
  downloadBulkData: (entity: EntityRef, category: string, id: string, path: string) =>
    invoke<number>("download_bulk_data", { entity, category, id, path }),
  /** `fft-sovd bulk-data upload FILE --category CATEGORY`: returns the bulk-data:// URI. */
  uploadBulkData: (entity: EntityRef, category: string, path: string) =>
    invoke<string>("upload_bulk_data", { entity, category, path }),
  /** `fft-sovd bulk-data delete CATEGORY ID` */
  deleteBulkData: (entity: EntityRef, category: string, id: string) =>
    invoke<void>("delete_bulk_data", { entity, category, id }),
  /** `fft-sovd bulk-data delete CATEGORY --all` */
  deleteBulkCategory: (entity: EntityRef, category: string) =>
    invoke<DeleteBulkResult>("delete_bulk_data_category", { entity, category }),
  /** `fft-sovd log show -n MAX [--source ..] [--category ..] [--grep ..]` */
  readActivity: (q: { max: number; sources: string[]; categories: string[]; contains: string | null }) =>
    invoke<ActivityView>("read_activity", q),
  softwareVersion: (component: string) =>
    invoke<string | null>("component_software_version", { component }),
};

/** Value of a data resource as one short line: `{"value": x}` reads as x. */
export function valueText(data: unknown): string {
  if (data === null || data === undefined) return "";
  if (typeof data === "object" && !Array.isArray(data)) {
    const o = data as Record<string, unknown>;
    const keys = Object.keys(o);
    if (keys.length === 1) return valueText(o[keys[0]]);
  }
  if (Array.isArray(data) && data.every((x) => typeof x !== "object" || x === null)) {
    return data.map((x) => valueText(x)).join(", ");
  }
  if (typeof data === "string") return data;
  if (typeof data === "number" || typeof data === "boolean") return String(data);
  return JSON.stringify(data);
}

/** 300000 -> "293 KB" */
export function formatSize(n: number): string {
  if (n < 1024) return `${n} B`;
  if (n < 1024 * 1024) return `${Math.round(n / 1024)} KB`;
  return `${(n / 1024 / 1024).toFixed(1)} MB`;
}
