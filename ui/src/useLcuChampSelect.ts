import { useCallback, useEffect, useRef, useState } from 'react';
import { emit, listen, type UnlistenFn } from '@tauri-apps/api/event';
import type { Lane } from './api/tierApi';

export interface LcuPick {
  revision: number;
  /** 화면 새로고침 뒤 다시 받은 픽. 자동 적용하지 않는다. */
  replay?: boolean;
  mode: 'rift' | 'aram' | 'mayhem' | 'arena';
  championId: number;
  lane: Exclude<Lane, 'aram'> | null;
}

export interface LcuBench {
  mode: 'aram' | 'mayhem';
  champions: { championId: number; isPriority: boolean }[];
}

export function useLcuChampSelect(
  onPick: (pick: LcuPick) => void,
  onEnd: () => void,
  onStart: () => void,
  onOutOfGame: () => void,
  onLane: (lane: Exclude<Lane, 'aram'>) => void,
  onFlashKey: (key: 'D' | 'F') => void,
) {
  const [selecting, setSelecting] = useState(false);
  const [locked, setLocked] = useState(false);
  const [bench, setBench] = useState<LcuBench | null>(null);
  const [inGame, setInGame] = useState(false);
  const previous = useRef<LcuPick>();
  // 백엔드가 현재 상태를 다시 보낸다. 같은 픽도 다시 받도록 중복 기록을 지운다.
  const redetect = useCallback(() => {
    if (!('__TAURI_INTERNALS__' in window)) return;
    previous.current = undefined;
    void emit('lcu-listeners-ready').catch(() => {});
  }, []);
  useEffect(() => {
    if (!('__TAURI_INTERNALS__' in window)) return;
    let active = true;
    const listeners: UnlistenFn[] = [];
    async function subscribe() {
      const startListener = await listen('lcu-champ-select-start', () => {
        if (!active) return;
        setLocked(false);
        setSelecting(true);
        onStart();
      });
      if (!active) return startListener();
      listeners.push(startListener);
      const lockedListener = await listen<boolean>('lcu-champ-select-locked', ({ payload }) => {
        if (active) setLocked(payload);
      });
      if (!active) return lockedListener();
      listeners.push(lockedListener);
      const pickListener = await listen<LcuPick>('lcu-champ-select', ({ payload }) => {
        if (!active || previous.current?.revision === payload.revision) return;
        previous.current = payload;
        onPick(payload);
      });
      if (!active) return pickListener();
      listeners.push(pickListener);
      const laneListener = await listen<Exclude<Lane, 'aram'>>('lcu-champ-select-lane', ({ payload }) => {
        if (active) onLane(payload);
      });
      if (!active) return laneListener();
      listeners.push(laneListener);
      const flashListener = await listen<'D' | 'F'>('lcu-flash-key', ({ payload }) => {
        if (active) onFlashKey(payload);
      });
      if (!active) return flashListener();
      listeners.push(flashListener);
      const benchListener = await listen<LcuBench | null>('lcu-bench', ({ payload }) => {
        if (active) setBench(payload);
      });
      if (!active) return benchListener();
      listeners.push(benchListener);
      const endListener = await listen('lcu-champ-select-end', () => {
        if (!active) return;
        previous.current = undefined;
        setSelecting(false);
        setLocked(false);
        setBench(null);
        onEnd();
      });
      if (!active) return endListener();
      listeners.push(endListener);
      const gameListener = await listen<boolean>('lcu-in-game', ({ payload }) => {
        if (!active) return;
        setInGame(payload);
        if (!payload) onOutOfGame();
      });
      if (!active) return gameListener();
      listeners.push(gameListener);
      await emit('lcu-listeners-ready');
    }
    void subscribe().catch(() => {});
    return () => {
      active = false;
      for (const unlisten of listeners) unlisten();
    };
  }, [onPick, onEnd, onStart, onOutOfGame, onLane, onFlashKey]);
  return { selecting, locked, bench, inGame, redetect };
}
