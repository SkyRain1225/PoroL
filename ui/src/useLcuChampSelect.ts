import { useCallback, useEffect, useRef, useState } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { emit, listen, type UnlistenFn } from '@tauri-apps/api/event';
import type { Lane } from './api/tierApi';

export interface LcuPick {
  revision: number;
  /** 화면 새로고침 뒤 다시 받은 픽. 자동 적용하지 않는다("다시 감지"는 제외). */
  replay?: boolean;
  mode: 'rift' | 'aram' | 'mayhem' | 'arena';
  championId: number;
  lane: Exclude<Lane, 'aram'> | null;
}

export interface LcuBench {
  mode: 'aram' | 'mayhem';
  champions: { championId: number; isPriority: boolean }[];
  /** 팀 모두가 고르기 전에는 false. */
  swappable: boolean;
  /** 교체가 막혀 있는 동안의 마감 시각(epoch ms)과 전체 길이. */
  wait?: { endsAt: number; totalMs: number };
}

// 협곡의 확정 점등을 한 번 켠다. 부를 때마다 새 요소라서 애니메이션이 처음부터 다시 돈다.
function flashTitleBar() {
  const flash = document.createElement('div');
  flash.className = 'pick-flash';
  flash.setAttribute('aria-hidden', 'true');
  document.body.append(flash);
  setTimeout(() => flash.remove(), 900);
}

export function useLcuChampSelect(
  onPick: (pick: LcuPick) => void,
  onEnd: () => void,
  onStart: () => void,
  onOutOfGame: () => void,
  onLane: (lane: Exclude<Lane, 'aram'>) => void,
  onFlashKey: (key: 'D' | 'F') => void,
  onGamePick: (pick: LcuPick) => void,
) {
  const [selecting, setSelecting] = useState(false);
  const [locked, setLocked] = useState(false);
  const [bench, setBench] = useState<LcuBench | null>(null);
  const [inGame, setInGame] = useState(false);
  const previous = useRef<LcuPick>();
  // 칼바람·아수라장은 확정 단계가 없어서 내 챔피언이 바뀔 때마다 점등한다.
  const benchChampion = useRef<number>();
  // 직접 누른 "다시 감지"의 픽은 새로고침 재수신과 달리 자동 적용한다.
  // 값은 누른 효과가 끝나는 시각. 픽 없이 남아서 나중의 새로고침 재수신에 걸리지 않게 한다.
  const manualUntil = useRef(0);
  // 백엔드가 현재 상태를 다시 보낸다. 같은 픽도 다시 받도록 중복 기록을 지운다.
  const redetect = useCallback(() => {
    if (!('__TAURI_INTERNALS__' in window)) return;
    // 게임 중에는 챔피언 선택 상태가 없어서 게임 정보에서 직접 읽는다.
    if (inGame) {
      void invoke<Omit<LcuPick, 'revision'> | null>('in_game_pick')
        .then((pick) => { if (pick) onGamePick({ ...pick, revision: 0 }); })
        .catch(() => {});
      return;
    }
    manualUntil.current = Date.now() + 2000;
    previous.current = undefined;
    void emit('lcu-listeners-ready').catch(() => {});
  }, [inGame, onGamePick]);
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
        const pick = Date.now() < manualUntil.current ? { ...payload, replay: false } : payload;
        manualUntil.current = 0;
        previous.current = pick;
        if (pick.mode === 'aram' || pick.mode === 'mayhem') {
          if (!pick.replay && benchChampion.current !== pick.championId) flashTitleBar();
          benchChampion.current = pick.championId;
        }
        onPick(pick);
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
        benchChampion.current = undefined;
        manualUntil.current = 0;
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
