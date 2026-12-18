import { useLayoutEffect, useMemo, useRef, useState, type RefObject } from 'react';
import type { ChampionCounters, ChampionMatchup, ChampionQuery, TierApi } from './api/tierApi';

// Only rejected requests return this instance. Successful empty results have their own arrays.
const failedCounters: ChampionCounters = { easy: [], hard: [] };
const emptyResults: ReadonlyMap<number, ChampionCounters> = new Map();
const failureTtl = 30_000;
const failureLimit = 2048;
const consecutiveFailureLimit = 3;
const workerCount = 6;

export type CounterQuery = ChampionQuery;

type CounterRequest = (championId: number, query: CounterQuery) => Promise<ChampionCounters>;
const refreshInterval = 60 * 60_000;
// 티어표를 나갔다 들어와도 다시 받지 않도록 성공한 결과를 잠시 들고 있는다. 1시간 갱신 주기보다 짧아야 갱신이 막히지 않는다.
const resultTtl = 30 * 60_000;
const resultLimit = 2048;
const maxRetryDelay = 10 * 60_000;

function sameMatchups(previous: ChampionMatchup[], next: ChampionMatchup[]) {
  return previous.length === next.length && previous.every(({ championId, winRate }, index) => {
    const matchup = next[index];
    return matchup?.championId === championId && matchup.winRate === winRate;
  });
}

export function useCounterRequests(api: TierApi): CounterRequest {
  return useMemo(() => {
    const inFlight = new Map<string, Promise<ChampionCounters>>();
    const failures = new Map<string, { request: Promise<ChampionCounters>; expiresAt: number }>();
    const done = new Map<string, { result: ChampionCounters; expiresAt: number }>();

    return (championId, options) => {
      const { lane, tier, version } = options;
      const key = `${championId}:${lane}:${tier}:${version}`;
      const cached = done.get(key);
      if (cached && cached.expiresAt > Date.now()) return Promise.resolve(cached.result);
      done.delete(key);

      const pending = inFlight.get(key);
      if (pending) return pending;

      const failure = failures.get(key);
      if (failure && failure.expiresAt > Date.now()) return failure.request;
      failures.delete(key);

      async function fetchCounters() {
        try {
          return await api.counters(championId, options);
        } catch {
          return failedCounters;
        }
      }

      const request = fetchCounters().then((result) => {
        inFlight.delete(key);
        if (result === failedCounters) {
          failures.set(key, { request, expiresAt: Date.now() + failureTtl });
          const oldest = failures.keys().next();
          if (failures.size > failureLimit && !oldest.done) failures.delete(oldest.value);
        } else {
          done.set(key, { result, expiresAt: Date.now() + resultTtl });
          const oldest = done.keys().next();
          if (done.size > resultLimit && !oldest.done) done.delete(oldest.value);
        }
        return result;
      });

      inFlight.set(key, request);
      return request;
    };
  }, [api]);
}

