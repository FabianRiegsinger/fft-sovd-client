// App-wide connection state (Svelte 5 runes).
import type { ConnectionInfo } from "./api";

export const connection = $state<{ info: ConnectionInfo | null }>({ info: null });
