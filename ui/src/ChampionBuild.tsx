import { useGameData } from './itemTooltip';
import { invoke } from '@tauri-apps/api/core';
import { useEffect, useId, useLayoutEffect, useMemo, useRef, useState } from 'react';
import type { CSSProperties, KeyboardEvent, ReactNode } from 'react';
import { createPortal } from 'react-dom';
import type { RunePageData, RuneStat, TierId, GameData, Lane, RiftBuild, RiftRow, RiftOpponent, RiftSynergyGroup, TierApi, TierEntry } from './api/tierApi';
import { Section as BuildSection } from './ChampionDetailScreen';
import { BuildSections, RiftHeaderBuild } from './BuildSections';
import { riftItemSet, type RiftItemSet } from './itemSet';
import { createBoundedCache, tierCacheKey } from './api/tierCache';
import { portraitUrl, recoverPortrait } from './portrait';
import { TitleBar } from './TitleBar';
import { ArenaTierBadge, AugmentTooltip } from './Arena';
import { DetailBuildHeaderSkeleton, DetailSkeletonBox } from './Skeleton';

export { Chevron } from './BuildSections';
const sharePercent = new Intl.NumberFormat('ko-KR', { style: 'percent', maximumFractionDigits: 0 });
const percent = new Intl.NumberFormat('ko-KR', {
  style: 'percent', minimumFractionDigits: 1, maximumFractionDigits: 1,
});
const count = new Intl.NumberFormat('ko-KR');
const synergyScore = new Intl.NumberFormat('ko-KR', { minimumFractionDigits: 2, maximumFractionDigits: 2 });
const buildCache = createBoundedCache(16, 60 * 60 * 1000);
// 능력치 파편 아이콘은 DDragon에 이름으로만 있다(runesReforged에 없음).
const shardIcon = (name: string) =>
  `https://ddragon.leagueoflegends.com/cdn/img/perk-images/StatMods/StatMods${name}Icon.png`;
const shardDescriptions: Record<number, string> = {
  5008: '적응형 능력치 +9 (공격력 +5.4 또는 주문력 +9)',
  5005: '공격 속도 +10%',
  5007: '스킬 가속 +8',
  5010: '이동 속도 +2%',
  5001: '체력 +10~180 (레벨에 비례)',
  5011: '체력 +65',
  5013: '강인함 +10%, 둔화 저항 +10%',
};
const shardRows = [
  [{ id: 5008, label: '적응형', icon: shardIcon('AdaptiveForce') }, { id: 5005, label: '공격 속도', icon: shardIcon('AttackSpeed') }, { id: 5007, label: '스킬 가속', icon: shardIcon('CDRScaling') }],
  [{ id: 5008, label: '적응형', icon: shardIcon('AdaptiveForce') }, { id: 5010, label: '이동 속도', icon: shardIcon('MovementSpeed') }, { id: 5001, label: '성장 체력', icon: shardIcon('HealthPlus') }],
  [{ id: 5011, label: '체력', icon: shardIcon('HealthScaling') }, { id: 5013, label: '강인함·둔화 저항', icon: shardIcon('Tenacity') }, { id: 5001, label: '성장 체력', icon: shardIcon('HealthPlus') }],
];

// 롤 클라이언트의 계열 순서와 계열색(정밀·지배·마법·결의·영감).
const runeStyleColor: Record<number, string> = {
  8000: '#c8aa6e', 8100: '#d44242', 8200: '#9faafc', 8400: '#a1d586', 8300: '#49aab9',
};

type RuneMetrics = Pick<RiftRow, 'winRate' | 'pickRate' | 'games'>;
const runePercent = new Intl.NumberFormat('ko-KR', { style: 'percent', maximumFractionDigits: 2 });
const formatRate = (value: number | null) => value == null ? '—' : runePercent.format(value);
const formatGames = (value: number | null) => value == null ? '—' : `${count.format(value)}게임`;
const formatRuneStats = ({ winRate, pickRate, games }: RuneMetrics) =>
  `승률 ${formatRate(winRate)} · 픽률 ${formatRate(pickRate)} · ${formatGames(games)}`;

type RuneChoice = { selected: boolean; onSelect: () => void };

