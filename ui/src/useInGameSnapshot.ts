import { invoke } from '@tauri-apps/api/core';
import { useLayoutEffect, useState } from 'react';
import type { RiotId } from './api/matchSearchApi';
import type { InGameState, SnapshotResult } from './inGameTypes';

const delays = [2_000, 5_000, 10_000, 20_000, 30_000];

export function useInGameSnapshot(active: boolean, riotId: RiotId | null) {
  const [state, setState] = useState<InGameState>({ status: 'idle' });
  const [attempt, setAttempt] = useState(0);
  useLayoutEffect(() => {
    if (!active) {
      setState({ status: 'idle' });
      return;
    }
    let cancelled = false;
    let retries = 0;
    setState({ status: 'loading' });
    async function lookup() {
      try {
        const result = await invoke<SnapshotResult | null>('ingame_snapshot', { riotId });
        if (cancelled) return;
        if (result) {
          const start = result.snapshot.gameStartTime;
          const minutes = start != null && start > 0 ? Math.max(0, Math.floor((Date.now() - start) / 60_000)) : null;
          setState({ status: 'ready', result, minutes });
          return;
        }
        if (riotId) {
          setState({ status: 'idle' });
          return;
        }
      } catch {
        if (cancelled) return;
      }
      const delay = delays[retries++];
      if (!riotId && delay !== undefined) timer = window.setTimeout(lookup, delay);
      else setState({ status: 'failed' });
    }
    let timer = window.setTimeout(lookup, 0);
    return () => {
      cancelled = true;
      window.clearTimeout(timer);
    };
  }, [active, riotId, attempt]);
  return { state, retry: () => setAttempt(value => value + 1) };
}
