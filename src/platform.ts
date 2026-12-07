import { getVersion } from "@tauri-apps/api/app";
import { listen as tauriListen, type EventCallback, type UnlistenFn } from "@tauri-apps/api/event";
import { open as tauriOpen, save as tauriSave } from "@tauri-apps/plugin-dialog";
import { openUrl } from "@tauri-apps/plugin-opener";

export const platform = {
  listen<T>(event: string, callback: EventCallback<T>): Promise<UnlistenFn> {
    return tauriListen(event, callback);
  },
  appVersion(): Promise<string> {
    return getVersion();
  },
  openFiles(options: Parameters<typeof tauriOpen>[0]) {
    return tauriOpen(options);
  },
  saveFile(options: Parameters<typeof tauriSave>[0]) {
    return tauriSave(options);
  },
  async openExternal(url: string): Promise<void> {
    await openUrl(url);
  },
};