function RuneTooltip({ name, description, tabTooltipId, className = 'build-asset', choice, children }: {
  name: string; description?: string; tabTooltipId?: string; className?: string; choice?: RuneChoice; children: ReactNode;
}) {
  const id = useId();
  const tooltipId = tabTooltipId ?? id;
  const anchorRef = useRef<HTMLElement | null>(null);
  const tooltipRef = useRef<HTMLSpanElement>(null);
  const [hovered, setHovered] = useState(false);
  const [focused, setFocused] = useState(false);
  const [dismissed, setDismissed] = useState(false);
  const open = (hovered || focused) && !dismissed;

  function showOnFocus(target: HTMLElement) {
    if (target.matches(':focus-visible')) {
      setFocused(true);
      setDismissed(false);
    }
  }

  useLayoutEffect(() => {
    if (!tabTooltipId) return;
    const tab = anchorRef.current?.closest<HTMLButtonElement>('[role="tab"]');
    if (!tab) return;

    const focus = () => showOnFocus(tab);
    const blur = () => setFocused(false);
    if (document.activeElement === tab) focus();
    tab.addEventListener('focus', focus);
    tab.addEventListener('blur', blur);
    return () => {
      tab.removeEventListener('focus', focus);
      tab.removeEventListener('blur', blur);
    };
  }, [tabTooltipId]);

  useLayoutEffect(() => {
    const anchor = anchorRef.current;
    const tooltip = tooltipRef.current;
    if (!open || !anchor || !tooltip) return;

    function position() {
      if (!anchor || !tooltip) return;
      const bounds = anchor.getBoundingClientRect();
      const viewport = document.documentElement;
      const screenTop = anchor.closest('.build-screen')?.getBoundingClientRect().top ?? 0;
      const margin = 8;
      const topEdge = screenTop + margin;
      const bottomEdge = viewport.clientHeight - margin;
      if (bounds.bottom <= screenTop || bounds.top >= viewport.clientHeight) {
        tooltip.style.visibility = 'hidden';
        return;
      }

      tooltip.style.removeProperty('--tooltip-panel-height');
      const { width, height } = tooltip.getBoundingClientRect();
      const above = Math.max(0, bounds.top - topEdge);
      const below = Math.max(0, bottomEdge - bounds.bottom);
      const placeBelow = below >= height || below >= above;
      const available = placeBelow ? below : above;
      const tooltipHeight = Math.min(height, available);
      const left = bounds.left + (bounds.width - width) / 2;

      tooltip.style.setProperty('--tooltip-panel-height', `${tooltipHeight}px`);
      tooltip.style.left = `${Math.max(margin, Math.min(left, viewport.clientWidth - width - margin))}px`;
      tooltip.style.top = `${placeBelow ? bounds.bottom : bounds.top - tooltipHeight}px`;
      tooltip.style.visibility = '';
    }

    function onScroll(event: Event) {
      if (event.target instanceof Node && tooltip?.contains(event.target)) return;
      position();
    }

    function dismiss(event: globalThis.KeyboardEvent) {
      if (event.key === 'Escape' && !event.repeat && !event.isComposing && tooltip?.style.visibility !== 'hidden') {
        event.preventDefault();
        setDismissed(true);
      }
    }

    position();
    window.addEventListener('resize', position);
    window.addEventListener('scroll', onScroll, true);
    window.addEventListener('keydown', dismiss, true);
    return () => {
      window.removeEventListener('resize', position);
      window.removeEventListener('scroll', onScroll, true);
      window.removeEventListener('keydown', dismiss, true);
    };
  }, [open, name, description, choice?.selected]);

  const Trigger = choice ? 'button' : 'span';
  return (
    <Trigger ref={(element) => { anchorRef.current = element; }} className={`${className} build-rune-trigger`}
      type={choice ? 'button' : undefined}
      tabIndex={tabTooltipId || choice ? undefined : 0}
      role={tabTooltipId || choice ? undefined : 'img'}
      aria-pressed={choice?.selected}
      onClick={choice?.onSelect}
      aria-label={tabTooltipId ? undefined : name}
      aria-describedby={!tabTooltipId && description ? tooltipId : undefined}
      onFocus={tabTooltipId ? undefined : ({ currentTarget }) => showOnFocus(currentTarget)}
      onBlur={tabTooltipId ? undefined : () => setFocused(false)}
      onMouseEnter={tabTooltipId ? undefined : () => { setHovered(true); setDismissed(false); }}
      onMouseLeave={() => setHovered(false)}>
      {children}
      {createPortal(
        <span className="build-rune-tooltip" id={tooltipId} ref={tooltipRef} role="tooltip" hidden={!open}
          onClick={(event) => event.stopPropagation()}>
          <span className="build-rune-tooltip-panel">
            <strong aria-hidden="true">{name}</strong>
            {description && <span className="build-rune-tooltip-description">{description}</span>}
          </span>
        </span>,
        document.body,
      )}
    </Trigger>
  );
}

function RuneIcon({ id, data, stats, tabTooltipId, choice }: {
  id: number; data?: GameData; stats?: RuneStat; tabTooltipId?: string; choice?: RuneChoice;
}) {
  const asset = data?.runes[id];
  const name = asset?.name ?? `룬 ${id}`;
  const icon = asset?.icon;
  const [failedIcon, setFailedIcon] = useState<string>();

  const content = icon && failedIcon !== icon
    ? <img src={icon} alt={name} width={36} height={36} decoding="async" onError={() => setFailedIcon(icon)} />
    : <span role="img" aria-label={name}>{id}</span>;

  return (
    <RuneTooltip name={name} description={[asset?.description, stats && formatRuneStats(stats)].filter(Boolean).join('\n')}
      tabTooltipId={tabTooltipId} choice={choice}>
      {content}
    </RuneTooltip>
  );
}

function RuneTree({ data, stats, style, chosen, onSelect, secondary = false, exclude, children }: {
  data?: GameData; stats?: RiftBuild['runeStats']; style: number; chosen: number[]; secondary?: boolean; exclude?: number; children?: ReactNode;
  onSelect: (row: number[], id: number) => void;
}) {
  const trees = data?.runeTrees ?? [];
  const slots = trees.find(({ id }) => id === style)?.slots;
  return (
    <div className="build-rune-tree" style={{ '--tree-color': runeStyleColor[style] ?? 'var(--accent)' } as CSSProperties}>
      <span className="build-rune-path" aria-hidden="true" />
      <h3>{secondary ? '보조' : '핵심 룬'} · {data?.runes[style]?.name ?? style}</h3>
      <div className="build-rune-style-row" aria-hidden="true">
        {trees.map(({ id }) => id).filter((id) => id !== exclude).sort((a, b) => a - b).map((id) => (
          <span key={id} data-selected={id === style} style={{ '--tree-color': runeStyleColor[id] ?? 'var(--accent)' } as CSSProperties}>
            {data?.runes[id]?.icon && <img src={data.runes[id].icon} alt="" width={20} height={20} decoding="async" />}
          </span>
        ))}
      </div>
      {slots ? slots.slice(secondary ? 1 : 0, 4).map((ids, slot) => (
        <ul className={!secondary && slot === 0 ? 'build-rune-slot build-rune-key' : 'build-rune-slot'} key={slot} aria-label={!secondary && slot === 0 ? '핵심 룬' : `룬 슬롯 ${secondary ? slot + 1 : slot}`}>
          {ids.map((id) => {
            const selected = chosen.includes(id);
            return <li key={id} data-selected={selected}>
              <RuneIcon id={id} data={data} stats={stats?.[id]} choice={{ selected, onSelect: () => onSelect(ids, id) }} />
            </li>;
          })}
        </ul>
      )) : (
        <ul className="build-rune-slot" aria-label="선택된 룬">
          {chosen.map((id) => <li key={id} data-selected="true"><RuneIcon id={id} data={data} stats={stats?.[id]} /></li>)}
        </ul>
      )}
      {children}
    </div>
  );
}

