import { useEffect, useState } from 'react';
import { emit, listen, type UnlistenFn } from '@tauri-apps/api/event';
import type { Lane } from './api/tierApi';

export interface LcuPick {
  revision: number;
  mode: 'rift' | 'aram' | 'mayhem' | 'arena';
  championId: number;
  lane: Exclude<Lane, 'aram'> | null;
}

export interface LcuBench {
  mode: 'aram' | 'mayhem';
  champions: { championId: number; isPriority: boolean }[];
}

export function useLcuChampSelect(onPick: (pick: LcuPick) => void, onEnd: () => void, onStart: () => void) {
  const [selecting, setSelecting] = useState(false);
  const [bench, setBench] = useState<LcuBench | null>(null);
  useEffect(() => {
    if (!('__TAURI_INTERNALS__' in window)) return;
    let active = true;
    let previous: LcuPick | undefined;
    const listeners: UnlistenFn[] = [];
    async function subscribe() {
      const startListener = await listen('lcu-champ-select-start', () => {
        if (!active) return;
        setSelecting(true);
        onStart();
      });
      if (!active) return startListener();
      listeners.push(startListener);
      const pickListener = await listen<LcuPick>('lcu-champ-select', ({ payload }) => {
        if (!active || previous?.revision === payload.revision) return;
        previous = payload;
        onPick(payload);
      });
      if (!active) return pickListener();
      listeners.push(pickListener);
      const benchListener = await listen<LcuBench | null>('lcu-bench', ({ payload }) => {
        if (active) setBench(payload);
      });
      if (!active) return benchListener();
      listeners.push(benchListener);
      const endListener = await listen('lcu-champ-select-end', () => {
        if (!active) return;
        previous = undefined;
        setSelecting(false);
        setBench(null);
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
  }, [onPick, onEnd, onStart]);
  return { selecting, bench };
}
