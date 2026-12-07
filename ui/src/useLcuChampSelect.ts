import { useEffect } from 'react';
import { emit, listen, type UnlistenFn } from '@tauri-apps/api/event';
import type { Lane } from './api/tierApi';

export interface LcuPick {
  mode: 'rift' | 'aram' | 'mayhem' | 'arena';
  championId: number;
  lane: Exclude<Lane, 'aram'> | null;
}

export function useLcuChampSelect(onPick: (pick: LcuPick) => void, onEnd: () => void) {
  useEffect(() => {
    if (!('__TAURI_INTERNALS__' in window)) return;
    let active = true;
    let previous: LcuPick | undefined;
    const listeners: UnlistenFn[] = [];
    async function subscribe() {
      const pickListener = await listen<LcuPick>('lcu-champ-select', ({ payload }) => {
        if (!active || (previous?.mode === payload.mode && previous.championId === payload.championId
          && previous.lane === payload.lane)) return;
        previous = payload;
        onPick(payload);
      });
      if (!active) return pickListener();
      listeners.push(pickListener);
      const endListener = await listen('lcu-champ-select-end', () => {
        if (!active) return;
        previous = undefined;
        onEnd();
      });
      if (!active) return endListener();
      listeners.push(endListener);
      await emit('lcu-listeners-ready');
    }
    void subscribe().catch(() => {});
    return () => {
      active = false;
      for (const unlisten of listeners) unlisten();
    };
  }, [onPick, onEnd]);
}