function RunePage({ runes, data, stats, onRuneSelect, onShardSelect, primaryFooter }: {
  runes: RunePageData; data?: GameData; stats?: RiftBuild['runeStats']; primaryFooter?: ReactNode;
  onRuneSelect: (tree: 'primary' | 'secondary', row: number[], id: number) => void;
  onShardSelect: (row: number, id: number) => void;
}) {
  return (
    <div className="build-rune-grid">
      <RuneTree data={data} stats={stats} style={runes.primaryStyle} chosen={runes.primary}
        onSelect={(row, id) => onRuneSelect('primary', row, id)}>{primaryFooter}</RuneTree>
      <RuneTree data={data} stats={stats} style={runes.subStyle} chosen={runes.secondary} secondary exclude={runes.primaryStyle}
        onSelect={(row, id) => onRuneSelect('secondary', row, id)}>
        <div className="build-shards" aria-label="능력치 파편">
          {shardRows.map((row, index) => (
            <ul className="build-shard-row" key={index} aria-label={`파편 ${index + 1}행`}>
              {row.map(({ id, label, icon }) => {
                const selected = runes.shards[index] === id;
                return <li key={id} data-selected={selected}>
                  <RuneTooltip name={label} description={shardDescriptions[id]} className="build-shard-trigger"
                    choice={{ selected, onSelect: () => onShardSelect(index, id) }}>
                    <img src={icon} alt="" width={24} height={24} />
                  </RuneTooltip>
                </li>;
              })}
            </ul>
          ))}
        </div>
      </RuneTree>
    </div>
  );
}

type DisplayPage = Omit<RunePageData, 'shards'> & RuneMetrics & { shards?: number[] };
type RuneSelectorBuild = Pick<RiftBuild, 'runes' | 'runePages' | 'shardOptions' | 'runeStats'>;

function groupRunePages(build: RuneSelectorBuild) {
  const pages: DisplayPage[] = build.runePages?.length ? build.runePages
    : build.runes.slice(0, 2).map(page => ({ ...page, games: null }));
  const groups = new Map<string, DisplayPage[]>();
  for (const page of pages) {
    const key = `${page.primary[0]}:${page.subStyle}`;
    const group = groups.get(key);
    if (group) group.push(page);
    else groups.set(key, [page]);
  }
  return Array.from(groups, ([key, pages]) => {
    pages.sort((a, b) => (b.pickRate ?? -1) - (a.pickRate ?? -1));
    const games = pages.every(p => p.games != null) ? pages.reduce((n, p) => n + p.games!, 0) : null;
    const pickRate = pages.every(p => p.pickRate != null) ? pages.reduce((n, p) => n + p.pickRate!, 0) : null;
    const winRate = games ? pages.reduce((n, p) => n + p.winRate! * p.games!, 0) / games
      : pages.length === 1 ? pages[0]!.winRate : null;
    return { key, pages, games, pickRate, winRate };
  }).sort((a, b) => (b.pickRate ?? -1) - (a.pickRate ?? -1)).slice(0, 4);
}

const treeNames: Record<number, string> = { 8000: '정밀', 8100: '지배', 8200: '마법', 8300: '영감', 8400: '결의' };

// 선택 순서를 오래된 룬부터 유지한다. 초기 순서는 추천 페이지의 배열을 따른다.
function selectSecondaryRune(chosen: number[], row: readonly number[], id: number): number[] {
  if (chosen.includes(id)) return chosen;

  const otherRows = chosen.filter(rune => !row.includes(rune));
  return [...otherRows.slice(-1), id];
}

type RuneEdits = { primary?: number[]; secondary?: number[]; shardChoice?: number | number[] };

let runeApplySeq = 0;
let itemSetApplySeq = 0;
let spellApplySeq = 0;

type ItemSetRequest = { championId: number; itemSet: RiftItemSet };
export type FlashKey = 'D' | 'F';
export type SpellRequest = { championId: number; spellIds: [number, number]; flashKey: FlashKey };

export function applySpellRequest(request: SpellRequest) {
  void invoke('apply_summoner_spells', { ...request, seq: ++spellApplySeq }).catch(() => {});
}

