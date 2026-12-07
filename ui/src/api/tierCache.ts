import { useEffect, useMemo, useState } from 'react';
import type { TierApi } from './tierApi';

const sources = new WeakMap<TierApi, number>();
let nextSource = 0;

type CacheEntry<T> = { data: T; fetchedAt: number };

export function tierCacheKey(api: TierApi, ...parts: (string | number | null | undefined)[]) {
  let source = sources.get(api);
  if (source === undefined) {
    source = nextSource++;
    sources.set(api, source);
  }
  return JSON.stringify([source, ...parts]);
}

export function createBoundedCache(capacity: number, ttl: number) {
  const entries = new Map<string, CacheEntry<unknown>>();
  const pending = new Map<string, Promise<unknown>>();

  function peek<T>(key: string): CacheEntry<T> | undefined {
    const entry = entries.get(key);
    if (entry && performance.now() - entry.fetchedAt < ttl) return entry as CacheEntry<T>;
  }

  function load<T>(key: string, fetchData: () => Promise<T>): Promise<T> {
    const entry = peek<T>(key);
    entries.delete(key);
    if (entry) {
      entries.set(key, entry);
      return Promise.resolve(entry.data);
    }

    const existing = pending.get(key);
    if (existing) return existing as Promise<T>;

    const request = Promise.resolve().then(fetchData).then((data) => {
      const fetchedAt = performance.now();
      for (const [cachedKey, cached] of entries) {
        if (fetchedAt - cached.fetchedAt >= ttl) entries.delete(cachedKey);
      }
      entries.set(key, { data, fetchedAt });
      if (entries.size > capacity) {
        const oldest = entries.keys().next();
        if (!oldest.done) entries.delete(oldest.value);
      }
      return data;
    }).finally(() => pending.delete(key));
    pending.set(key, request);
    return request;
  }

  return { peek, load, invalidate: (key: string) => entries.delete(key) };
}

export const { peek: peekTierData, load: loadTierData, invalidate: invalidateTierData } = createBoundedCache(24, 60 * 60 * 1000);

export function useCachedTierQuery<T>(key: string, load: () => Promise<T>, enabled = true) {
  const [attempt, setAttempt] = useState(0);
  const query = useMemo(() => ({ key, load, enabled }), [key, load, enabled, attempt]);
  const [result, setResult] = useState<
    { query: typeof query; data: T } | { query: typeof query; failed: true }
  >();

  useEffect(() => {
    if (!query.enabled) return;
    let active = true;
    void loadTierData(query.key, query.load).then(
      (data) => { if (active) setResult({ query, data }); },
      () => { if (active) setResult({ query, failed: true }); },
    );
    return () => { active = false; };
  }, [query]);

  const cached = enabled ? peekTierData<T>(key) : undefined;
  const current = result?.query === query ? result : undefined;
  return {
    data: cached ? cached.data : current && 'data' in current ? current.data : undefined,
    loading: enabled && !cached && !current,
    failed: !cached && current !== undefined && 'failed' in current,
    retry: () => setAttempt((previous) => previous + 1),
  };
}