export function useChampionCounters(
  champions: ReadonlyMap<number, unknown>,
  requestCounters: CounterRequest,
  query: CounterQuery | null,
  bodyRef: RefObject<HTMLTableSectionElement>,
  visible: boolean,
) {
  const scope = useMemo(() => ({ champions, requestCounters, query }), [champions, requestCounters, query]);
  const [published, setPublished] = useState<{ scope: typeof scope; results: ReadonlyMap<number, ChampionCounters> }>();
  const visibility = useRef({ visible, update: () => {} });

  useLayoutEffect(() => {
    visibility.current.visible = visible;
    visibility.current.update();
  }, [visible]);

  useLayoutEffect(() => {
    const { champions, requestCounters, query } = scope;
    const body = bodyRef.current;
    if (!body || query === null || champions.size === 0) return;
    const rows = body.rows;
    const championIds = [...champions.keys()];
    const options = query;
    const remaining = new Set(championIds);
    const failed = new Set<number>();
    const onScreen = new Set<number>();
    const pending = new Map<number, ChampionCounters>();
    let results = emptyResults;
    let frame: number | undefined;
    let active = true;
    let observing = false;
    let ready = false;
    let inFlight = 0;
    let consecutiveFailures = 0;
    let backingOff = false;
    let retryTimer: number | undefined;
    let retryDelay = failureTtl;
    let refreshDue = false;

    function publish() {
      frame = undefined;
      if (!active) return;

      let next: Map<number, ChampionCounters> | undefined;
      for (const [championId, result] of pending) {
        const previous = results.get(championId);
        let { easy, hard } = result;
        if (previous) {
          if (result === failedCounters) continue;
          if (sameMatchups(previous.easy, easy)) easy = previous.easy;
          if (sameMatchups(previous.hard, hard)) hard = previous.hard;
          if (easy === previous.easy && hard === previous.hard) continue;
        }
        next ??= new Map(results);
        next.set(championId, { easy, hard });
      }
      pending.clear();

      if (next) {
        results = next;
        setPublished({ scope, results });
      }
    }

    async function load(championId: number) {
      const result = await requestCounters(championId, options);
      if (!active) return;
      inFlight -= 1;
      if (result === failedCounters) {
        failed.add(championId);
        consecutiveFailures += 1;
        if (consecutiveFailures >= consecutiveFailureLimit) backingOff = true;
      } else {
        consecutiveFailures = 0;
        retryDelay = failureTtl;
      }

      if (result !== failedCounters || !pending.has(championId)) pending.set(championId, result);
      frame ??= requestAnimationFrame(publish);
      pump();
    }

    function pump() {
      if (!active || retryTimer !== undefined) return;
      if (inFlight === 0 && failed.size > 0 && (backingOff || remaining.size === 0)) {
        retryTimer = window.setTimeout(() => {
          retryTimer = undefined;
          for (const id of failed) remaining.add(id);
          failed.clear();
          consecutiveFailures = 0;
          backingOff = false;
          pump();
        }, retryDelay);
        retryDelay = Math.min(retryDelay * 2, maxRetryDelay);
        return;
      }
      if (!ready || !visibility.current.visible || document.hidden || backingOff) return;
      if (refreshDue && inFlight === 0 && failed.size === 0) {
        for (const id of championIds) remaining.add(id);
        refreshDue = false;
      }
      while (inFlight < workerCount && remaining.size > 0) {
        let id = remaining.values().next().value!;
        for (const candidate of onScreen) {
          if (remaining.has(candidate)) {
            id = candidate;
            break;
          }
        }
        remaining.delete(id);
        inFlight += 1;
        void load(id);
      }
    }

    const observer = new IntersectionObserver(entries => {
      if (!observing) return;
      for (const { target, intersectionRatio } of entries) {
        const id = Number((target as HTMLTableRowElement).dataset.championId);
        if (intersectionRatio > 0) onScreen.add(id);
        else onScreen.delete(id);
      }
      ready = true;
      pump();
    });

    let interval: number | undefined;
    function updateVisibility() {
      const show = visibility.current.visible && !document.hidden;
      if (show === observing) return;
      observing = show;
      ready = false;
      window.clearInterval(interval);
      if (show) {
        refreshDue = true;
        interval = window.setInterval(() => {
          refreshDue = true;
          pump();
        }, refreshInterval);
        for (const row of Array.from(rows)) observer.observe(row);
      } else {
        observer.disconnect();
        observer.takeRecords();
        onScreen.clear();
      }
    }

    // 검색으로 행이 빠졌다가 다시 생기므로 새 행도 관찰한다.
    const rowChanges = new MutationObserver(records => {
      for (const { addedNodes, removedNodes } of records) {
        for (const node of Array.from(removedNodes)) {
          observer.unobserve(node as Element);
          onScreen.delete(Number((node as HTMLTableRowElement).dataset.championId));
        }
        if (observing) for (const node of Array.from(addedNodes)) observer.observe(node as Element);
      }
    });
    rowChanges.observe(body, { childList: true });

    visibility.current.update = updateVisibility;
    document.addEventListener('visibilitychange', updateVisibility);
    updateVisibility();
    return () => {
      active = false;
      visibility.current.update = () => {};
      observer.disconnect();
      rowChanges.disconnect();
      document.removeEventListener('visibilitychange', updateVisibility);
      window.clearInterval(interval);
      if (retryTimer !== undefined) window.clearTimeout(retryTimer);
      if (frame !== undefined) cancelAnimationFrame(frame);
    };
  }, [bodyRef, scope]);

  return published?.scope === scope ? published.results : emptyResults;
}