function RuneApplication({ name, runes, championId, itemSetRequest, spellRequest, onSpellRequest }: {
  name?: string; runes?: RunePageData; championId?: number; itemSetRequest?: ItemSetRequest; spellRequest?: SpellRequest;
  onSpellRequest?: (request: SpellRequest) => void;
}) {
  const lastSent = useRef<{ key: string }>();
  const lastItemSetSent = useRef<string>();
  const lastSpellsSent = useRef<string>();
  const mounted = useRef(false);
  const [notice, setNotice] = useState('');
  useLayoutEffect(() => {
    mounted.current = true;
    return () => { mounted.current = false; };
  }, []);

  useEffect(() => {
    if (!('__TAURI_INTERNALS__' in window)) return;
    // 아이템 세트는 룬 검증과 무관하게 먼저 보낸다.
    if (itemSetRequest) {
      const key = JSON.stringify(itemSetRequest);
      if (lastItemSetSent.current !== key) {
        lastItemSetSent.current = key;
        void invoke('apply_item_set', { ...itemSetRequest, seq: ++itemSetApplySeq }).catch(() => {});
      }
    } else {
      lastItemSetSent.current = undefined;
    }

    if (spellRequest) {
      const key = JSON.stringify(spellRequest);
      // 다시 불러오는 동안(요청 없음)에는 비우지 않아, 직접 바꾼 스펠을 같은 추천으로 덮지 않는다.
      if (lastSpellsSent.current !== key) {
        lastSpellsSent.current = key;
        onSpellRequest?.(spellRequest);
      }
    }

    // 이름이 없으면 자동 룬 설정이 꺼진 상태다.
    if (!name || !runes || !championId) { lastSent.current = undefined; return; }
    const { primaryStyle, subStyle, primary, secondary, shards } = runes;
    const selectedPerkIds = [...primary, ...secondary, ...shards];
    if (primary.length !== 4 || secondary.length !== 2 || shards.length !== 3
      || ![primaryStyle, subStyle, ...selectedPerkIds].every(id => Number.isInteger(id) && id > 0)
      || !shards.every((id, slot) => shardRows[slot]?.some(choice => choice.id === id))) return;

    const request = { championId, name, primaryStyleId: primaryStyle, subStyleId: subStyle, selectedPerkIds };
    const key = JSON.stringify(request);
    if (lastSent.current?.key === key) return;
    const attempt = { key };
    lastSent.current = attempt;
    void invoke<string | null>('apply_rune_page', { ...request, seq: ++runeApplySeq }).then(removed => {
      if (!mounted.current || lastSent.current !== attempt) return;
      if (removed !== null) setNotice(`룬 페이지가 가득 차 '${removed}'을 지우고 적용했습니다`);
      else setNotice(previous => previous === '룬 페이지가 가득 차 적용 못함' ? '' : previous);
    }, (error: unknown) => {
      if (error === 'Superseded') {
        if (lastSent.current === attempt) lastSent.current = undefined;
        return;
      }
      if (!mounted.current) return;
      if (typeof error === 'object' && error !== null && 'RemovedButFailed' in error
        && typeof error.RemovedButFailed === 'string') {
        setNotice(`룬 페이지가 가득 차 '${error.RemovedButFailed}'을 지웠지만 적용 실패`);
      } else if (lastSent.current === attempt && error === 'PagesFull') {
        setNotice('룬 페이지가 가득 차 적용 못함');
      }
    });
  }, [championId, name, runes, itemSetRequest, spellRequest, onSpellRequest]);
  return notice ? <p className="build-muted" role="status">{notice}</p> : null;
}

export function RuneSelector({ build, data, pageName, championId, itemSetRequest }: {
  build: RuneSelectorBuild; data?: GameData; pageName?: string; championId?: number; itemSetRequest?: ItemSetRequest;
}) {
  const groups = useMemo(() => groupRunePages(build), [build]);
  const [selection, setSelection] = useState<{ groupKey: string; page: number }>();
  const [edits, setEdits] = useState<RuneEdits>({});
  const tabRefs = useRef<(HTMLButtonElement | null)[]>([]);
  const tabsId = useId();
  const group = groups.find(group => group.key === selection?.groupKey) ?? groups[0];
  if (!group) return <BuildSection title="룬 페이지"><p className="build-muted">룬 데이터가 없습니다.</p></BuildSection>;

  const index = selection?.groupKey === group.key && selection.page < group.pages.length ? selection.page : 0;
  const page = group.pages[index]!;
  const options = build.shardOptions?.slice(0, 4) ?? [];
  const summaries = build.runes.filter(r => r.primary[0] === page.primary[0] && r.subStyle === page.subStyle);
  const summary = summaries.find(r => r.primary.join() === page.primary.join() && r.secondary.join() === page.secondary.join())
    ?? summaries[0];
  const recommendedShards = options[0]?.shards ?? page.shards ?? summary?.shards ?? build.runes[0]?.shards ?? [];
  const primary = edits.primary ?? page.primary;
  const secondary = edits.secondary ?? page.secondary;
  const directShards = Array.isArray(edits.shardChoice) ? edits.shardChoice : undefined;
  const selectedShard = typeof edits.shardChoice === 'number' && options[edits.shardChoice] ? edits.shardChoice : 0;
  const shards = directShards ?? options[selectedShard]?.shards ?? recommendedShards;
  const displayed = { ...page, primary, secondary, shards };
  const treeName = (id: number) => data?.runes[id]?.name ?? treeNames[id] ?? String(id);

  function selectPage(groupKey: string, page: number) {
    setSelection({ groupKey, page });
    setEdits({});
  }

  function selectGroup(index: number) {
    const key = groups[index]!.key;
    if (key !== group?.key) selectPage(key, 0);
  }

  function selectRune(tree: 'primary' | 'secondary', row: number[], id: number) {
    setEdits(previous => {
      const chosen = previous[tree] ?? page[tree];
      if (chosen.includes(id)) return previous;
      if (tree === 'secondary') return { ...previous, secondary: selectSecondaryRune(chosen, row, id) };
      const slots = data?.runeTrees?.find(style => style.id === page.primaryStyle)?.slots ?? [];
      const primary = slots.slice(0, 4).flatMap(slot =>
        slot.includes(id) ? [id] : chosen.filter(rune => slot.includes(rune)));
      return { ...previous, primary };
    });
  }

  function selectShard(row: number, id: number) {
    setEdits(previous => {
      const choice = previous.shardChoice;
      const chosen = Array.isArray(choice) ? choice : options[choice ?? 0]?.shards ?? recommendedShards;
      if (chosen[row] === id) return previous;
      const next = [...chosen];
      next[row] = id;
      return { ...previous, shardChoice: next };
    });
  }

  function moveTab(event: KeyboardEvent<HTMLButtonElement>, index: number) {
    let next: number;
    switch (event.key) {
      case 'ArrowRight': next = (index + 1) % groups.length; break;
      case 'ArrowLeft': next = (index + groups.length - 1) % groups.length; break;
      case 'Home': next = 0; break;
      case 'End': next = groups.length - 1; break;
      default: return;
    }
    event.preventDefault();
    selectGroup(next);
    tabRefs.current[next]?.focus();
  }

  return <>
    <div className="build-tabs rift-rune-tabs" role="tablist" aria-label="룬 그룹 선택">
      {groups.map((entry, i) => {
        const first = entry.pages[0]!;
        const keystone = first.primary[0];
        const secondaryIcon = data?.runes[first.subStyle]?.icon;
        return <button type="button" role="tab" key={entry.key} id={`${tabsId}-tab-${i}`}
          ref={el => { tabRefs.current[i] = el; }} aria-selected={entry === group}
          aria-controls={`${tabsId}-panel`} tabIndex={entry === group ? 0 : -1}
          aria-describedby={keystone ? `${tabsId}-rune-${i}` : undefined}
          aria-label={`${treeName(first.primaryStyle)} + ${treeName(first.subStyle)}`}
          onKeyDown={e => moveTab(e, i)} onClick={() => selectGroup(i)}>
          <span className="rift-rune-group-name">
            {keystone && <RuneIcon id={keystone} data={data} stats={build.runeStats?.[keystone]} tabTooltipId={`${tabsId}-rune-${i}`} />}
            {secondaryIcon && <img src={secondaryIcon} width={18} height={18} alt="" />}
          </span>
        </button>;
      })}
    </div>
    <div role="tabpanel" id={`${tabsId}-panel`} aria-labelledby={`${tabsId}-tab-${groups.indexOf(group)}`} tabIndex={0}>
      <section className="build-section" aria-label="룬 페이지">
        <div className="rift-rune-pager">
          <div className="rift-rune-pager-controls">
            <h2>룬</h2>
            <div className="rift-rune-page-picker">
              <button type="button" aria-label="이전 룬 페이지" disabled={index === 0}
                onClick={() => selectPage(group.key, index - 1)}>‹</button>
              <span aria-live="polite"><span className="rift-rune-page-current">{index + 1}</span>/{group.pages.length}</span>
              <button type="button" aria-label="다음 룬 페이지" disabled={index + 1 === group.pages.length}
                onClick={() => selectPage(group.key, index + 1)}>›</button>
            </div>
            <div className="rift-rune-pager-stats">
              <span>픽률 <span className="rift-rune-pager-value">{formatRate(page.pickRate)}</span></span>
            </div>
          </div>
        </div>
        {(pageName || itemSetRequest) && <RuneApplication name={pageName} runes={displayed} championId={championId} itemSetRequest={itemSetRequest} />}
        <RunePage runes={displayed} data={data} stats={build.runeStats}
          onRuneSelect={selectRune} onShardSelect={selectShard}
          primaryFooter={<dl className="rift-rune-stack" aria-label="룬 페이지 통계">
            <div><dt>승률</dt><dd>{formatRate(page.winRate)}</dd></div>
            <div><dt>게임</dt><dd>{page.games == null ? "—" : count.format(page.games)}</dd></div>
          </dl>} />
        {options.length > 0 && <div className="rift-shard-options" role="group" aria-label="능력치 파편 조합">
          {options.map((option, i) => <button type="button" key={option.shards.join('-')} aria-pressed={!directShards && i === selectedShard}
            onClick={() => setEdits(previous => ({ ...previous, shardChoice: i }))}>
            <span>{option.shards.map((id, slot) => {
              const shard = shardRows[slot]?.find(shard => shard.id === id);
              return shard ? <img key={slot} src={shard.icon} alt={shard.label} width={20} height={20} />
                : <span key={slot}>{id}</span>;
            })}</span>
            <span className="rift-shard-stats"><span>픽률 <span className="rift-rune-pager-value">{formatRate(option.pickRate)}</span></span><span>승률 <span className="rift-rune-pager-value">{formatRate(option.winRate)}</span></span></span>
          </button>)}
        </div>}
      </section>
    </div>
  </>;
}

