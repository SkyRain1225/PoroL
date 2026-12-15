import { ItemSetTidy } from './ItemSetTidy';
import { memo, useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from 'react';
import { AppNotes, type NotesPlace } from './AppNotes';
import type { CSSProperties, RefObject } from 'react';
import { createPortal } from 'react-dom';
import { invoke } from '@tauri-apps/api/core';
import type { MayhemChampionRow, ModeChampion, ModeQuery, OpggMode, ChampionCounters, ChampionMatchup, TierId, GameData, Lane, PatchVersion, Skill, TierApi, TierEntry } from './api/tierApi';
import { Arena, AugmentEmpty, RankCell, SearchBox, TierSortHeader, nameMatches, searchableName, tierIcons } from './Arena';
import { ArenaChampion } from './ArenaChampion';
import { BenchStrip } from './BenchStrip';
import { ChampionBuild, keepRunesOnReturn, resetRuneMemory } from './ChampionBuild';
import { applyItemSetRequest, cancelItemSetApply, type ItemSetRequest } from './itemSet';
import { applySpellRequest, cancelSpellApply, type FlashKey, type SpellRequest } from './spellApply';
import { tauriTierApi } from './api/tauriTierApi';
import { useLcuChampSelect, type LcuBench, type LcuPick } from './useLcuChampSelect';
import { useInGameSkillOrder } from './useInGameSkillOrder';
import { Mayhem } from './Mayhem';
import { MayhemChampion } from './MayhemChampion';
import { PickReturnContext, Sidebar, aramIconUrl } from './Sidebar';
import type { TierMode } from './Sidebar';
import { FORCE_SKELETON, Skeleton, TierSkeleton } from './Skeleton';
import { Home } from './Home';
import { HomeArt } from './HomeArt';
import { MatchSearch } from './MatchSearch';
import { useInGameSnapshot } from './useInGameSnapshot';
import { InGameInfo } from './InGameInfo';
import type { RiotId } from './api/matchSearchApi';
import { RefreshContext, TitleBar } from './TitleBar';
import { TeamBuilder } from './TeamBuilder';
import bottomIcon from './assets/lanes/bottom.svg';
import jungleIcon from './assets/lanes/jungle.svg';
import midIcon from './assets/lanes/middle.svg';
import topIcon from './assets/lanes/top.svg';
import supportIcon from './assets/lanes/utility.svg';
import honeyMark from './assets/marks/honey.png';
import opMark from './assets/marks/tier-op.svg';
import { patchLabel } from './patchLabel';
import tagIcon from './assets/marks/tag.svg';
import diamondCrest from './assets/ranks/diamond.svg';
import emeraldCrest from './assets/ranks/emerald.svg';
import masterCrest from './assets/ranks/master.svg';
import platinumCrest from './assets/ranks/platinum.svg';
import { portraitUrl, recoverPortrait, revealPortrait, showCachedPortrait } from './portrait';
import { useChampionCounters, useCounterRequests, type CounterQuery } from './useChampionCounters';
import { readTierSnapshot, tierStorageKey } from './useTierLists';
import { loadTierData, peekTierData, tierCacheKey, useCachedTierQuery } from './api/tierCache';
import { tauriUpdater } from './update/updater';
import { UpdateControl } from './update/UpdateControl';
import type { Updater } from './update/updater';
import waitingEmote from './assets/emote-waiting.png';
import { useAppNotes } from './useAppNotes';

type RiftLane = Exclude<Lane, 'aram'>;

const aramTabs = [
  { id: 'aram', label: '칼바람 나락' },
  { id: 'mayhem', label: '아수라장' },
] as const;
type AramTab = (typeof aramTabs)[number]['id'];

const lanes: { id: RiftLane; label: string; icon: string }[] = [
  { id: 'top', label: '탑', icon: topIcon },
  { id: 'jungle', label: '정글', icon: jungleIcon },
  { id: 'mid', label: '미드', icon: midIcon },
  { id: 'bottom', label: '바텀', icon: bottomIcon },
  { id: 'support', label: '서폿', icon: supportIcon },
];

const tiers = [
  { id: 2, label: '에메랄드+', crest: emeraldCrest },
  { id: 13, label: '다이아+', crest: diamondCrest },
  { id: 3, label: '마스터+', crest: masterCrest },
  { id: 1, label: '브실골플', crest: platinumCrest },
];

const buildCrestUrl = (crest: string) =>
  'https://raw.communitydragon.org/latest/plugins/rcp-fe-lol-static-assets/global/default/images/ranked-mini-crests/' + crest + '.svg';

const optionIcon = (icon: string) => ({ '--option-icon': `url("${icon}")` }) as CSSProperties;

const percent = new Intl.NumberFormat('ko-KR', {
  style: 'percent',
  minimumFractionDigits: 1,
  maximumFractionDigits: 1,
});

function counterPortrait(target: EventTarget | null) {
  return target instanceof Element ? target.closest<HTMLElement>('.counter-portrait') : null;
}

function CounterTooltip({ bodyRef, entries, counters, visible }: {
  bodyRef: RefObject<HTMLTableSectionElement>;
  entries: TierEntry[];
  counters: ReadonlyMap<number, ChampionCounters>;
  visible: boolean;
}) {
  const [hover, setHover] = useState<{
    portrait: HTMLElement;
    name: string;
    tier: string | undefined;
    label: string;
    rate: string;
  } | null>(null);
  const tooltipRef = useRef<HTMLDivElement>(null);

  useLayoutEffect(() => {
    const body = bodyRef.current;
    if (!body || !visible) return;

    function hide() {
      setHover(null);
    }

    function show(portrait: HTMLElement) {
      const { counterName, counterTier, counterLabel, counterRate } = portrait.dataset;
      if (counterName && counterLabel && counterRate) {
        setHover({ portrait, name: counterName, tier: counterTier, label: counterLabel, rate: counterRate });
      }
    }

    function onPointerOver(event: PointerEvent) {
      const portrait = counterPortrait(event.target);
      if (event.pointerType === 'touch' || !portrait || portrait === counterPortrait(event.relatedTarget)) return;
      show(portrait);
    }

    // Keyboard focus only: a click must not leave the tooltip stuck on the portrait.
    function onFocusIn(event: FocusEvent) {
      const portrait = counterPortrait(event.target);
      if (portrait?.matches(':focus-visible')) show(portrait);
    }

    function onPointerOut(event: PointerEvent) {
      const portrait = counterPortrait(event.target);
      if (portrait && portrait !== counterPortrait(event.relatedTarget)) hide();
    }

    function onKeyDown(event: KeyboardEvent) {
      if (event.key === 'Escape') hide();
    }

    function onViewportChange() {
      const focused = document.activeElement;
      setHover((previous) => {
        if (!previous || previous.portrait !== focused || !focused.matches(':focus-visible')) return null;

        const anchor = focused.getBoundingClientRect();
        const { clientWidth, clientHeight } = document.documentElement;
        const scrollArea = focused.closest('.app')?.getBoundingClientRect();
        if (anchor.bottom <= Math.max(0, scrollArea?.top ?? 0) ||
            anchor.top >= Math.min(clientHeight, scrollArea?.bottom ?? clientHeight) ||
            anchor.right <= Math.max(0, scrollArea?.left ?? 0) ||
            anchor.left >= Math.min(clientWidth, scrollArea?.right ?? clientWidth)) return null;

        return { ...previous };
      });
    }

    window.addEventListener('keydown', onKeyDown);
    body.addEventListener('pointerover', onPointerOver);
    body.addEventListener('pointerout', onPointerOut);
    body.addEventListener('focusin', onFocusIn);
    body.addEventListener('focusout', hide);
    window.addEventListener('scroll', onViewportChange, { capture: true, passive: true });
    window.addEventListener('resize', onViewportChange);
    return () => {
      body.removeEventListener('pointerover', onPointerOver);
      body.removeEventListener('pointerout', onPointerOut);
      body.removeEventListener('focusin', onFocusIn);
      body.removeEventListener('focusout', hide);
      window.removeEventListener('scroll', onViewportChange, true);
      window.removeEventListener('resize', onViewportChange);
      window.removeEventListener('keydown', onKeyDown);
    };
  }, [bodyRef, visible]);

  useLayoutEffect(() => {
    setHover(null);
  }, [entries, visible]);

  useLayoutEffect(() => {
    const tooltip = tooltipRef.current;
    if (!hover || !tooltip) return;

    const { portrait, name, tier, label, rate } = hover;
    const { counterName, counterTier, counterLabel, counterRate } = portrait.dataset;
    if (!portrait.isConnected || name !== counterName || tier !== counterTier ||
        label !== counterLabel || rate !== counterRate) {
      setHover(null);
      return;
    }

    const margin = 8;
    const gap = 8;
    const anchor = portrait.getBoundingClientRect();
    const { width, height } = tooltip.getBoundingClientRect();
    const { clientWidth, clientHeight } = document.documentElement;
    const left = (anchor.left + anchor.right - width) / 2;
    const above = anchor.top - height - gap;
    const top = above >= margin ? above : anchor.bottom + gap;

    tooltip.style.left = `${Math.max(margin, Math.min(left, clientWidth - width - margin))}px`;
    tooltip.style.top = `${Math.max(margin, Math.min(top, clientHeight - height - margin))}px`;
  }, [hover, counters]);

  if (!visible || !hover) return null;

  const badge = tierIcons[Number(hover.tier)];
  return createPortal(
    <div ref={tooltipRef} className="counter-tooltip" aria-hidden="true">
      <div className="counter-tooltip-heading">
        {badge && <img src={badge} alt="" width={14} height={16} />}
        <strong>{hover.name}</strong>
      </div>
      <div className="counter-tooltip-stat">
        <span>{hover.label}</span>
        <strong>{hover.rate}</strong>
      </div>
    </div>,
    document.body,
  );
}

const CounterCell = memo(function CounterCell({ matchups, champions, rowName, canOpenBuild }: {
  matchups: ChampionMatchup[] | null | undefined;
  champions: ReadonlyMap<number, TierEntry>;
  rowName: string;
  canOpenBuild: boolean;
}) {
  const Portrait = canOpenBuild ? 'button' : 'span';
  return (
    <td className="counter-column" aria-busy={matchups === null || undefined}>
      <div className="counter-portraits">
        {matchups === null ? [0, 1, 2].map((slot) => (
          <Skeleton key={slot} shape="circle" className="counter-placeholder" />
        )) : matchups?.length ? matchups.map(({ championId, winRate }, index) => {
          const champion = champions.get(championId);
          const name = champion?.name ?? '상대 챔피언';
          const badge = champion && tierIcons[champion.tier];
          const rate = percent.format(winRate);
          const label = `${rowName}의 맞대결 승률`;

          return (
            <Portrait
              key={index}
              type={canOpenBuild ? 'button' : undefined}
              className="portrait-wrap counter-portrait"
              data-counter-id={championId}
              data-counter-name={name}
              data-counter-tier={badge ? champion?.tier : undefined}
              data-counter-label="맞대결 승률"
              data-counter-rate={rate}
            >
              <img
                className="champion-portrait tier-fade"
                src={portraitUrl(championId)}
                alt={`${name}${badge ? `, ${champion?.tier}티어` : ''}, ${label} ${rate}`}
                width={36}
                height={36}
                loading="lazy"
                decoding="async"
                ref={showCachedPortrait}
                onLoad={revealPortrait}
                onError={recoverPortrait}
              />
              {badge && <img className="tier-badge" src={badge} alt="" width={14} height={16} aria-hidden="true" />}
            </Portrait>
          );
        }) : <span className="counter-empty">–</span>}
      </div>
    </td>
  );
});

const TierRow = memo(function TierRow({ tierStart, eager, showCounters, canOpenBuild, matchups, champions, ...entry }: TierEntry & {
  tierStart: boolean;
  eager: boolean;
  showCounters: boolean;
  canOpenBuild: boolean;
  matchups: ChampionCounters | null | undefined;
  champions: ReadonlyMap<number, TierEntry>;
}) {
  const ChampionInfo = canOpenBuild ? 'button' : 'span';
  return (
    <tr className={tierStart ? 'tier-start' : undefined} data-tier={entry.isOp ? 0 : entry.tier} data-champion-id={entry.championId}>
      <RankCell rank={entry.rank} change={entry.rankChange} />
      <th scope="row" className="champion">
        <ChampionInfo className="champion-info" type={canOpenBuild ? 'button' : undefined} data-champion-id={entry.championId}>
          <span className="portrait-wrap">
            <img
              className="champion-portrait tier-fade"
              src={portraitUrl(entry.championId)}
              alt=""
              width={40}
              height={40}
              loading={eager ? 'eager' : 'lazy'}
              decoding="async"
              ref={showCachedPortrait}
              onLoad={revealPortrait}
              onError={recoverPortrait}
            />
            {entry.isOp
              ? <img className="tier-badge" src={opMark} alt="" width={18} height={20} aria-hidden="true" />
              : tierIcons[entry.tier] && <img className="tier-badge" src={tierIcons[entry.tier]} alt="" width={18} height={20} aria-hidden="true" />}
            {entry.isHoney && <img className="honey-mark" src={honeyMark} alt="" width={18} height={18} aria-hidden="true" />}
          </span>
          <span>
            {entry.name}
            <span className="compact-row-label">, {entry.rank}위, {entry.tier}티어{entry.isHoney ? ', 꿀챔' : ''}{entry.isOp ? ', OP' : ''}</span>
          </span>
        </ChampionInfo>
      </th>
      <td className={entry.winRate >= 0.5 ? "rate is-good" : "rate is-bad"}>{percent.format(entry.winRate)}</td>
      <td className="rate">{percent.format(entry.pickRate)}</td>
      <td className="rate">{percent.format(entry.banRate)}</td>
      {showCounters && (
        <>
          <CounterCell canOpenBuild={canOpenBuild} champions={champions} rowName={entry.name} matchups={matchups === null ? null : matchups?.hard} />
        </>
      )}
    </tr>
  );
});

const tierTableColumns = [
  { column: 'rank', label: '#', className: 'wide-column rank' },
  { column: 'champion', label: '챔피언', className: 'champion-head' },
  { column: 'winRate', label: '승률', className: 'rate' },
  { column: 'pickRate', label: '픽률', className: 'rate' },
  { column: 'banRate', label: '밴율', className: 'rate' },
] as const;

type TierSortColumn = Exclude<(typeof tierTableColumns)[number]['column'], 'champion'>;
type TierSort = { column: TierSortColumn; direction: 'ascending' | 'descending' };

const TierTable = memo(function TierTable({
  entries, query, label, lane, counterQuery, requestCounters, visible, onBuildOpen, sort, onSortChange,
}: {
  query: string;
  sort: TierSort;
  onSortChange: (column: TierSortColumn) => void;
  entries: TierEntry[];
  label: string;
  lane: Lane;
  counterQuery: CounterQuery | null;
  requestCounters: ReturnType<typeof useCounterRequests>;
  visible: boolean;
  onBuildOpen?: (champion: Pick<TierEntry, 'championId' | 'name'> & Partial<Pick<TierEntry, 'tier' | 'isOp'>>, button: HTMLButtonElement) => void;
}) {
  const champions = useMemo(() => new Map(entries.map((entry) => [entry.championId, entry])), [entries]);
  const bodyRef = useRef<HTMLTableSectionElement>(null);
  const counters = useChampionCounters(champions, requestCounters, counterQuery, bodyRef, visible);
  const showCounters = lane !== 'aram';
  const sortedEntries = useMemo(() => {
    const { column, direction } = sort;
    const order = direction === 'ascending' ? 1 : -1;
    const needle = searchableName(query);
    return entries.filter((entry) => nameMatches(searchableName(entry.name), needle))
      .sort((a, b) => order * (a[column] - b[column]) || a.rank - b.rank);
  }, [entries, query, sort]);

  return (
    <>
      <table className="tier-results-table" aria-label={label}>
        <thead>
          <tr>
            {tierTableColumns.map(({ column, label, className }) => {
              const direction = sort.column === column ? sort.direction : undefined;
              const header = (
                <TierSortHeader key={column} label={label} className={className} direction={direction}
                  colSpan={column === 'rank' ? 2 : undefined}
                  onSort={() => onSortChange(column === 'champion' ? 'rank' : column)} />
              );
              return header;
            })}
            {showCounters && (
              <>
                <th scope="col" className="counter-column">카운터 챔피언</th>
              </>
            )}
          </tr>
        </thead>
        <tbody ref={bodyRef} onClick={onBuildOpen && ((event) => {
          const { target, currentTarget } = event;
          if (!(target instanceof Element)) return;

          const row = target.closest<HTMLTableRowElement>('tr[data-champion-id]');
          const button = row?.querySelector<HTMLButtonElement>('button[data-champion-id]');
          if (!row || !button || !currentTarget.contains(row)) return;

          // A matchup portrait opens its own champion, which may be missing from this lane's table.
          const portrait = counterPortrait(target);
          const { counterId, counterName } = portrait?.dataset ?? {};
          const champion = counterId && counterName
            ? champions.get(Number(counterId)) ?? { championId: Number(counterId), name: counterName }
            : champions.get(Number(row.dataset.championId));
          // Closing the detail returns focus to whichever control opened it.
          if (champion) onBuildOpen(champion, portrait instanceof HTMLButtonElement ? portrait : button);
        })}>
          {sortedEntries.map((entry, index) => (
            <TierRow
              key={entry.championId}
              {...entry}
              tierStart={index > 0 && sortedEntries[index - 1]?.tier !== entry.tier}
              eager={index < 12}
              showCounters={showCounters}
              canOpenBuild={onBuildOpen !== undefined}
              champions={champions}
              matchups={counterQuery === null ? undefined : counters.get(entry.championId) ?? null}
            />
          ))}
        </tbody>
      </table>
      {sortedEntries.length === 0 && <AugmentEmpty className="search-empty" message="검색 결과가 없습니다." />}
      {showCounters && <CounterTooltip bodyRef={bodyRef} entries={sortedEntries} counters={counters} visible={visible} />}
    </>
  );
});

function TierFilters({ tier, version, versions, onTierChange, onVersionChange }: {
  tier: number;
  version: number | null;
  versions: PatchVersion[] | null;
  onTierChange: (tier: number) => void;
  onVersionChange: (version: number) => void;
}) {
  return (
    <div className="tier-filters">
      <span className="select-box has-icon">
          <img className="select-icon" src={tiers.find(({ id }) => id === tier)?.crest} alt="" width={18} height={18} />
        <select aria-label="티어" value={tier} onChange={(event) => onTierChange(Number(event.target.value))}>
          {tiers.map(({ id, label, crest }) => (
            <option key={id} value={id} className="has-icon" style={optionIcon(crest)}>
              {label}
            </option>
          ))}
        </select>
      </span>
      {versions && versions.length > 0 && (
        <span className="select-box has-icon">
          <svg className="select-icon" viewBox="0 0 24 24" aria-hidden="true">
            <path d="M3 12V4a1 1 0 0 1 1-1h8l9 9-9 9-9-9Z M7.5 7.5h.01" />
          </svg>
          <select
            aria-label="패치"
            value={version ?? ''}
            onChange={(event) => onVersionChange(Number(event.target.value))}
          >
            {versions.map(({ id, label }) => (
              <option key={id} value={id} className="has-icon" style={optionIcon(tagIcon)}>{label}</option>
            ))}
          </select>
        </span>
      )}
    </div>
  );
}

const opggTiers = [
  ['challenger','챌린저'], ['grandmaster','그랜드마스터'], ['master_plus','마스터+'], ['master','마스터'],
  ['diamond_plus','다이아몬드+'], ['diamond','다이아몬드'], ['emerald_plus','에메랄드+'], ['emerald','에메랄드'],
  ['platinum_plus','플래티넘+'], ['platinum','플래티넘'], ['gold_plus','골드+'], ['gold','골드'],
  ['silver','실버'], ['bronze','브론즈'], ['iron','아이언'],
] as const;

const opggCrestUrl = (tier: string) => buildCrestUrl(tier.split('_')[0]!);

function ModeFilters({ query, versions, change }: {
  query: ModeQuery; versions: string[]; change: (next: ModeQuery) => void;
}) {
  const patches = versions.length ? versions : query.patch ? [query.patch] : [];
  return <div className="tier-filters">
    {query.tier && <span className="select-box has-icon">
          <img className="select-icon" src={opggCrestUrl(query.tier)} alt="" width={18} height={18} />
      <select aria-label="티어" value={query.tier} onChange={e => change({ ...query, tier: e.target.value })}>
        {opggTiers.map(([id,label]) => <option key={id} value={id} className="has-icon" style={optionIcon(opggCrestUrl(id))}>{label}</option>)}
      </select></span>}
        <span className="select-box has-icon" data-pending={!patches.length || undefined}><img className="select-icon" src={tagIcon} alt="" width={18} height={18} />
      <select aria-label="패치" disabled={!patches.length} value={query.patch ?? patches[0] ?? ''} onChange={e => change({ ...query, patch: e.target.value })}>
        {!patches.length && <option value="">00.00</option>}
        {patches.map(p => <option key={p} value={p} className="has-icon" style={optionIcon(tagIcon)}>{patchLabel(p)}</option>)}
      </select></span>
  </div>;
}

const lolpsPrefetchLanes = ['top', 'jungle', 'mid', 'bottom', 'support'] as const;
const initialPatchRetryDelay = 1_000;
const maxPatchRetryDelay = 60_000;

function useLolpsList(
  api: TierApi, enabled: boolean, versionsReady: boolean, lane: Lane, tier: number, version: number | null,
  snapshot: ReturnType<typeof readTierSnapshot>,
) {
  const keyFor = useCallback((target: Lane) => tierCacheKey(api, 'lolps', 'tier-list', target, tier, version),
    [api, tier, version]);
  const fetchLane = useCallback(async (target: Lane) => {
    const rows = await api.tierList(target, { tier, version });
    return [...rows].sort((a, b) => a.rank - b.rank);
  }, [api, tier, version]);
  const load = useCallback(() => fetchLane(lane), [fetchLane, lane]);
  const key = keyFor(lane);
  const { data, loading, failed, retry } = useCachedTierQuery(key, load, enabled && versionsReady);
  const lastShown = useRef<{ api: TierApi; lane: Lane; key: string; entries: TierEntry[] }>();
  const lastSaved = useRef(snapshot);

  const previous = lastShown.current;
  // 필터를 바꾸는 동안만 직전 목록을 유지한다. 같은 조건의 캐시가 만료되면 스켈레톤부터 다시 보여 준다.
  const fallback = previous?.api === api && previous.lane === lane && previous.key !== key
    ? previous.entries : undefined;
  const savedRows = snapshot?.tier === tier && snapshot.version === version ? snapshot.lanes[lane] : undefined;
  const entries = enabled ? (failed ? savedRows : data ?? fallback) : undefined;

  useEffect(() => {
    if (data) lastShown.current = { api, lane, key, entries: data };
  }, [api, data, key, lane]);

  useEffect(() => {
    if (!enabled || !versionsReady) return;
    let active = true;
    const targets: Lane[] = [lane, ...lolpsPrefetchLanes.filter((target) => target !== lane)];
    void Promise.allSettled(targets.map((target) => {
      const key = keyFor(target);
      return peekTierData<TierEntry[]>(key)?.data ?? loadTierData(key, () => fetchLane(target));
    })).then(() => {
      if (!active) return;
      const lanes: Partial<Record<Lane, TierEntry[]>> = {};
      for (const target of lolpsPrefetchLanes) {
        const rows = peekTierData<TierEntry[]>(keyFor(target))?.data;
        if (rows) lanes[target] = rows;
      }
      if (Object.keys(lanes).length === 0) return;
      const saved = lastSaved.current;
      if (saved?.tier === tier && saved.version === version
        && lolpsPrefetchLanes.every((target) => saved.lanes[target] === lanes[target])) return;
      const next = { tier, version, lanes };
      try {
        window.localStorage.setItem(tierStorageKey, JSON.stringify(next));
        lastSaved.current = next;
      } catch {
        // The in-memory cache is still available.
      }
    });
    return () => {
      active = false;
    };
  }, [enabled, fetchLane, keyFor, lane, tier, version, versionsReady]);

  return { entries, savedRows, stale: entries !== undefined && data === undefined,
    loading: loading || (enabled && !versionsReady), pending: loading, failed, retry };
}

const autoRuneKey = 'porol.autoRune';
const autoLaunchKey = 'porol.autoLaunch';
const autoItemKey = 'porol.autoItemSet';
const autoSpellKey = 'porol.autoSpell';
const overlayKey = 'porol.overlay.v2';
const skillOverlayKey = 'porol.skillOverlay.v2';
const augmentOverlayKey = 'porol.augmentOverlay';
const autoAcceptKey = 'porol.autoAccept.v2';
const autoAcceptDelayKey = 'porol.autoAcceptDelay';
const autoUpdateKey = 'porol.autoUpdateEnabled';
const flashKeyStorageKey = 'porol.flashKey';

/** 끄면 대기 중인 자동 적용을 취소한다. */
function useAutoApply(key: string, cancel: string | (() => void), api: TierApi, defaultOn = true) {
  const [on, setOn] = useState(() => {
    try {
      const stored = window.localStorage.getItem(key);
      return defaultOn ? stored !== '0' : stored === '1';
    } catch { return defaultOn; }
  });
  const toggle = useCallback(() => {
    setOn(current => {
      const next = !current;
      try { window.localStorage.setItem(key, next ? '1' : '0'); } catch { /* 이번 실행에서만 유지 */ }
      if (!next && api === tauriTierApi && '__TAURI_INTERNALS__' in window) {
        if (typeof cancel === 'string') void invoke(cancel).catch(() => {});
        else cancel();
      }
      return next;
    });
  }, [key, cancel, api]);
  return [on, toggle] as const;
}

export function App({
  api,
  updater = tauriUpdater,
  sourceLabel,
}: { api: TierApi; updater?: Updater; sourceLabel?: string }) {
  const [mode, setMode] = useState<TierMode>('rift');
  const [riftLane, setRiftLane] = useState<RiftLane>('top');
  const [aramTab, setAramTab] = useState<AramTab>('mayhem');
  const [championQuery, setChampionQuery] = useState('');
  const [tierSort, setTierSort] = useState<TierSort>({ column: 'rank', direction: 'ascending' });
  const changeTierSort = useCallback((column: TierSortColumn) => {
    setTierSort((current) => {
      const ascending = current.column === column
        ? current.direction === 'descending'
        : column === 'rank';
      const direction = ascending ? 'ascending' : 'descending';
      return { column, direction };
    });
  }, []);
  const isArena = mode === 'arena';
  const lane = mode === 'aram' ? 'aram' : riftLane;
  const isMayhem = mode === 'aram' && aramTab === 'mayhem';
  const opggMode: OpggMode = isArena ? 'arena' : 'aram';
  const isOpgg = isArena || (mode === 'aram' && !isMayhem);
  const [modeQueries, setModeQueries] = useState<Record<OpggMode, ModeQuery>>({
    arena: { region: 'kr' }, aram: { region: 'kr', tier: 'emerald_plus' },
  });
  const modeQuery = modeQueries[opggMode];
  const loadMode = useCallback(() => api.modeList(opggMode, modeQuery), [api, opggMode, modeQuery]);
  const modeList = useCachedTierQuery(tierCacheKey(api, 'opgg', opggMode, 'list',
    modeQuery.region, modeQuery.tier, modeQuery.patch), loadMode, isOpgg);
  const [confirmedPatches, setConfirmedPatches] = useState<Partial<Record<OpggMode, { api: TierApi; versions: string[]; patch: string }>>>({});
  const loadedList = modeList.data;
  useEffect(() => {
    if (loadedList) setConfirmedPatches(previous => ({
      ...previous, [opggMode]: { api, versions: loadedList.versions, patch: loadedList.patch },
    }));
  }, [api, opggMode, loadedList]);
  const previous = confirmedPatches[opggMode];
  const confirmed = loadedList ?? (previous?.api === api ? previous : undefined);
  const modeVersions = confirmed?.versions ?? [];
  const patch = modeQuery.patch ?? confirmed?.patch;
  const effectiveQuery = useMemo(() => ({ ...modeQuery, patch }), [modeQuery, patch]);
  const modeFilters = <ModeFilters query={effectiveQuery} versions={modeVersions}
    change={next => setModeQueries(current => ({ ...current, [opggMode]: next }))} />;
  // 아레나·칼바람·아수라장 표는 처음 열 때 기다리지 않도록 앱이 뜬 뒤 조용히 미리 받아 둔다(협곡의 라인 미리 받기와 같은 방식).
  useEffect(() => {
    const timer = window.setTimeout(() => {
      const warm = (key: string, load: () => Promise<unknown>) => { void loadTierData(key, load).catch(() => {}); };
      const arenaQuery: ModeQuery = { region: 'kr' };
      const aramQuery: ModeQuery = { region: 'kr', tier: 'emerald_plus' };
      for (const [m, query] of [['arena', arenaQuery], ['aram', aramQuery]] as const) {
        const listKey = (patch?: string) => tierCacheKey(api, 'opgg', m, 'list', query.region, query.tier, patch);
        void loadTierData(listKey(), () => api.modeList(m, query)).then(
          // 화면은 불러온 패치 번호가 붙은 키로도 읽으므로 같은 결과를 그 키에도 넣어 둔다.
          list => { void loadTierData(listKey(list.patch), () => Promise.resolve(list)); },
          () => {},
        );
      }
      warm(tierCacheKey(api, 'opgg', 'mayhem', 'champion', undefined), () => api.mayhemChampions());
      warm(tierCacheKey(api, 'opgg', 'mayhem', 'augment', undefined), () => api.mayhemAugments());
    }, 2000);
    return () => window.clearTimeout(timer);
  }, [api]);
  const [gameData, setGameData] = useState<GameData>();
  const [tier, setTier] = useState<TierId>(2);
  const [patches, setPatches] = useState<{ api: TierApi; versions: PatchVersion[] }>();
  const [patchFailure, setPatchFailure] = useState<TierApi>();
  const versions = patches?.api === api ? patches.versions : null;
  const [selectedVersion, setSelectedVersion] = useState<number | null>(null);
  const [buildSelection, setBuildSelection] = useState<{
    fromLcu?: boolean;
    championId: number;
    name?: string;
    lane: Lane;
    /** 티어표에서 이미 받은 티어·OP 여부. 상세가 로딩 없이 바로 표시한다. */
    tier?: number;
    isOp?: boolean;
  } | null>(null);
  // 빌드 안에서 다른 챔피언으로 건너간 경로. 뒤로 가기는 여기서 하나씩 되돌아간다.
  const buildTrail = useRef<NonNullable<typeof buildSelection>[]>([]);
  // 상세에서 팀원으로 건너간 경로. 뒤로 가기는 여기서 하나씩 되돌아간다.
  const [{ selection: arenaSelection, trail: arenaTrail }, setArenaNavigation] = useState<{
    selection: ModeChampion | null;
    trail: ModeChampion[];
  }>({ selection: null, trail: [] });
  const [mayhemSelection, setMayhemSelection] = useState<MayhemChampionRow | null>(null);
  const [augmentList, setAugmentList] = useState(false);
  const [sidebarPage, setSidebarPage] = useState<'tiers' | 'home' | 'settings' | 'homeArt' | 'team' | 'live' | 'matchSearch' | 'ingame' | 'appNotes'>('home');
  const ingameOpen = sidebarPage === 'ingame';
  const [gameTarget, setGameTarget] = useState<RiotId | null>(null);
  const ingameOpenRef = useRef(false);
  useLayoutEffect(() => { ingameOpenRef.current = ingameOpen; }, [ingameOpen]);
  const [searchedRiotId, setSearchedRiotId] = useState<RiotId>();
  // 전적 검색에서 닉네임을 눌러 건너간 경로. 뒤로 가기는 하나씩 되돌아간다.
  // game이 있으면 그 사람의 인게임 정보에서 건너온 것이라 그 화면으로 돌아간다.
  const [searchTrail, setSearchTrail] = useState<{ id: RiotId; game?: RiotId }[]>([]);
  // 전적 검색에 들어온 화면. 경로가 비면 여기로 돌아간다.
  const [searchOrigin, setSearchOrigin] = useState<'home' | 'ingame'>('home');
  const searchBackRef = useRef<() => void>(() => {});
  searchBackRef.current = () => {
    const last = searchTrail[searchTrail.length - 1];
    if (!last) { openPage(searchOrigin); return; }
    setSearchedRiotId(last.id);
    setSearchTrail(trail => trail.slice(0, -1));
    if (last.game) openInGame(last.game);
  };
  // 다른 사람의 인게임 정보에서 뒤로 가면 들어온 전적 검색으로 돌아간다.
  const gameBackRef = useRef<() => void>(() => {});
  gameBackRef.current = () => { setGameTarget(null); openPage('matchSearch'); };
  const otherGameOpen = ingameOpen && gameTarget !== null;
  // 패치노트의 이동 버튼으로 건너온 화면. 뒤로 가면 패치노트로 돌아간다.
  const [fromNotes, setFromNotes] = useState(false);
  const appNotesInfo = useAppNotes();
  const homeArtBackRef = useRef<() => void>(() => {});
  homeArtBackRef.current = () => { if (sidebarPage === 'homeArt') setSidebarPage('settings'); else openPage('home'); };
  const notesBackRef = useRef<() => void>(() => {});
  notesBackRef.current = () => openPage(sidebarPage === 'appNotes' ? 'home' : 'appNotes');
  useEffect(() => {
    // 위에 빌드가 열려 있으면 마우스 뒤로 가기는 빌드 화면이 처리한다.
    const back = sidebarPage === 'matchSearch' ? searchBackRef : otherGameOpen ? gameBackRef : sidebarPage === 'homeArt' ? homeArtBackRef : sidebarPage === 'tiers' || sidebarPage === 'settings' || sidebarPage === 'team' || sidebarPage === 'live' || sidebarPage === 'ingame' ? homeArtBackRef : sidebarPage === 'appNotes' || fromNotes ? notesBackRef : null;
    if (!back || buildSelection !== null || arenaSelection !== null || mayhemSelection !== null) return;
    const onMouse = (event: MouseEvent) => {
      if (event.button !== 3) return;
      event.preventDefault();
      back.current();
    };
    window.addEventListener('mouseup', onMouse);
    return () => window.removeEventListener('mouseup', onMouse);
  }, [sidebarPage, otherGameOpen, fromNotes, buildSelection, arenaSelection, mayhemSelection]);
  const settingsOpen = sidebarPage === 'settings';
  const homeArtOpen = sidebarPage === 'homeArt';
  const teamOpen = sidebarPage === 'team';
  const [installStarted, setInstallStarted] = useState(false);
  const autoInstallInProgress = useRef(false);
  const onInstallStart = useCallback(() => {
    if (autoInstallInProgress.current) return false;
    setInstallStarted(true);
  }, []);
  const [autoInstalling, setAutoInstalling] = useState(false);
  const [autoUpdate, setAutoUpdate] = useState(() => {
    try { return window.localStorage.getItem(autoUpdateKey) !== '0'; }
    catch { return true; }
  });
  const [autoUpdateOnStartup] = useState(autoUpdate);
  const sharedUpdater = useMemo<Updater>(() => {
    let checking: ReturnType<Updater['check']> | undefined;
    return {
      currentVersion: () => updater.currentVersion(),
      check: () => checking ??= updater.check().finally(() => { checking = undefined; }),
      install: (...args) => updater.install(...args),
    };
  }, [updater]);
  useEffect(() => {
    try { window.localStorage.setItem(autoUpdateKey, autoUpdate ? '1' : '0'); }
    catch { /* 이번 실행에서만 유지 */ }
  }, [autoUpdate]);
  useEffect(() => {
    if (!autoUpdateOnStartup) return;
    let active = true;
    queueMicrotask(async () => {
      if (!active) return;
      const update = await sharedUpdater.check().catch(() => null);
      if (!active || !update || autoInstallInProgress.current) return;
      autoInstallInProgress.current = true;
      setAutoInstalling(true);
      setInstallStarted(true);
      try {
        await sharedUpdater.install(true);
      } catch {
        autoInstallInProgress.current = false;
        setAutoInstalling(false);
      }
    });
    return () => { active = false; };
  }, [autoUpdateOnStartup, sharedUpdater]);
  const [autoLaunch, setAutoLaunch] = useState(() => {
    try { return window.localStorage.getItem(autoLaunchKey) !== '0'; }
    catch { return true; }
  });
  useEffect(() => {
    try { window.localStorage.setItem(autoLaunchKey, autoLaunch ? '1' : '0'); }
    catch { /* 이번 실행에서만 유지 */ }
    if ('__TAURI_INTERNALS__' in window) {
      void invoke('set_auto_launch', { enabled: autoLaunch })
        .catch(() => console.error('자동 열기 설정을 전달하지 못했습니다.'));
    }
  }, [autoLaunch]);
  const [autoAccept, setAutoAccept] = useState(() => {
    try { return window.localStorage.getItem(autoAcceptKey) !== '0'; }
    catch { return true; }
  });
  const [autoAcceptDelay, setAutoAcceptDelay] = useState(() => {
    try {
      const stored = Number(window.localStorage.getItem(autoAcceptDelayKey));
      return Number.isInteger(stored) ? Math.max(0, Math.min(8, stored)) : 0;
    } catch { return 0; }
  });
  useEffect(() => {
    try {
      window.localStorage.setItem(autoAcceptKey, autoAccept ? '1' : '0');
      window.localStorage.setItem(autoAcceptDelayKey, String(autoAcceptDelay));
    } catch { /* 이번 실행에서만 유지 */ }
    if (api === tauriTierApi && '__TAURI_INTERNALS__' in window) {
      void invoke('set_auto_accept', { enabled: autoAccept, delaySecs: autoAcceptDelay })
        .catch(() => console.error('자동 수락 설정을 전달하지 못했습니다.'));
    }
  }, [api, autoAccept, autoAcceptDelay]);
  const [autoRune, toggleAutoRune] = useAutoApply(autoRuneKey, 'cancel_rune_apply', api);
  const activeItemRequest = useRef<ItemSetRequest>();
  const activeSpellRequest = useRef<SpellRequest>();
  const lastItemSetKey = useRef<string>();
  const lastSpellRequest = useRef<SpellRequest>();
  const cancelAutoItem = useCallback(() => {
    lastItemSetKey.current = undefined;
    cancelItemSetApply();
  }, []);
  const cancelAutoSpell = useCallback(() => {
    lastSpellRequest.current = undefined;
    cancelSpellApply();
  }, []);
  const [autoItem, toggleAutoItem] = useAutoApply(autoItemKey, cancelAutoItem, api);
  const [autoSpell, toggleAutoSpell] = useAutoApply(autoSpellKey, cancelAutoSpell, api);
  const [flashKey, setFlashKey] = useState<FlashKey>(() => {
    try { return window.localStorage.getItem(flashKeyStorageKey) === 'D' ? 'D' : 'F'; }
    catch { return 'F'; }
  });
  // 점멸 위치는 처음 한 번만 픽창에서 읽는다. 저장된 값(감지·직접 선택)이 있으면 무시한다.
  const detectFlashKey = useCallback((key: FlashKey) => {
    try {
      if (window.localStorage.getItem(flashKeyStorageKey) !== null) return;
      window.localStorage.setItem(flashKeyStorageKey, key);
    } catch { return; }
    setFlashKey(key);
  }, []);
  const activeLcuPick = useRef<LcuPick>();
  const [pendingPick, setPendingPick] = useState<LcuPick | null>(null);
  const [detailLcuPick, setDetailLcuPick] = useState<LcuPick | null>(null);
  const canAutoApply = api === tauriTierApi && '__TAURI_INTERNALS__' in window;
  const [skillOverlay, setSkillOverlay] = useState(() => {
    try { return window.localStorage.getItem(skillOverlayKey) !== '0'; }
    catch { return true; }
  });
  useEffect(() => {
    try { window.localStorage.setItem(skillOverlayKey, skillOverlay ? '1' : '0'); }
    catch { /* 이번 실행에서만 유지 */ }
  }, [skillOverlay]);
  const [augmentOverlay, setAugmentOverlay] = useState(() => {
    try { return window.localStorage.getItem(augmentOverlayKey) !== '0'; }
    catch { return true; }
  });
  useEffect(() => {
    try { window.localStorage.setItem(augmentOverlayKey, augmentOverlay ? '1' : '0'); }
    catch { /* 이번 실행에서만 유지 */ }
  }, [augmentOverlay]);
  // 오버레이 전체 스위치가 꺼져 있으면 개별 기능은 선택값만 남기고 표시하지 않는다.
  const [overlayEnabled, setOverlayEnabled] = useState(() => {
    try { return window.localStorage.getItem(overlayKey) !== '0'; }
    catch { return true; }
  });
  useEffect(() => {
    try { window.localStorage.setItem(overlayKey, overlayEnabled ? '1' : '0'); }
    catch { /* 이번 실행에서만 유지 */ }
  }, [overlayEnabled]);
  useEffect(() => {
    if (canAutoApply) void invoke('set_skill_overlay_enabled', { enabled: overlayEnabled && skillOverlay }).catch(() => {});
  }, [canAutoApply, overlayEnabled, skillOverlay]);

  useEffect(() => {
    if (canAutoApply) invoke('set_augment_overlay_enabled', { enabled: overlayEnabled && augmentOverlay }).catch(() => {});
  }, [canAutoApply, overlayEnabled, augmentOverlay]);

  const submitItemRequest = useCallback((request: ItemSetRequest) => {
    const pick = activeLcuPick.current;
    if (!canAutoApply || pick?.championId !== request.championId) return;
    activeItemRequest.current = request;
    if (!autoItem) return;
    const key = JSON.stringify(request);
    if (lastItemSetKey.current === key) return;
    lastItemSetKey.current = key;
    applyItemSetRequest(request, pick.mode);
  }, [autoItem, canAutoApply]);

  const submitSpellRequest = useCallback((request: SpellRequest) => {
    if (!canAutoApply || activeLcuPick.current?.championId !== request.championId) return;
    activeSpellRequest.current = request;
    if (!autoSpell) return;
    const previous = lastSpellRequest.current;
    if (previous?.championId === request.championId && previous.flashKey === request.flashKey
      && request.spellIds.every(id => previous.spellIds.includes(id))) return;
    lastSpellRequest.current = request;
    applySpellRequest(request);
  }, [autoSpell, canAutoApply]);

  const submitDetailItems = useCallback((request: ItemSetRequest) => {
    if (activeLcuPick.current === detailLcuPick) submitItemRequest(request);
  }, [detailLcuPick, submitItemRequest]);
  const submitDetailSpell = useCallback((request: SpellRequest) => {
    if (activeLcuPick.current === detailLcuPick) submitSpellRequest(request);
  }, [detailLcuPick, submitSpellRequest]);
  const itemApply = canAutoApply && detailLcuPick && !detailLcuPick.replay ? submitDetailItems : undefined;
  const spellApply = canAutoApply && detailLcuPick && !detailLcuPick.replay ? { flashKey, onSpellRequest: submitDetailSpell } : undefined;
  const submitSkillOrder = useCallback((order: Skill[]) => {
    if (!canAutoApply || !detailLcuPick || activeLcuPick.current !== detailLcuPick) return;
    const { revision, championId, mode } = detailLcuPick;
    void invoke('set_skill_overlay_order', { revision, championId, mode, order }).catch(() => {});
  }, [canAutoApply, detailLcuPick]);

  // 설정 화면에서도 현재 픽에서 확인한 추천을 다시 적용할 수 있다.
  useEffect(() => {
    if (autoItem && activeItemRequest.current) submitItemRequest(activeItemRequest.current);
  }, [autoItem, submitItemRequest]);
  useEffect(() => {
    if (autoSpell && activeSpellRequest.current) submitSpellRequest({ ...activeSpellRequest.current, flashKey });
  }, [autoSpell, flashKey, submitSpellRequest]);

  const selectFlashKey = (key: FlashKey) => {
    setFlashKey(key);
    try { window.localStorage.setItem(flashKeyStorageKey, key); } catch { /* 이번 실행에서만 유지 */ }
  };
  const clearPendingPick = useCallback(() => setPendingPick(null), []);
  const changeAugmentList = useCallback((open: boolean) => {
    setAugmentList(open);
    if (open) setPendingPick(null);
  }, []);
  const detailOpen = buildSelection !== null || arenaSelection !== null || mayhemSelection !== null;
  const mainRef = useRef<HTMLElement>(null);
  const [showScrollTop, setShowScrollTop] = useState(false);
  const panelRef = useRef<HTMLElement>(null);
  const returnPosition = useRef<{
    button: HTMLButtonElement;
    panelLeft: number;
    panelTop: number;
    mainLeft: number;
    mainTop: number;
  }>();
  // 게임 중 상단바로 돌아갈 마지막 픽. 자동 적용에는 쓰지 않는다.
  const gamePick = useRef<LcuPick | undefined>(undefined);
  const receivePick = useCallback((pick: LcuPick) => {
    if (activeLcuPick.current && canAutoApply) {
      cancelAutoItem();
      cancelAutoSpell();
    }
    activeLcuPick.current = pick;
    resetRuneMemory();
    activeItemRequest.current = undefined;
    activeSpellRequest.current = undefined;
    setDetailLcuPick(null);
    returnPosition.current = undefined;
    setSidebarPage('tiers');
    setFromNotes(false);
    setBuildSelection(null);
    setArenaNavigation({ selection: null, trail: [] });
    setMayhemSelection(null);
    setMode(pick.mode === 'mayhem' ? 'aram' : pick.mode);
    if (pick.mode === 'aram' || pick.mode === 'mayhem') setAramTab(pick.mode);
    if (pick.mode === 'rift' && pick.lane) setRiftLane(pick.lane);
    setPendingPick(pick);
  }, [canAutoApply, cancelAutoItem, cancelAutoSpell]);
  const endPick = useCallback(() => {
    gamePick.current = activeLcuPick.current;
    activeLcuPick.current = undefined;
    resetRuneMemory();
    activeItemRequest.current = undefined;
    activeSpellRequest.current = undefined;
    setDetailLcuPick(null);
    if (canAutoApply) {
      void invoke('cancel_rune_apply').catch(() => {});
      cancelAutoItem();
      cancelAutoSpell();
    }
    setPendingPick(null);
    setBuildSelection(current => current?.fromLcu ? { ...current, fromLcu: false } : current);
  }, [canAutoApply, cancelAutoItem, cancelAutoSpell]);
  const startPick = useCallback(() => {
    setSidebarPage(page => page === 'team' ? 'tiers' : page);
  }, []);
  const leaveGame = useCallback(() => { gamePick.current = undefined; }, []);
  const receiveLane = useCallback((lane: RiftLane) => {
    if (activeLcuPick.current) return;
    returnPosition.current = undefined;
    setPendingPick(null);
    setDetailLcuPick(null);
    setBuildSelection(null);
    setArenaNavigation({ selection: null, trail: [] });
    setMayhemSelection(null);
    setSidebarPage('tiers');
    setFromNotes(false);
    setMode('rift');
    setRiftLane(lane);
  }, []);
  const { selecting: champSelecting, locked: champSelectLocked, bench, inGame, redetect } = useLcuChampSelect(
    receivePick, endPick, startPick, leaveGame, receiveLane, detectFlashKey, openGamePick,
  );
  const [redetecting, setRedetecting] = useState(false);
  useEffect(() => {
    if (!redetecting) return;
    const timer = window.setTimeout(() => setRedetecting(false), 2000);
    return () => window.clearTimeout(timer);
  }, [redetecting]);
  const [benchSwapping, setBenchSwapping] = useState(false);
  const [failedBench, setFailedBench] = useState<LcuBench | null>(null);
  const benchSwapPending = useRef(false);
  async function swapBench(championId: number) {
    if (!bench || !champSelecting || benchSwapPending.current) return;
    benchSwapPending.current = true;
    setBenchSwapping(true);
    try {
      await invoke('bench_swap', { championId });
    } catch {
      setFailedBench(bench);
    } finally {
      benchSwapPending.current = false;
      setBenchSwapping(false);
    }
  }
  useEffect(() => {
    const root = document.documentElement;
    if (champSelecting) root.setAttribute('data-champ-select', champSelectLocked ? 'locked' : '');
    else root.removeAttribute('data-champ-select');
  }, [champSelecting, champSelectLocked]);

  const loadMayhem = useCallback(() => api.mayhemChampions(), [api]);
  const { data: mayhemList } = useCachedTierQuery(tierCacheKey(api, 'opgg', 'mayhem', 'champion', undefined),
    loadMayhem, pendingPick?.mode === 'mayhem' || (champSelecting && bench?.mode === 'mayhem'));
  // 대기석 바는 어느 페이지에서나 뜨므로 지금 보는 티어표와 상관없이 칼바람 목록을 읽는다(캐시 키는 티어표와 같다).
  const loadBenchAram = useCallback(() => api.modeList('aram', modeQueries.aram), [api, modeQueries.aram]);
  const { data: benchAramList } = useCachedTierQuery(tierCacheKey(api, 'opgg', 'aram', 'list', modeQueries.aram.region,
    modeQueries.aram.tier, modeQueries.aram.patch), loadBenchAram, champSelecting && bench?.mode === 'aram');
  const [savedTierLists] = useState(() => ({ api, snapshot: readTierSnapshot() }));
  const snapshot = savedTierLists.api === api ? savedTierLists.snapshot : null;
  const versionsRequest = useRef<{ api: TierApi; promise: Promise<PatchVersion[]> }>();
  const retryVersions = useRef<() => void>();
  const version = selectedVersion ?? (versions ? versions[0]?.id ?? null : snapshot?.version ?? null);
  const ownGame = useInGameSnapshot(inGame, null);
  const profileGame = useInGameSnapshot(ingameOpen && gameTarget !== null, gameTarget);
  const shownGame = gameTarget ? profileGame : ownGame;
  const ownGameLoaded = inGame && ownGame.state.status === 'ready';
  useInGameSkillOrder(canAutoApply && inGame, { api, riftLane, tier, version, modeQueries });
  const patchListFailed = versions === null && patchFailure === api;
  const list = useLolpsList(api, mode === 'rift', versions !== null,
    lane, tier, version, snapshot);
  const entries = patchListFailed ? list.savedRows : list.entries;
  const stale = list.stale || (patchListFailed && entries !== undefined);
  const loading = list.loading && !patchListFailed;
  const { pending } = list;
  const failed = patchListFailed || list.failed;
  const retry = patchListFailed ? () => retryVersions.current?.() : list.retry;
  const requestCounters = useCounterRequests(api);
  const counterQuery = useMemo<CounterQuery | null>(() => {
    if (lane === 'aram' || stale) return null;
    return version === null ? null : { lane, tier, version };
  }, [lane, stale, tier, version]);
  const laneLabel = (lane === 'aram' ? aramTabs : lanes).find(({ id }) => id === lane)?.label ?? lane;
  const emptyMessage = lane === 'aram'
    ? '칼바람 나락에 표시할 챔피언이 없습니다.'
    : '이 라인에 표시할 챔피언이 없습니다.';
  const hasRows = entries !== undefined && entries.length > 0;
  const filters = (
    <TierFilters tier={tier} version={version} versions={versions}
      onTierChange={setTier} onVersionChange={setSelectedVersion} />
  );

  const saveReturnPosition = useCallback((button: HTMLButtonElement) => {
    setPendingPick(null);
    setDetailLcuPick(null);
    returnPosition.current = {
      button,
      panelLeft: panelRef.current?.scrollLeft ?? 0,
      panelTop: panelRef.current?.scrollTop ?? 0,
      mainLeft: mainRef.current?.scrollLeft ?? 0,
      mainTop: mainRef.current?.scrollTop ?? 0,
    };
  }, []);

  const openArenaChampion = useCallback((champion: ModeChampion, button: HTMLButtonElement) => {
    saveReturnPosition(button);
    setArenaNavigation(() => ({ selection: champion, trail: [] }));
  }, [saveReturnPosition]);

  const openArenaTeammate = useCallback((champion: ModeChampion) => {
    setArenaNavigation(current => {
      if (current.selection?.id === champion.id) return current;
      return {
        selection: champion,
        trail: current.selection ? [...current.trail, current.selection] : current.trail,
      };
    });
  }, []);

  const openMayhemChampion = useCallback((champion: MayhemChampionRow, button: HTMLButtonElement) => {
    saveReturnPosition(button);
    setMayhemSelection(champion);
  }, [saveReturnPosition]);

  const closeMayhemChampion = useCallback(() => setMayhemSelection(null), []);

  const openBuild = useCallback(({ championId, name, tier, isOp }: Pick<TierEntry, 'championId' | 'name'> & Partial<Pick<TierEntry, 'tier' | 'isOp'>>, button: HTMLButtonElement) => {
    // Dimmed rows belong to the previous filter, so they must not open with the new one.
    if (stale) return;
    saveReturnPosition(button);
    buildTrail.current = [];
    setBuildSelection({ championId, name, lane, tier, isOp });
  }, [lane, stale, saveReturnPosition]);

  const closeArenaChampion = useCallback(() => {
    setArenaNavigation(current => ({
      selection: current.trail.at(-1) ?? null,
      trail: current.trail.slice(0, -1),
    }));
  }, []);
  const leaveArenaChampion = useCallback(() => {
    setArenaNavigation(() => ({ selection: null, trail: [] }));
  }, []);

  useEffect(() => { if (buildSelection === null) buildTrail.current = []; }, [buildSelection]);
  const closeBuild = useCallback(() => {
    const previous = buildTrail.current.pop();
    setBuildSelection(previous ?? null);
  }, []);

  // 홈 패치노트·전적의 챔피언 빌드를 연다. 라인을 모르면 협곡 라인 중 픽률이 가장 높은 라인.
  const homeBuildRequest = useRef(0);
  const openHomeBuild = useCallback(async (championId: number, name: string, button: HTMLButtonElement, lane?: Lane) => {
    const request = ++homeBuildRequest.current;
    const picks = lane ? [] : await Promise.all(lanes.map(async ({ id }) => {
      try {
        const rows = await loadTierData(tierCacheKey(api, 'lolps', 'tier-list', id, tier, version),
          () => api.tierList(id, { tier, version }));
        return { id, rate: rows.find(row => row.championId === championId)?.pickRate ?? -1 };
      } catch {
        return { id, rate: -1 };
      }
    }));
    // 나중 클릭이 있었거나 그사이 화면이 바뀌었으면 열지 않는다.
    if (request !== homeBuildRequest.current || !button.isConnected || !button.offsetParent) return;
    const main = picks.reduce((best, pick) => pick.rate > best.rate ? pick : best, { id: riftLane, rate: -1 });
    saveReturnPosition(button);
    const notes = button.closest('.home-notes-body');
    homeNotesScroll.current = notes ? { element: notes, top: notes.scrollTop } : undefined;
    buildTrail.current = [];
    setBuildSelection({ championId, name, lane: lane ?? main.id });
  }, [api, tier, version, riftLane, saveReturnPosition]);

  function openInGame(target: RiotId | null) {
    setGameTarget(target);
    openPage('ingame');
  }

  function openTeam() {
    openPage('team');
  }

  function openPage(page: 'tiers' | 'home' | 'settings' | 'homeArt' | 'team' | 'live' | 'matchSearch' | 'ingame' | 'appNotes') {
    ingameOpenRef.current = page === 'ingame';
    clearPendingPick();
    returnPosition.current = undefined;
    setBuildSelection(null);
    leaveArenaChampion();
    setMayhemSelection(null);
    setFromNotes(false);
    setSidebarPage(page);
    mainRef.current?.scrollTo({ left: 0, top: 0, behavior: 'instant' });
  }

  function openAppNotes() {
    appNotesInfo.markSeen();
    openPage('appNotes');
  }

  function openFromNotes(place: NotesPlace) {
    goFromNotes(place);
    setFromNotes(true);
  }

  function goFromNotes(place: NotesPlace) {
    if (place === 'ingame') return openInGame(null);
    if (place === 'rift' || place === 'aram') {
      openPage('tiers');
      setMode(place);
      if (place === 'aram') setAramTab(place);
      return;
    }
    // 검색창은 홈에 있다.
    openPage(place === 'search' ? 'home' : place === 'overlay' ? 'settings' : place);
  }

  useLayoutEffect(() => {
    if (teamOpen) mainRef.current?.scrollTo({ left: 0, top: 0, behavior: 'instant' });
  }, [teamOpen]);

  // 사이드바로 페이지가 바뀔 때만 아래에서 살짝 떠오른다. 첫 화면과 상세에서 돌아올 때는 그대로 둔다.
  const pageKey = sidebarPage === 'tiers' ? mode : sidebarPage;
  const shownPage = useRef(pageKey);
  useLayoutEffect(() => {
    if (shownPage.current === pageKey) return;
    shownPage.current = pageKey;
    if (window.matchMedia('(prefers-reduced-motion: reduce)').matches) return;
    mainRef.current?.animate([{ opacity: 0, translate: '0 8px' }, { opacity: 1, translate: '0 0' }], { duration: 160, easing: 'cubic-bezier(.22,1,.36,1)' });
  }, [pageKey]);

  // 전적에서 다른 소환사로 넘어가면 스크롤이 남지 않게 맨 위에서 시작한다.
  const searchedKey = searchedRiotId ? `${searchedRiotId.name}#${searchedRiotId.tag}` : '';
  useLayoutEffect(() => {
    mainRef.current?.scrollTo({ left: 0, top: 0, behavior: 'instant' });
  }, [searchedKey]);

  const homeNotesScroll = useRef<{ element: Element; top: number }>();
  useLayoutEffect(() => {
    if (detailOpen) {
      // 상세는 목록과 같은 스크롤 상자에 그려지므로 목록 위치가 남지 않게 맨 위에서 시작한다.
      panelRef.current?.scrollTo({ left: 0, top: 0, behavior: 'instant' });
      mainRef.current?.scrollTo({ left: 0, top: 0, behavior: 'instant' });
      return;
    }

    const notes = homeNotesScroll.current;
    homeNotesScroll.current = undefined;
    const position = returnPosition.current;
    if (!position) return;
    returnPosition.current = undefined;

    const panel = panelRef.current;
    const button = position.button.isConnected ? position.button : panel?.querySelector<HTMLButtonElement>(
      `button[data-champion-id="${position.button.dataset.championId}"]`,
    );
    (button ?? panel)?.focus({ preventScroll: true });
    panel?.scrollTo({ left: position.panelLeft, top: position.panelTop, behavior: 'instant' });
    mainRef.current?.scrollTo({ left: position.mainLeft, top: position.mainTop, behavior: 'instant' });
    if (notes) notes.element.scrollTop = notes.top;
  }, [detailOpen]);

  // 화면을 그리기 전에 빌드를 열어야 티어표가 스쳐 보이지 않는다.
  useLayoutEffect(() => {
    if (!pendingPick || (activeLcuPick.current !== pendingPick && gamePick.current !== pendingPick)) return;
    const selectingPick = activeLcuPick.current === pendingPick;
    const { mode: target, championId } = pendingPick;
    if (target === 'rift') {
      const tierName = entries?.find(row => row.championId === championId)?.name;
      const name = gameData?.champions[championId]?.name ?? (tierName === `#${championId}` ? undefined : tierName);
      buildTrail.current = [];
      setBuildSelection({ championId, name, lane: pendingPick.lane ?? riftLane, fromLcu: selectingPick });
    } else if (target === 'mayhem') {
      const row = mayhemList?.entries.find(row => row.championId === championId);
      if (!row || !mayhemList) return;
      setMayhemSelection({ ...row, patch: mayhemList.patch });
    } else {
      if (target !== opggMode) return;
      const row = loadedList?.entries.find(row => row.id === championId);
      if (!row) return;
      setArenaNavigation({ selection: row, trail: [] });
    }
    setDetailLcuPick(selectingPick ? pendingPick : null);
    setPendingPick(null);
  }, [pendingPick, entries, gameData, riftLane, mayhemList, loadedList, opggMode]);

  const needsGameData = ingameOpen || homeArtOpen || mode !== 'rift' || (buildSelection !== null && !buildSelection.name) || (champSelecting && !!bench);
  const buildName = buildSelection && (buildSelection.name
    ?? gameData?.champions[buildSelection.championId]?.name
    ?? entries?.find(row => row.championId === buildSelection.championId)?.name);
  useEffect(() => {
    if (!needsGameData || gameData) return;
    let active = true;
    void api.gameData().then(
      (data) => { if (active) setGameData(data); },
      () => {},
    );
    return () => { active = false; };
  }, [api, needsGameData, gameData]);

  useEffect(() => {
    let active = true;
    let timer: number | undefined;
    let retryDelay = initialPatchRetryDelay;
    let retryAfter = 0;
    let running = false;

    function loadVersions() {
      if (!active || running) return;
      window.clearTimeout(timer);
      running = true;
      const request = versionsRequest.current?.api === api ? versionsRequest.current : {
        api, promise: Promise.resolve().then(() => api.versions()),
      };
      versionsRequest.current = request;
      void request.promise.then(
        (versions) => {
          if (active) setPatches({ api, versions });
        },
        () => {
          if (versionsRequest.current === request) versionsRequest.current = undefined;
          if (!active) return;
          running = false;
          setPatchFailure(api);
          retryAfter = performance.now() + initialPatchRetryDelay;
          timer = window.setTimeout(loadVersions, retryDelay);
          retryDelay = Math.min(retryDelay * 2, maxPatchRetryDelay);
        },
      );
    }

    retryVersions.current = () => {
      if (running) return;
      window.clearTimeout(timer);
      timer = window.setTimeout(loadVersions, Math.max(0, retryAfter - performance.now()));
    };
    loadVersions();
    return () => {
      active = false;
      window.clearTimeout(timer);
    };
  }, [api]);

  const modeLabel = mode === 'aram'
    ? aramTabs.find(({ id }) => id === aramTab)!.label
    : isArena ? '아레나' : '소환사의 협곡';
  const listCrumbs = [modeLabel, (isArena || isMayhem) && augmentList ? '증강 티어' : '챔피언 티어'];
  const aramPicker = <div className="tier-filters">
    <span className="select-box has-icon"><img className="select-icon" src={aramIconUrl} alt="" width={18} height={18} />
      <select aria-label="칼바람 하위 모드" value={aramTab}
        onChange={event => { clearPendingPick(); setAramTab(event.target.value === 'aram' ? 'aram' : 'mayhem'); }}>
        {aramTabs.map(({ id, label }) => (
          <option key={id} value={id} className="has-icon"
            style={optionIcon(aramIconUrl)}>{label}</option>
        ))}
      </select></span>
  </div>;
  const modePanel = <Arena key={opggMode} api={api} mode={opggMode} query={effectiveQuery} list={modeList}
    filters={modeFilters} modeTabs={mode === 'aram' ? aramPicker : undefined} onAugmentsChange={changeAugmentList}
    panelRef={panelRef} onOpen={openArenaChampion} />;

  const shownBench = champSelecting && !ingameOpen ? bench : null;

  const canReturnToPick = (champSelecting && activeLcuPick.current !== undefined)
    || (inGame && gamePick.current !== undefined);

  const shownPick = activeLcuPick.current ?? gamePick.current;
  // 게임 중에는 detailLcuPick이 비어 있으므로 열린 챔피언으로 비교한다.
  const shownId = buildSelection?.championId ?? mayhemSelection?.championId ?? arenaSelection?.id;
  const viewingPick = detailOpen && shownPick !== undefined
    && (activeLcuPick.current ? detailLcuPick === shownPick : shownId === shownPick.championId);

  // 게임 중 "다시 감지": 빌드를 보여주기만 하고 룬·스펠·아이템은 적용하지 않는다.
  function openGamePick(pick: LcuPick) {
    gamePick.current = pick;
    if (!ingameOpenRef.current) returnToPick();
  }

  // receivePick과 달리 자동 적용을 취소·초기화하지 않고 화면만 되돌린다.
  function returnToPick() {
    const pick = activeLcuPick.current ?? gamePick.current;
    if (!pick || viewingPick) return;
    if (activeLcuPick.current) keepRunesOnReturn();
    returnPosition.current = undefined;
    setSidebarPage('tiers');
    setFromNotes(false);
    setBuildSelection(null);
    setArenaNavigation({ selection: null, trail: [] });
    setMayhemSelection(null);
    setMode(pick.mode === 'mayhem' ? 'aram' : pick.mode);
    if (pick.mode === 'aram' || pick.mode === 'mayhem') setAramTab(pick.mode);
    if (pick.mode === 'rift' && pick.lane) setRiftLane(pick.lane);
    setDetailLcuPick(null);
    setPendingPick(pick);
  }

  // 상단바 새로고침: 앱을 다시 켠 것처럼 뒤쪽 상태(오버레이·통계 캐시)를 초기화하고 화면을 새로 불러온다.
  // 프로세스를 끄지 않는 이유: tauri dev에서는 앱이 꺼지면 화면을 주는 개발 서버도 같이 꺼진다.
  async function refresh() {
    setRedetecting(true);
    if ('__TAURI_INTERNALS__' in window) await invoke('restart_overlays').catch(() => {});
    window.location.reload();
  }

  return (
    <PickReturnContext.Provider value={{
      go: canReturnToPick ? returnToPick : () => openPage('live'),
      current: viewingPick || sidebarPage === 'live',
      active: canReturnToPick,
    }}>
    <RefreshContext.Provider value={redetecting ? undefined : refresh}>
    <span className="build-sr-only" role="status">{champSelecting ? '챔피언 선택 중' : ''}</span>
    {!detailOpen && <TitleBar onBack={sidebarPage === 'appNotes' ? () => notesBackRef.current() : sidebarPage === 'matchSearch' ? () => searchBackRef.current() : homeArtOpen ? () => setSidebarPage('settings') : otherGameOpen ? () => gameBackRef.current() : fromNotes ? () => notesBackRef.current() : sidebarPage === 'tiers' || sidebarPage === 'settings' || sidebarPage === 'team' || sidebarPage === 'live' || sidebarPage === 'ingame' ? () => openPage('home') : undefined} crumbs={sidebarPage === 'matchSearch' ? [searchOrigin === 'ingame' ? '인게임 정보' : '홈', '전적 검색'] : sidebarPage === 'home' ? ['홈'] : sidebarPage === 'appNotes' ? ['홈', 'PoroL 패치노트'] : settingsOpen ? ['설정'] : homeArtOpen ? ['설정', '홈 화면 일러스트'] : teamOpen ? ['팀 나누기'] : ingameOpen ? (gameTarget ? ['전적 검색', '인게임 정보'] : ['인게임 정보']) : sidebarPage === 'live' ? ['실시간 픽'] : listCrumbs} />}
    {shownBench && (
      <BenchStrip bench={shownBench} aramChampions={shownBench.mode === 'aram' ? benchAramList?.entries : undefined}
        mayhemChampions={mayhemList?.entries} gameData={gameData} swapping={benchSwapping}
        failed={failedBench === shownBench} onSwap={swapBench} />
    )}
    <div className="tier-layout" hidden={detailOpen}>
      {!detailOpen && (
        <Sidebar ownGameLoaded={ownGameLoaded} mode={mode} aramDisabled={false} home={sidebarPage === 'home' || (sidebarPage === 'matchSearch' && searchOrigin === 'home')} onHome={() => openPage('home')}
          team={teamOpen} onTeam={openTeam}
          ingame={ingameOpen || (sidebarPage === 'matchSearch' && searchOrigin === 'ingame')} onInGame={() => openInGame(null)}
          appNotes={sidebarPage === 'appNotes'} appNotesUnread={appNotesInfo.unread} appNotesVersion={appNotesInfo.version} onAppNotes={openAppNotes}
          settings={settingsOpen || homeArtOpen} onSettings={() => { clearPendingPick(); setFromNotes(false); setSidebarPage('settings'); }}
          onModeChange={next => { clearPendingPick(); setFromNotes(false); setSidebarPage('tiers'); setMode(next); }} />
      )}
      <main
        ref={mainRef}
        className={teamOpen ? 'app team-page' : 'app'}
        onScroll={(event) => setShowScrollTop(event.currentTarget.scrollTop > 300)}
      >
        {(settingsOpen || installStarted) && <section hidden={!settingsOpen} className="settings-page" aria-label="설정">
          <h1 className="build-sr-only">설정</h1>
          <div className="settings-column">
            <h2 className="settings-group-title">게임</h2>
            <div className="settings-box">
              <div className="settings-row">
                <div className="settings-text">
                  <span id="auto-rune-label" className="settings-label">자동 룬 설정</span>
                  <span id="auto-rune-desc" className="settings-desc">픽창에서 챔피언을 고르면 빌드 화면의 룬을 롤 클라이언트에 룬 페이지로 바로 적용합니다.</span>
                </div>
                <button type="button" role="switch" className="settings-switch" aria-checked={autoRune}
                  aria-labelledby="auto-rune-label" aria-describedby="auto-rune-desc" onClick={toggleAutoRune}>
                  <span className="settings-switch-thumb" aria-hidden="true" />
                </button>
              </div>
              <div className="settings-row">
                <div className="settings-text">
                  <span id="auto-item-label" className="settings-label">자동 아이템 설정</span>
                  <span id="auto-item-desc" className="settings-desc">협곡·칼바람·아수라장·아레나 픽창에서 챔피언을 고르면 빌드 아이템을 세트로 만듭니다.</span>
                </div>
                <button type="button" role="switch" className="settings-switch" aria-checked={autoItem}
                  aria-labelledby="auto-item-label" aria-describedby="auto-item-desc" onClick={toggleAutoItem}>
                  <span className="settings-switch-thumb" aria-hidden="true" />
                </button>
              </div>
              <div className="settings-row">
                <div className="settings-text">
                  <span id="auto-spell-label" className="settings-label">자동 스펠 설정</span>
                  <span id="auto-spell-desc" className="settings-desc">협곡·칼바람·아수라장 픽창에서 챔피언을 고르면 추천 소환사 주문으로 바꿉니다.</span>
                </div>
                <button type="button" role="switch" className="settings-switch" aria-checked={autoSpell}
                  aria-labelledby="auto-spell-label" aria-describedby="auto-spell-desc" onClick={toggleAutoSpell}>
                  <span className="settings-switch-thumb" aria-hidden="true" />
                </button>
              </div>
              <div className="settings-row settings-row-sub">
                <span className="settings-label">점멸 키</span>
                <div className="lane-picker settings-flash-keys" role="group" aria-label="점멸 키">
                  {(['D', 'F'] as const).map(key => (
                    <button key={key} type="button" aria-pressed={flashKey === key} onClick={() => selectFlashKey(key)}>
                      {key}
                    </button>
                  ))}
                </div>
              </div>
              <div className="settings-row">
                <div className="settings-text">
                  <span id="auto-accept-label" className="settings-label">자동 수락</span>
                  <span id="auto-accept-desc" className="settings-desc">매칭 수락 창이 뜨면 설정한 시간 뒤에 수락합니다.</span>
                </div>
                <button type="button" role="switch" className="settings-switch" aria-checked={autoAccept}
                  aria-labelledby="auto-accept-label" aria-describedby="auto-accept-desc" onClick={() => setAutoAccept(on => !on)}>
                  <span className="settings-switch-thumb" aria-hidden="true" />
                </button>
              </div>
              <div className="settings-row settings-row-sub">
                <span id="auto-accept-delay-label" className="settings-label">수락 지연 시간</span>
                <div className="lane-picker settings-delay" role="group" aria-labelledby="auto-accept-delay-label"
                  data-off={!autoAccept || undefined}>
                  <button type="button" aria-label="수락 지연 1초 줄이기" disabled={!autoAccept || autoAcceptDelay === 0}
                    onClick={() => setAutoAcceptDelay(value => Math.max(0, value - 1))}>−</button>
                  <output>{autoAcceptDelay}초</output>
                  <button type="button" aria-label="수락 지연 1초 늘리기" disabled={!autoAccept || autoAcceptDelay === 8}
                    onClick={() => setAutoAcceptDelay(value => Math.min(8, value + 1))}>+</button>
                </div>
              </div>
            </div>
            <h2 className="settings-group-title">앱</h2>
            <div className="settings-box">
              <div className="settings-row">
                <div className="settings-text">
                  <span id="auto-launch-label" className="settings-label">롤 실행 시 자동 열기</span>
                  <span id="auto-launch-desc" className="settings-desc">PoroL이 트레이에 대기하다가 롤 클라이언트를 실행하면 창을 엽니다.</span>
                </div>
                <button type="button" role="switch" className="settings-switch" aria-checked={autoLaunch}
                  aria-labelledby="auto-launch-label" aria-describedby="auto-launch-desc" onClick={() => setAutoLaunch(on => !on)}>
                  <span className="settings-switch-thumb" aria-hidden="true" />
                </button>
              </div>
              <div className="settings-row">
                <div className="settings-text">
                  <span id="auto-update-label" className="settings-label">자동 업데이트</span>
                  <span id="auto-update-desc" className="settings-desc">앱을 켤 때 새 버전이 있으면 설치하고 다시 시작합니다.</span>
                </div>
                <button type="button" role="switch" className="settings-switch" aria-checked={autoUpdate}
                  aria-labelledby="auto-update-label" aria-describedby="auto-update-desc" onClick={() => setAutoUpdate(on => !on)}>
                  <span className="settings-switch-thumb" aria-hidden="true" />
                </button>
              </div>
              <ItemSetTidy />
              <button type="button" className="settings-row settings-link" onClick={() => setSidebarPage('homeArt')}>
                <span className="settings-text">
                  <span className="settings-label">홈 화면 일러스트</span>
                  <span className="settings-desc">홈 화면에 보일 일러스트를 고릅니다.</span>
                </span>
                <span className="settings-link-arrow" aria-hidden="true">›</span>
              </button>
              <UpdateControl updater={sharedUpdater} onInstallStart={onInstallStart} autoInstalling={autoInstalling} />
            </div>
          </div>
          <div className="settings-column">
            <h2 className="settings-group-title">오버레이</h2>
            <div className="settings-box">
              <div className="settings-row">
                <div className="settings-text">
                  <span id="overlay-label" className="settings-label">오버레이 사용</span>
                  <span id="overlay-desc" className="settings-desc">게임 화면에 스킬 추천과 아수라장 증강 티어를 표시합니다.<br /><span className="settings-notice">전체 화면에서는 작동하지 않습니다. (테두리 없음·창 모드 사용)</span></span>
                </div>
                <button type="button" role="switch" className="settings-switch" aria-checked={overlayEnabled}
                  aria-labelledby="overlay-label" aria-describedby="overlay-desc" onClick={() => setOverlayEnabled(on => !on)}>
                  <span className="settings-switch-thumb" aria-hidden="true" />
                </button>
              </div>
              <div className="settings-row" data-off={overlayEnabled ? undefined : ''}>
                <div className="settings-text">
                  <span id="skill-overlay-label" className="settings-label">스킬 추천</span>
                  <span id="skill-overlay-desc" className="settings-desc">게임 중 스킬 포인트가 있으면 추천 스킬의 + 버튼을 강조합니다.</span>
                </div>
                <button type="button" role="switch" className="settings-switch" aria-checked={skillOverlay} disabled={!overlayEnabled}
                  aria-labelledby="skill-overlay-label" aria-describedby="skill-overlay-desc" onClick={() => setSkillOverlay(on => !on)}>
                  <span className="settings-switch-thumb" aria-hidden="true" />
                </button>
              </div>
              <div className="settings-row" data-off={overlayEnabled ? undefined : ''}>
                <div className="settings-text">
                  <span id="augment-overlay-label" className="settings-label">칼바람 증강 티어</span>
                  <span id="augment-overlay-desc" className="settings-desc">아수라장에서 증강을 고를 때 카드마다 티어를 표시합니다.</span>
                </div>
                <button type="button" role="switch" className="settings-switch" aria-checked={augmentOverlay} disabled={!overlayEnabled}
                  aria-labelledby="augment-overlay-label" aria-describedby="augment-overlay-desc" onClick={() => setAugmentOverlay(on => !on)}>
                  <span className="settings-switch-thumb" aria-hidden="true" />
                </button>
              </div>
            </div>
          </div>
        </section>}
        <TeamBuilder api={api} active={teamOpen && !detailOpen} />
        {homeArtOpen && <HomeArt champions={gameData?.champions} />}
        {sidebarPage === 'appNotes' && <AppNotes onGo={openFromNotes} />}
        {sidebarPage === 'home' && <Home onOpenChampion={openHomeBuild} onSearch={(name, tag) => {
          setSearchOrigin('home');
          setSearchTrail([]);
          setSearchedRiotId({ name, tag });
          openPage('matchSearch');
        }} />}
        {sidebarPage === 'matchSearch' && searchedRiotId && <MatchSearch riotId={searchedRiotId}
          onInGame={openInGame} onOpenChampion={openHomeBuild}
          api={api} gameData={gameData} onBack={() => searchBackRef.current()} onHome={() => openPage('home')}
          onSearch={(name, tag) => {
            if (searchedRiotId && (searchedRiotId.name !== name || searchedRiotId.tag !== tag)) setSearchTrail(trail => [...trail, { id: searchedRiotId }]);
            setSearchedRiotId({ name, tag });
          }} />}
        {ingameOpen && <InGameInfo state={shownGame.state} onRetry={shownGame.retry} redetecting={redetecting} onRedetect={() => {
          setRedetecting(true);
          if (gameTarget) profileGame.retry();
          else redetect();
        }} gameData={gameData} onOpenChampion={openHomeBuild} onSearch={(name, tag) => {
          if (gameTarget && searchedRiotId) {
            setSearchTrail(trail => [...trail, { id: searchedRiotId, game: gameTarget }]);
          } else {
            setSearchOrigin('ingame');
            setSearchTrail([]);
          }
          setGameTarget(null);
          setSearchedRiotId({ name, tag });
          openPage('matchSearch');
        }} />}
        {sidebarPage === 'live' && <section className="live-page" aria-label="실시간 픽">
          <img src={waitingEmote} alt="" width={120} height={120} decoding="async"
            onError={({ currentTarget }) => { currentTarget.hidden = true; }} />
          <h1>챔피언 선택을 감지 중이에요</h1>
          <p>챔피언을 고르면 빌드가 바로 열려요.</p>
          <button type="button" disabled={redetecting} onClick={() => { setRedetecting(true); redetect(); }}>
            <svg viewBox="0 0 24 24" width={14} height={14} fill="none" stroke="currentColor" strokeWidth={2.4}
              strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
              <path d="M21 12a9 9 0 1 1-2.64-6.36L21 8" />
              <path d="M21 3v5h-5" />
            </svg>
            {redetecting ? '확인 중…' : '다시 감지'}
          </button>
        </section>}
        {sidebarPage !== 'tiers' ? null : isArena ? modePanel : <>
        <h1 className="build-sr-only">{isMayhem ? '아수라장 티어표' : '챔피언 티어표'}</h1>

        {mode === 'rift' && <div className="tier-toolbar">
          {mode === 'rift' && <div className="tier-filters">
            {filters}
          </div>}
          <SearchBox label="챔피언 검색" value={championQuery} onChange={(value) => {
            setChampionQuery(value);
            if (panelRef.current) panelRef.current.scrollTop = 0;
          }} />
          {mode === 'rift' ? <div className="lane-picker" role="group" aria-label="라인 선택">
            {lanes.map(({ id, label, icon }) => (
              <button
                key={id}
                type="button"
                aria-label={label}
                aria-pressed={riftLane === id}
                onClick={() => setRiftLane(id)}
              >
                <span className="lane-icon" aria-hidden="true" style={{ maskImage: `url("${icon}")` }} />
              </button>
            ))}
          </div> : null}
        </div>}

        {isMayhem ? <Mayhem api={api} modeTabs={aramPicker} onAugmentsChange={changeAugmentList} panelRef={panelRef} onOpen={openMayhemChampion} /> :isOpgg ? modePanel : <>
        {loading && !hasRows && <p className="build-sr-only" role="status">티어표를 불러오는 중입니다…</p>}
        <section
          key={lane}
          ref={panelRef}
          className="tier-panel"
          data-stale={stale || undefined}
          aria-busy={pending || loading || undefined}
          aria-label={`${laneLabel} 티어표 결과`}
          tabIndex={hasRows ? 0 : undefined}
        >
          {(FORCE_SKELETON || (loading && !hasRows)) && <TierSkeleton columns={[
            ...tierTableColumns.flatMap(({ column, className }) =>
              column === 'rank' ? [className, 'wide-column rank-change-column'] : [className]),
            ...(lane === 'aram' ? [] : ['counter-column']),
          ]} labels={[
            ...tierTableColumns.flatMap(({ column, label }) => column === 'rank' ? [label, undefined] : [label]),
            ...(lane === 'aram' ? [] : ['카운터 챔피언']),
          ]} />}
          {failed && (
            <div className="status">
              <p role="alert">티어표를 불러오지 못했습니다.</p>
              <button className="retry-button" type="button" onClick={retry}>다시 시도</button>
            </div>
          )}
          {!FORCE_SKELETON && entries && (!loading || hasRows) && (
            entries.length > 0
              ? <TierTable
                  key={`${lane}:${counterQuery?.tier}:${counterQuery?.version}`}
                  entries={entries}
                  query={championQuery}
                  sort={tierSort}
                  onSortChange={changeTierSort}
                  label={`${laneLabel} 챔피언 티어표`}
                  lane={lane}
                  counterQuery={counterQuery}
                  requestCounters={requestCounters}
                  visible={!detailOpen}
                  onBuildOpen={openBuild}
                />
              : <p className="status" role="status">{emptyMessage}</p>
          )}
        </section>
        </>}
        </>}
        {showScrollTop && !teamOpen && (
          <button
            type="button"
            className="scroll-top"
            aria-label="맨 위로"
            onClick={() => mainRef.current && scrollToTopQuickly(mainRef.current)}
          >
            <svg viewBox="0 0 24 24" width="18" height="18" aria-hidden="true" fill="none" stroke="currentColor" strokeWidth="1.75" strokeLinecap="round" strokeLinejoin="round">
              <path d="m6 15 6-6 6 6" />
            </svg>
          </button>
        )}
      </main>
    </div>
    {detailOpen && <div className="detail-layout">
    <Sidebar ownGameLoaded={ownGameLoaded} mode={mode} aramDisabled={false} onHome={() => openPage('home')} onTeam={openTeam}
      appNotesUnread={appNotesInfo.unread} appNotesVersion={appNotesInfo.version} onAppNotes={openAppNotes}
      onInGame={() => openInGame(null)} onSettings={() => {
      setBuildSelection(null);
      leaveArenaChampion();
      setMayhemSelection(null);
      setFromNotes(false);
      setSidebarPage('settings');
    }} onModeChange={(next) => {
      setBuildSelection(null);
      leaveArenaChampion();
      setMayhemSelection(null);
      setFromNotes(false);
      setSidebarPage('tiers');
      setMode(next);
    }} />
    {arenaSelection && <ArenaChampion key={`${opggMode}:${arenaSelection.id}`} mode={opggMode} query={effectiveQuery} filters={opggMode === 'arena' || opggMode === 'aram' ? null : modeFilters} api={api} selection={arenaSelection} gameData={gameData} onBack={closeArenaChampion} onHome={leaveArenaChampion} onOpenChampion={openArenaTeammate} champions={modeList.data?.entries}
      onSkillOrder={arenaTrail.length === 0 && detailLcuPick?.mode === opggMode && detailLcuPick.championId === arenaSelection.id ? submitSkillOrder : undefined}
      spellApply={arenaTrail.length === 0 && detailLcuPick?.mode === 'aram' && detailLcuPick.championId === arenaSelection.id ? spellApply : undefined}
      runeApply={autoRune && canAutoApply && arenaTrail.length === 0 && detailLcuPick?.mode === 'aram' && detailLcuPick.championId === arenaSelection.id && !detailLcuPick.replay}
      itemApply={arenaTrail.length === 0 && detailLcuPick?.mode === opggMode && detailLcuPick.championId === arenaSelection.id ? itemApply : undefined} />}
    {mayhemSelection && <MayhemChampion api={api} selection={mayhemSelection} onBack={closeMayhemChampion}
      onSkillOrder={detailLcuPick?.mode === 'mayhem' && detailLcuPick.championId === mayhemSelection.championId ? submitSkillOrder : undefined}
      spellApply={detailLcuPick?.mode === 'mayhem' && detailLcuPick.championId === mayhemSelection.championId ? spellApply : undefined}
      itemApply={detailLcuPick?.mode === 'mayhem' && detailLcuPick.championId === mayhemSelection.championId ? itemApply : undefined} />}
    {buildSelection && (
      <ChampionBuild api={api} selection={{ ...buildSelection, name: buildName ?? `챔피언 ${buildSelection.championId}` }}
        onSkillOrder={buildSelection.fromLcu && detailLcuPick?.mode === 'rift' && detailLcuPick.championId === buildSelection.championId ? submitSkillOrder : undefined}
        lcuApply={(autoRune || itemApply || spellApply) && buildSelection.fromLcu && api === tauriTierApi
          ? {
            championName: buildName && buildName !== `#${buildSelection.championId}` ? buildName : undefined,
            rune: autoRune && !detailLcuPick?.replay,
            item: detailLcuPick?.mode === 'rift' ? itemApply : undefined,
            spell: detailLcuPick?.mode === 'rift' ? spellApply : undefined,
          } : undefined}
        lanes={lanes} tier={tier} version={version} onBack={closeBuild}
        onOpenChampion={(championId, name, lane) => {
          if (buildSelection) buildTrail.current.push({ ...buildSelection, fromLcu: false });
          setBuildSelection({ championId, name, lane });
        }} />
    )}
    </div>}
    </RefreshContext.Provider>
    </PickReturnContext.Provider>
  );
}

/** 맨 위로: 부드럽지만 빠르게(최대 600ms, ease-out). 모션 줄이기 설정이면 즉시 이동. */
function scrollToTopQuickly(element: HTMLElement) {
  const start = element.scrollTop;
  if (start <= 0) return;
  if (window.matchMedia('(prefers-reduced-motion: reduce)').matches) {
    element.scrollTop = 0;
    return;
  }
  const duration = Math.min(600, 320 + start / 25);
  const startedAt = performance.now();
  const step = (now: number) => {
    const progress = Math.min(1, (now - startedAt) / duration);
    const eased = 1 - (1 - progress) ** 3;
    element.scrollTop = start * (1 - eased);
    if (progress < 1) requestAnimationFrame(step);
  };
  requestAnimationFrame(step);
}
