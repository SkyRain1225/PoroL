import { useEffect, useRef } from 'react';
import { invoke } from '@tauri-apps/api/core';
import type { Lane, ModeQuery, OpggMode, TierApi, TierId } from './api/tierApi';
import { displayedSkillOrder } from './BuildSections';
import { opggSections } from './opggSections';
import type { LcuPick } from './useLcuChampSelect';

type InGamePick = Omit<LcuPick, 'revision'>;

interface Options {
  api: TierApi;
  riftLane: Exclude<Lane, 'aram'>;
  tier: TierId;
  version: number | null;
  modeQueries: Record<OpggMode, ModeQuery>;
}

// The champion can be unreadable during the loading screen, so keep trying for a few minutes.
const RETRY_MS = 2000;
const MAX_ATTEMPTS = 90;

async function fetchSkillOrder({ mode, championId, lane }: InGamePick, { api, riftLane, tier, version, modeQueries }: Options) {
  if (mode === 'rift') {
    const build = await api.riftBuild(championId, { lane: lane ?? riftLane, tier, version: version ?? undefined });
    return displayedSkillOrder(build);
  }
  if (mode === 'mayhem') {
    const list = await api.mayhemChampions();
    const row = list.entries.find((entry) => entry.championId === championId);
    const build = row && await api.mayhemChampionBuild(row.key, list.patch);
    return build ? displayedSkillOrder(build) : undefined;
  }
  const query = modeQueries[mode];
  const list = await api.modeList(mode, query);
  const entry = list.entries.find((champion) => champion.id === championId);
  if (!entry) return undefined;
  const build = await api.modeBuild(mode, entry.key, { ...query, patch: list.patch });
  return displayedSkillOrder(opggSections(build.tables));
}

/**
 * Hands the skill overlay an order for a game already running, for when the app was started
 * mid-game or missed champ select. Opens no screen; the backend ignores it if it already has one.
 */
export function useInGameSkillOrder(active: boolean, options: Options) {
  const latest = useRef(options);
  latest.current = options;

  useEffect(() => {
    if (!active) return;
    let cancelled = false;
    let timer: number | undefined;
    let attempts = 0;
    let fetched: { championId: number; order: Awaited<ReturnType<typeof fetchSkillOrder>> } | undefined;
    const attempt = async () => {
      attempts += 1;
      try {
        const pick = await invoke<InGamePick | null>('in_game_pick');
        if (pick && !cancelled) {
          // Fetch once: while the backend has no game yet, only the hand-off is retried.
          if (fetched?.championId !== pick.championId) {
            fetched = { championId: pick.championId, order: await fetchSkillOrder(pick, latest.current) };
          }
          if (cancelled) return;
          // The data source answered without an order, so asking again would not change it.
          if (!fetched.order?.length) return;
          if (await invoke<boolean>('set_in_game_skill_order', {
            championId: pick.championId, mode: pick.mode, order: fetched.order,
          })) return;
        }
      } catch {
        // The client or the data source is not ready yet.
      }
      if (!cancelled && attempts < MAX_ATTEMPTS) timer = window.setTimeout(attempt, RETRY_MS);
    };
    void attempt();
    return () => {
      cancelled = true;
      window.clearTimeout(timer);
    };
  }, [active]);
}