function riftSectionData(build: RiftBuild, gameData?: GameData, spellRows = build.spells) {
  function asset(id: number, kind: 'items' | 'spells') {
    const entry = gameData?.[kind][id];
    return { name: entry?.name ?? String(id), image_url: entry?.icon ?? '' };
  }
  const rows = (list: RiftRow[], kind: 'items' | 'spells') =>
    list.map(({ ids, ...stats }) => ({ ...stats, assets: ids.map(id => asset(id, kind)) }));
  const items = (ids: number[]) => ids.map(id => ({ assets: [asset(id, 'items')] }));
  return {
    coreItems: rows(build.coreItems, 'items'), starterItems: rows(build.starterItems, 'items'),
    core4Items: rows(build.core4Items ?? [], 'items'), core5Items: rows(build.core5Items ?? [], 'items'),
    spells: rows(spellRows, 'spells'), boots: items(build.boots), lastItems: items(build.lastItems),
    skillPriority: build.skillPriority, skillOrder: build.skillOrder, skillBuilds: build.skillBuilds,
  };
}

function RiftSections({ build, gameData }: { build: RiftBuild; gameData?: GameData }) {
  return <BuildSections showEmpty leads={false} gameData={gameData} data={riftSectionData(build, gameData)} />;
}

type MatchupKind = 'weak' | 'strong' | 'synergy';
type MatchupRow = RiftOpponent & { synergy?: number };
type SynergyLane = RiftSynergyGroup['lane'];
type ChampionTiers = Map<number, number>;
const matchupTitles = { weak: '카운터 챔피언', strong: '상대하기 쉬운', synergy: '듀오 시너지' };
const synergyTabs: Partial<Record<Lane, { lane: SynergyLane; label: string }[]>> = {
  jungle: [{ lane: 'mid', label: '미드' }, { lane: 'support', label: '서포터' }],
  support: [{ lane: 'bottom', label: '원딜' }, { lane: 'jungle', label: '정글' }],
};

function toChampionTiers(rows: TierEntry[]): ChampionTiers {
  return new Map(rows.map(({ championId, tier, isOp }) => [championId, isOp ? 0 : tier]));
}

