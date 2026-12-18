import { invoke } from '@tauri-apps/api/core';
import { isTauri } from './update/updater';

const keys = {
  autoRune: 'porol.autoRune',
  autoLaunch: 'porol.autoLaunch',
  autoItem: 'porol.autoItemSet',
  autoSpell: 'porol.autoSpell',
  overlayEnabled: 'porol.overlay.v2',
  skillOverlay: 'porol.skillOverlay.v2',
  augmentOverlay: 'porol.augmentOverlay',
  autoAccept: 'porol.autoAccept.v2',
  autoUpdate: 'porol.autoUpdateEnabled',
};
const delayKey = 'porol.autoAcceptDelay';
type Toggle = keyof typeof keys;
const toggles = Object.keys(keys) as Toggle[];
export type Preferences = Record<Toggle, boolean> & { autoAcceptDelay: number };

export function legacyPreferences(): Preferences {
  function read(key: string) {
    try { return localStorage.getItem(key); } catch { return null; }
  }
  const prefs = {} as Preferences;
  for (const name of toggles) prefs[name] = read(keys[name]) !== '0';
  const delay = Number(read(delayKey));
  prefs.autoAcceptDelay = Number.isInteger(delay) ? Math.max(0, Math.min(8, delay)) : 0;
  return prefs;
}

export async function loadPreferences(): Promise<Preferences> {
  const legacy = legacyPreferences();
  if (!isTauri()) return legacy;
  return invoke<Preferences>('initialize_preferences', { legacy });
}

export function savePreferences(prefs: Preferences) {
  // The browser preview and older versions still use these keys.
  try {
    for (const name of toggles) localStorage.setItem(keys[name], prefs[name] ? '1' : '0');
    localStorage.setItem(delayKey, String(prefs.autoAcceptDelay));
  } catch { /* Native preferences are independent of browser storage. */ }
  if (isTauri()) {
    void invoke('save_preferences', { prefs }).catch(() => console.error('설정을 저장하지 못했습니다.'));
  }
}
