// App-wide state (Svelte 5 runes): the connection, the server's components
// and the one that is selected. Every panel reads from here.
import { api, type Component, type ConnectionInfo } from "./api";

export interface ComponentSummary extends Component {
  /** undefined = not read yet, null = the component reports none */
  version?: string | null;
  /** undefined = not read yet, null = the component has no faults resource */
  faults?: number | null;
}

export const connection = $state<{ info: ConnectionInfo | null }>({ info: null });

export const vehicle = $state<{
  components: ComponentSummary[];
  loading: boolean;
  error: string | null;
  selected: string | null;
  /** Bumped when the selected component changed on the server (e.g. flashed). */
  revision: number;
  /** Bumped when the server's updates collection changed (a flash ended). */
  updatesRevision: number;
}>({ components: [], loading: false, error: null, selected: null, revision: 0, updatesRevision: 0 });

/** Loads the components, then each one's software version and fault count. */
export async function loadComponents() {
  vehicle.loading = true;
  vehicle.error = null;
  try {
    const list = await api.listComponents();
    vehicle.components = list.map((c) => ({ ...c }));
    if (!vehicle.selected || !list.some((c) => c.id === vehicle.selected)) {
      vehicle.selected = list[0]?.id ?? null;
    }
  } catch (e) {
    vehicle.components = [];
    vehicle.error = String((e as { message?: string })?.message ?? e);
  } finally {
    vehicle.loading = false;
  }
  await Promise.all(vehicle.components.map((c) => refreshSummary(c.id)));
}

/** Re-reads one component's software version and fault count. */
export async function refreshSummary(id: string) {
  const [version, faults] = await Promise.all([
    api.softwareVersion(id).catch(() => null),
    api.listFaults({ kind: "component", id }).then((f) => f.length).catch(() => null),
  ]);
  const c = vehicle.components.find((x) => x.id === id);
  if (c) {
    c.version = version;
    c.faults = faults;
  }
}

export function host(url: string | undefined | null): string | null {
  if (!url) return null;
  try {
    return new URL(url).host;
  } catch {
    return url;
  }
}