function MatchupGrid({ kind, rows, data, championTiers, controls, loading }: {
  kind: MatchupKind; rows: MatchupRow[]; data?: GameData; championTiers?: ChampionTiers;
  controls?: ReactNode; loading?: boolean;
}) {
  const titleId = useId();
  const isSynergy = kind === 'synergy';
  const sortValue = (row: MatchupRow) => isSynergy ? (row.synergy ?? -1) : row.winRate;
  const direction = kind === 'weak' ? 1 : -1;
  const limit = isSynergy ? 6 : 5;
  const shown = [...rows].sort((a, b) => direction * (sortValue(a) - sortValue(b))).slice(0, limit);
  const showSkeleton = loading && shown.length === 0;

  return (
    <section className="build-matchup">
      <div className="build-matchup-heading">
        <h2 id={titleId}>{matchupTitles[kind]}</h2>
        {controls}
      </div>
      {shown.length > 0 ? (
        <ul className="rift-matchup-grid" aria-labelledby={titleId} role="list">
          {shown.map(({ championId, games, winRate, synergy }) => {
            const name = data?.champions[championId]?.name ?? `챔피언 ${championId}`;
            const tier = championTiers?.get(championId);
            const rate = percent.format(winRate);
            const tip = <span className="mate-tip">
              <span className="mate-tip-name">
                <strong>{name}</strong>
                <small>{games == null ? '—' : count.format(games)} 게임</small>
              </span>
              <span className="mate-tip-stat"><small>승률</small><strong>{rate}</strong></span>
              {isSynergy && <span className="mate-tip-stat">
                <small>시너지</small><strong>{synergy == null ? '—' : synergyScore.format(synergy)}</strong>
              </span>}
            </span>;
            return <li key={championId}>
              <AugmentTooltip anchorClassName="rift-matchup-anchor" text={tip}>
                <span className="portrait-wrap counter-portrait">
                  <img className="champion-portrait" src={portraitUrl(championId)} alt={name} width={46} height={46} loading="lazy"
                    onError={recoverPortrait} />
                  {tier != null && <ArenaTierBadge tier={tier} />}
                </span>
              </AugmentTooltip>
            </li>;
          })}
        </ul>
      ) : showSkeleton ? <>
        <p className="build-sr-only" role="status">불러오는 중입니다…</p>
        <DetailSkeletonBox className="rift-matchup-placeholder" step={3} />
      </> : <p className="rift-matchup-empty">데이터가 없습니다.</p>}
    </section>
  );
}

function SynergyGrid({ lane, groups, data, loadTiers }: {
  lane: Lane; groups?: RiftSynergyGroup[]; data?: GameData;
  loadTiers: (lane: SynergyLane) => Promise<ChampionTiers | undefined>;
}) {
  const [selectedLane, setSelectedLane] = useState<SynergyLane>();
  const [tiersByLane, setTiersByLane] = useState<Partial<Record<SynergyLane, ChampionTiers>>>({});
  const tabs = synergyTabs[lane];
  const activeLane = selectedLane ?? groups?.[0]?.lane ?? tabs?.[0]?.lane;
  const activeGroup = groups?.find(group => group.lane === activeLane);
  useEffect(() => {
    if (!activeGroup) return;
    const { lane } = activeGroup;
    let active = true;
    void loadTiers(lane).then((tiers) => {
      if (active && tiers) setTiersByLane(previous => ({ ...previous, [lane]: tiers }));
    });
    return () => { active = false; };
  }, [activeGroup, loadTiers]);

  return <MatchupGrid kind="synergy" rows={activeGroup?.rows ?? []} data={data} loading={groups === undefined}
    championTiers={activeLane ? tiersByLane[activeLane] : undefined}
    controls={tabs && <div className="build-tabs build-synergy-tabs" role="group" aria-label="듀오 라인 선택">
      {tabs.map(({ lane, label }) => <button key={lane} type="button" aria-pressed={lane === activeLane} disabled={!groups}
        onClick={() => setSelectedLane(lane)}>{label}</button>)}
    </div>} />;
}

type BuildProps = {
  lcuApply?: {
    championName?: string; rune: boolean; item: boolean; spell: boolean; flashKey: FlashKey;
    onSpellRequest: (request: SpellRequest) => void;
  };
  api: TierApi;
  selection: { championId: number; name: string; lane: Lane; tier?: number; isOp?: boolean };
  lanes: readonly { id: Lane; label: string; icon: string }[];
  /** 티어표에서 고른 티어·패치. 상세도 같은 조건으로 조회한다. */
  tier: TierId;
  version: number | null;
  onBack: () => void;
};

export function ChampionBuild(props: BuildProps) {
  const { championId, lane } = props.selection;
  return <ChampionBuildScreen key={`${championId}:${lane}`} {...props} />;
}

