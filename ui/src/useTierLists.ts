import type { Lane, TierApi, TierEntry } from './api/tierApi';

const laneIds = ['top', 'jungle', 'mid', 'bottom', 'support'] as const satisfies readonly Lane[];
export const tierStorageKey = 'porol:tier-lists:v1';

interface Snapshot {
  tier: number;
  version: number | null;
  lanes: Partial<Record<Lane, TierEntry[]>>;
}

function isTierEntry(value: unknown): value is TierEntry {
  if (typeof value !== 'object' || value === null) return false;
  const row = value as Partial<TierEntry>;
  return typeof row.name === 'string'
    && [row.rank, row.championId, row.tier, row.winRate, row.pickRate, row.banRate].every(Number.isFinite);
}

export function readTierSnapshot(): Snapshot | null {
  try {
    const stored = window.localStorage.getItem(tierStorageKey);
    if (!stored) return null;

    const snapshot: Partial<Snapshot> | null = JSON.parse(stored);
    if (!snapshot || typeof snapshot.tier !== 'number' || !Number.isInteger(snapshot.tier)
      || (snapshot.version !== null && (typeof snapshot.version !== 'number' || !Number.isInteger(snapshot.version)))
      || !snapshot.lanes || typeof snapshot.lanes !== 'object') return null;

    const lanes: Snapshot['lanes'] = {};
    for (const lane of laneIds) {
      const entries = snapshot.lanes[lane];
      if (Array.isArray(entries) && entries.every(isTierEntry)) lanes[lane] = entries;
    }
    return { tier: snapshot.tier, version: snapshot.version, lanes };
  } catch {
    return null;
  }
}
