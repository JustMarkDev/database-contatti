import { isTauri } from "@tauri-apps/api/core";

export type WindowChrome = "mac-overlay" | "default";

const MAC_PLATFORM = /Mac/;
const MAC_USER_AGENT = /Macintosh/;

export function usesMacOverlayTitlebar() {
  if (typeof navigator === "undefined") return false;
  const isMac = MAC_PLATFORM.test(navigator.platform) || MAC_USER_AGENT.test(navigator.userAgent);
  return isMac && isTauri();
}

export function resolveWindowChrome(): WindowChrome {
  return usesMacOverlayTitlebar() ? "mac-overlay" : "default";
}