function ChampionBuildScreen({ api, selection, lanes, tier, version, onBack, lcuApply }: BuildProps) {
  const { championId, name } = selection;
  const [query, setQuery] = useState({ lane: selection.lane });
  const [result, setResult] = useState<{
    query: typeof query;
    api: TierApi;
    requestKey: string;
    data?: RiftBuild;
    failed?: boolean;
  }>();
  const [laneShares, setLaneShares] = useState<{
    api: TierApi; tier: TierId; version: number | null; lanes: RiftBuild['lanes'];
  }>();
  const requestKey = tierCacheKey(api, championId, query.lane, tier, version ?? undefined);
  const synergyRequest = useMemo(() => ({ lane: query.lane, tier, version: version ?? undefined }), [championId, query.lane, tier, version, api]);
  const [synergy, setSynergy] = useState<{ request: typeof synergyRequest; groups: RiftSynergyGroup[] }>();
  const loadSynergyTiers = useMemo(() => {
    const requests = new Map<SynergyLane, Promise<ChampionTiers | undefined>>();
    return (lane: SynergyLane) => {
      const cached = requests.get(lane);
      if (cached) return cached;
      const request = api.tierList(lane, { tier, version }).then(toChampionTiers, () => undefined);
      requests.set(lane, request);
      return request;
    };
  }, [api, tier, version]);
  const headingRef = useRef<HTMLHeadingElement>(null);
  const onBackRef = useRef(onBack);
  onBackRef.current = onBack;

  useEffect(() => {
    // 마우스 뒤로가기(4번째) 버튼으로 티어표로 돌아간다.
    function handleMouseUp(event: MouseEvent) {
      if (event.button !== 3) return;
      event.preventDefault();
      onBackRef.current();
    }
    function blockDefault(event: MouseEvent) {
      if (event.button === 3) event.preventDefault();
    }
    window.addEventListener('mouseup', handleMouseUp);
    window.addEventListener('mousedown', blockDefault);
    return () => {
      window.removeEventListener('mouseup', handleMouseUp);
      window.removeEventListener('mousedown', blockDefault);
    };
  }, []);
  const assets = useGameData(api);

  useLayoutEffect(() => {
    headingRef.current?.focus({ preventScroll: true });
  }, []);

  useLayoutEffect(() => {
    function onKeyDown(event: globalThis.KeyboardEvent) {
      if (event.key !== 'Escape' || event.defaultPrevented || event.repeat || event.isComposing) return;
      if (event.target instanceof HTMLSelectElement && CSS.supports('selector(:open)') && event.target.matches(':open')) return;
      event.preventDefault();
      onBack();
    }
    window.addEventListener('keydown', onKeyDown);
    return () => window.removeEventListener('keydown', onKeyDown);
  }, [onBack]);

  useLayoutEffect(() => {
    const options = { lane: query.lane, tier, version: version ?? undefined };
    let active = true;
    void buildCache.load(requestKey, () => api.riftBuild(championId, options)).then(
      (data) => {
        if (!active) return;
        setResult({ query, api, requestKey, data });
        setLaneShares({ api, tier, version, lanes: data.lanes });
      },
      () => {
        // 저장해 둔 빌드는 조회에 실패했을 때만 쓴다(먼저 띄웠다가 값이 바뀌지 않게).
        void api.savedRiftBuild(championId, options).catch(() => undefined).then((saved) => {
          if (!active) return;
          setResult((previous) => {
            const kept = previous?.api === api && previous.requestKey === requestKey ? previous.data : undefined;
            return { query, api, requestKey, failed: true, data: kept ?? saved ?? undefined };
          });
          if (saved) setLaneShares({ api, tier, version, lanes: saved.lanes });
        });
      },
    );
    return () => { active = false; };
  }, [api, championId, query, requestKey, tier, version]);

  useEffect(() => {
    let active = true;
    void api.riftSynergy(championId, synergyRequest).then(
      (groups) => { if (active) setSynergy({ request: synergyRequest, groups }); },
      () => { if (active) setSynergy({ request: synergyRequest, groups: [] }); },
    );
    return () => { active = false; };
  }, [api, championId, synergyRequest]);

  const [matchupTiers, setMatchupTiers] = useState<{ requestKey: string; tiers: ChampionTiers }>();
  useEffect(() => {
    const { lane } = query;
    let active = true;
    void api.tierList(lane, { tier, version }).then(
      (rows) => { if (active) setMatchupTiers({ requestKey, tiers: toChampionTiers(rows) }); },
      () => { if (active) setMatchupTiers(undefined); },
    );
    return () => { active = false; };
  }, [api, query, requestKey, tier, version]);
  const opponentTiers = matchupTiers?.requestKey === requestKey ? matchupTiers.tiers : undefined;
  // 티어표에서 넘어온 값으로 조회 전에도 배지를 바로 보여 준다(같은 라인일 때만).
  const onSelectedLane = query.lane === selection.lane;
  const tierFromList = opponentTiers?.get(championId);
  const isOp = tierFromList == null ? onSelectedLane && !!selection.isOp : tierFromList === 0;

  const current = result?.query === query && result.api === api && result.requestKey === requestKey ? result : undefined;
  const cached = buildCache.peek<RiftBuild>(requestKey);
  const data = cached?.data ?? current?.data;
  const championName = lcuApply?.item ? lcuApply.championName : undefined;
  const itemSetRequest = useMemo(() => {
    const itemSet = data && championName ? riftItemSet(data, championName) : undefined;
    return itemSet && { championId, itemSet };
  }, [data, championId, championName]);
  const spellRows = useMemo(() => data?.spells.slice().sort(
    (a, b) => (b.pickRate ?? -1) - (a.pickRate ?? -1),
  ), [data]);
  const flashKey = lcuApply?.spell ? lcuApply.flashKey : undefined;
  const spellRequest = useMemo<SpellRequest | undefined>(() => {
    const ids = spellRows?.[0]?.ids;
    if (!flashKey || ids?.length !== 2) return undefined;
    const [first, second] = ids;
    if (!first || !second || first === second || !ids.every(id => Number.isInteger(id) && id > 0)) return undefined;
    return { championId, spellIds: [first, second], flashKey };
  }, [championId, flashKey, spellRows]);
  const showSkeleton = !current && !data;
  // 오류 화면에서 다시 시도할 때 제목의 포커스를 복원한다.
  const hasData = !!data;
  useLayoutEffect(() => {
    if (hasData && document.activeElement === document.body) headingRef.current?.focus({ preventScroll: true });
  }, [hasData]);
  // 라인을 바꾸면 헤더가 새로 그려질 수 있어 CSS 전환 대신 눌린 버튼에 한 번만 직접 건다.
  const shownLane = useRef(query.lane);
  useLayoutEffect(() => {
    if (shownLane.current === query.lane) return;
    shownLane.current = query.lane;
    const button = document.querySelector('.build-lanes button[aria-pressed="true"]');
    if (!button) return;
    // 시간·곡선은 styles.css의 --select-motion 규격(움직임 줄이기면 0ms).
    const style = getComputedStyle(button);
    const [time, easing] = style.getPropertyValue('--select-motion').trim().split(' ');
    const duration = parseFloat(time ?? '');
    if (!duration) return;
    button.animate?.(
      [{ offset: 0, backgroundColor: '#192030', boxShadow: 'inset 0 -0.125rem 0 transparent' }],
      { duration, easing });
  }, [query.lane]);
  const assetsData = assets.result?.data;
  const shares = data?.lanes ?? (laneShares?.api === api && laneShares.tier === tier && laneShares.version === version
    ? laneShares.lanes : undefined);
  const laneOptions = lanes;

  function refresh() {
    buildCache.invalidate(requestKey);
    setQuery({ lane: query.lane });
  }

  function selectLane(lane: Lane) {
    if (query.lane === lane) return;
    setQuery({ lane });
  }

  const activeLane = lanes.find(({ id }) => id === query.lane);
  const tierNow = data?.tier ?? (onSelectedLane ? selection.tier : undefined);
  const header = (
    <>
      <header className="build-header">
        <span className="portrait-wrap build-portrait champion-detail-portrait"
          data-tier={isOp ? 0 : tierNow || undefined}>
          <img className="champion-portrait" src={portraitUrl(championId)} alt="" width={80} height={80}
            onError={recoverPortrait} />
          {/* 라인별 티어. OP면 OP 마크(0), 값이 없으면 표시하지 않는다 */}
          {(isOp || !!tierNow) && <ArenaTierBadge tier={isOp ? 0 : tierNow!} />}
        </span>
        <div className="build-heading">
          <h1 id="build-heading" ref={headingRef} tabIndex={-1}>
            {name}
            {activeLane && <small className="build-lane-label">{activeLane.label} 빌드</small>}
          </h1>
        </div>
        {/* 라인 선택은 초상화와 같은 줄 오른쪽 끝: 머리글 높이를 늘리지 않는다 */}
        {/* 라인 점유율을 받기 전에는 버튼 수가 정해지지 않아(0.5% 미만 숨김) 자리표시 하나만 둔다 */}
        {showSkeleton && !shares?.length ? (
          <DetailSkeletonBox key="lanes-skeleton" className="build-lanes build-lanes-placeholder" />
        ) : laneOptions.length > 0 && (
          <div key="lanes" className="lane-picker build-lanes" role="group" aria-label="빌드 라인 선택">
            {laneOptions.map(({ id, label, icon }) => {
              const share = shares?.length ? (() => { const ratio = shares.find(({ lane }) => lane === id)?.ratio; return ratio == null || ratio < 0.09 ? '—' : sharePercent.format(ratio); })() : '–';
              const description = shares?.length ? `${label} ${share}` : label;
              return (
                <button key={id} type="button" aria-pressed={query.lane === id} aria-label={description}
                  onClick={() => selectLane(id)}>
                  <span className="lane-icon" aria-hidden="true" style={{ maskImage: `url("${icon}")` }} />
                  <span className="build-lane-share" data-empty={share === '—' || undefined} aria-hidden="true">
                    {share}
                  </span>
                </button>
              );
            })}
          </div>
        )}
      </header>
      {/* 소환사 주문·시작 아이템은 머리글 아래 별도 카드 */}
      {data && <RiftHeaderBuild data={riftSectionData(data, assetsData, spellRows)} gameData={assetsData} />}
      {!data && showSkeleton && <DetailBuildHeaderSkeleton step={1} />}
    </>
  );
  return (
    <>
    <TitleBar onHome={onBack} onBack={onBack} crumbs={[{ label: '소환사의 협곡', onClick: onBack }, name]} />
    {showSkeleton && <p className="build-sr-only" role="status">빌드를 불러오는 중입니다…</p>}
    <main className="app build-screen rift-screen" aria-labelledby="build-heading" aria-busy={!current || undefined}>
      {lcuApply?.spell && <RuneApplication spellRequest={spellRequest} onSpellRequest={lcuApply.onSpellRequest} />}
      {!data && !showSkeleton && header}
      {assets.result?.failed && (
        <div className="build-notice">
          <p role="status">게임 정보를 불러오지 못했습니다.</p>
          <button className="retry-button" type="button" onClick={assets.retry}>다시 시도</button>
        </div>
      )}
      {current?.failed && (
        <div className={data ? "build-notice" : "status"}>
          <p role="alert">빌드를 불러오지 못했습니다.</p>
          <button className="retry-button" type="button" onClick={refresh}>다시 시도</button>
        </div>
      )}
      {(data || showSkeleton) && (
        <div className="build-details build-details-with-aside rift-columns">
          <div className="build-detail-main">
            <div className="rift-first-view">
              {header}
              {data ? <div className="rift-build-box"><RiftSections build={data} gameData={assetsData} /></div>
                : <DetailSkeletonBox className="rift-build-box" step={2} />}
            </div>
          </div>
          <aside className="build-detail-aside" aria-label="추천 룬" aria-hidden={showSkeleton || undefined}>
            {data && (assetsData || assets.result?.failed) ? <RuneSelector key={requestKey} build={data} data={assetsData}
              championId={championId}
              pageName={lcuApply?.rune && lcuApply.championName ? `PoroL ${query.lane === 'bottom' ? 'ADC' : query.lane.toUpperCase()} ${lcuApply.championName}` : undefined}
              itemSetRequest={itemSetRequest} /> : (
              <>
                {!showSkeleton && <p className="build-sr-only" role="status">룬을 불러오는 중입니다…</p>}
                <DetailSkeletonBox className="build-section rift-runes-placeholder" step={3} />
              </>
            )}
          </aside>
        </div>
      )}
      {data && (
        <div className="build-matchups rift-matchups-box" key={query.lane}>
          <MatchupGrid kind="weak" rows={data.weak} data={assetsData} championTiers={opponentTiers} />
          <MatchupGrid kind="strong" rows={data.strong} data={assetsData} championTiers={opponentTiers} />
          <SynergyGrid key={requestKey} lane={query.lane} data={assetsData} loadTiers={loadSynergyTiers}
            groups={synergy?.request === synergyRequest ? synergy.groups : undefined} />
        </div>
      )}
      {showSkeleton && <DetailSkeletonBox className="build-matchups rift-matchups-box" step={3} />}
    </main>
    </>
  );
}
