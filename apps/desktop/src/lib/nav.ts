import type { Component as SvelteComponent } from "svelte";
import Connect from "../views/Connect.svelte";
import Components from "../views/Components.svelte";
import Flash from "../views/Flash.svelte";

export interface NavItem {
  id: string;
  label: string;
  /** One line under the page title. */
  description: string;
  /** Sidebar group heading. */
  section: string;
  icon: string; // inline SVG path data, 24x24 viewBox
  view: SvelteComponent;
  needsConnection: boolean;
}

// Add a view: create src/views/<Name>.svelte and add one entry here.
export const nav: NavItem[] = [
  {
    id: "connect",
    label: "Connection",
    description: "Point fft-sovd-client at a SOVD server or gateway (ISO 17978).",
    section: "Server",
    icon: "M10 13a5 5 0 0 0 7.5.5l3-3a5 5 0 0 0-7-7l-1.7 1.7M14 11a5 5 0 0 0-7.5-.5l-3 3a5 5 0 0 0 7 7l1.7-1.7",
    view: Connect,
    needsConnection: false,
  },
  {
    id: "components",
    label: "Components",
    description: "ECUs and other components the server exposes.",
    section: "Vehicle",
    icon: "M4 4h7v7H4zM13 4h7v7h-7zM4 13h7v7H4zM13 13h7v7h-7z",
    view: Components,
    needsConnection: true,
  },
  {
    id: "flash",
    label: "Flash",
    description: "Upload a software package and install it on an ECU over SOVD.",
    section: "Vehicle",
    icon: "M13 2 4 14h7l-1 8 9-12h-7z",
    view: Flash,
    needsConnection: true,
  },
];
