import { invoke } from '@tauri-apps/api/core';

export interface Updater {
  currentVersion(): Promise<string>;
  check(): Promise<{ version: string } | null>;
  install(automatic?: boolean): Promise<void>;
}

export const tauriUpdater: Updater = {
  currentVersion: () => invoke('app_version'),
  check: () => invoke('update_check'),
  install: (automatic = false) => invoke('update_install', { automatic }),
};

export function isTauri(): boolean {
  return typeof window !== 'undefined' && '__TAURI_INTERNALS__' in window;
}
