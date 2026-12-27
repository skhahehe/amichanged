// Helpers shared by the main view and the "Test this Mac" tab.

declare global {
  interface Window {
    __TAURI__: {
      core: { invoke<T>(cmd: string, args?: Record<string, unknown>): Promise<T> };
      window: { getCurrentWindow(): { setFullscreen(on: boolean): Promise<void> } };
    };
  }
}

export const invoke = <T>(cmd: string, args?: Record<string, unknown>): Promise<T> => window.__TAURI__.core.invoke<T>(cmd, args);

export const $ = <T extends HTMLElement = HTMLElement>(id: string): T => document.getElementById(id) as T;

export function esc(v: unknown): string {
  return String(v ?? "").replace(/[&<>"']/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" })[c]!);
}

export const DASH = "—";

export const num = (v: number | null | undefined, digits = 0): string =>
  v == null || !isFinite(v) ? DASH : v.toLocaleString(undefined, { minimumFractionDigits: digits, maximumFractionDigits: digits });

let toastTimer = 0;
export function toast(msg: string): void {
  const t = $("toast");
  t.textContent = msg;
  t.hidden = false;
  clearTimeout(toastTimer);
  toastTimer = window.setTimeout(() => (t.hidden = true), 4000);
}
