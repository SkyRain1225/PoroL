import { useGameData } from './itemTooltip';
import { invoke } from '@tauri-apps/api/core';
import { useEffect, useId, useLayoutEffect, useMemo, useRef, useState } from 'react';
import type { CSSProperties, KeyboardEvent, ReactNode } from 'react';
import { createPortal } from 'react-dom';
import type { RunePageData, TierId, GameData, Lane, RiftBuild, RiftRow, RiftOpponent, RiftSynergyGroup, Skill, TierApi, TierEntry } from './api/tierApi';
import { Section as BuildSection } from './ChampionDetailScreen';
import { BuildSections, displayedSkillOrder, RiftHeaderBuild } from './BuildSections';
import { riftItemSet, useItemSetApplication, type ItemSetApplication } from './itemSet';
import { createBoundedCache, tierCacheKey } from './api/tierCache';
import { portraitUrl, recoverPortrait, revealPortrait, showCachedPortrait } from './portrait';
import { TitleBar } from './TitleBar';
import { PatchHistoryDrawer } from './PatchHistory';
import { ArenaTierBadge } from './Arena';
import { DetailBuildHeaderSkeleton, DetailSkeletonBox } from './Skeleton';
import { SpellApplication, type SpellApplyOptions } from './spellApply';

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

function RuneIcon({ id, data, tabTooltipId, choice }: {
  id: number; data?: GameData; tabTooltipId?: string; choice?: RuneChoice;
}) {
  const asset = data?.runes[id];
  const name = asset?.name ?? `룬 ${id}`;
  const icon = asset?.icon;
  const [failedIcon, setFailedIcon] = useState<string>();

  const content = icon && failedIcon !== icon
    ? <img src={icon} alt={name} width={36} height={36} decoding="async" onError={() => setFailedIcon(icon)} />
    : <span role="img" aria-label={name}>{id}</span>;

  return (
    <RuneTooltip name={name} description={asset?.description}
      tabTooltipId={tabTooltipId} choice={choice}>
      {content}
    </RuneTooltip>
  );
}

function RuneTree({ data, style, chosen, onSelect, secondary = false, exclude, children }: {
  data?: GameData; style: number; chosen: number[]; secondary?: boolean; exclude?: number; children?: ReactNode;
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
              <RuneIcon id={id} data={data} choice={{ selected, onSelect: () => onSelect(ids, id) }} />
            </li>;
          })}
        </ul>
      )) : (
        <ul className="build-rune-slot" aria-label="선택된 룬">
          {chosen.map((id) => <li key={id} data-selected="true"><RuneIcon id={id} data={data} /></li>)}
        </ul>
      )}
      {children}
    </div>
  );
}

function RunePage({ runes, data, onRuneSelect, onShardSelect, primaryFooter }: {
  runes: RunePageData; data?: GameData; primaryFooter?: ReactNode;
  onRuneSelect: (tree: 'primary' | 'secondary', row: number[], id: number) => void;
  onShardSelect: (row: number, id: number) => void;
}) {
  return (
    <div className="build-rune-grid">
      <RuneTree data={data} style={runes.primaryStyle} chosen={runes.primary}
        onSelect={(row, id) => onRuneSelect('primary', row, id)}>{primaryFooter}</RuneTree>
      <RuneTree data={data} style={runes.subStyle} chosen={runes.secondary} secondary exclude={runes.primaryStyle}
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
type RuneSelectorBuild = Pick<RiftBuild, 'runes' | 'runePages' | 'shardOptions'>;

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

let runeApplySeq = Date.now();
// 상단바로 돌아온 화면은 이번 픽에서 이미 보낸 룬을 덮어쓰지 않는다.
let runeSent = false;
let runeSkipNext = false;
export function resetRuneMemory() { runeSent = false; runeSkipNext = false; }
export function keepRunesOnReturn() { runeSkipNext = runeSent; }
function RuneApplication({ name, runes, championId }: {
  name?: string; runes?: RunePageData; championId?: number;
}) {
  const lastSent = useRef<{ key: string }>();
  const mounted = useRef(false);
  const [notice, setNotice] = useState('');
  useLayoutEffect(() => {
    mounted.current = true;
    return () => { mounted.current = false; };
  }, []);

  useEffect(() => {
    if (!('__TAURI_INTERNALS__' in window)) return;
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
    if (runeSkipNext) { runeSkipNext = false; return; }
    runeSent = true;
    const seq = ++runeApplySeq;
    void invoke<string | null>('apply_rune_page', { ...request, seq }).then(removed => {
      if (!mounted.current || lastSent.current !== attempt) return;
      if (removed !== null) setNotice(`룬 페이지가 가득 차 '${removed}'을 지우고 적용했습니다`);
      else setNotice(previous => previous === '룬 페이지가 가득 차 적용 못함' ? '' : previous);
    }, (error: unknown) => {
      if (seq === runeApplySeq) runeSent = false;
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
  }, [championId, name, runes]);
  return notice ? <p className="build-muted" role="status">{notice}</p> : null;
}

export function RuneSelector({ build, data, pageName, championId }: {
  build: RuneSelectorBuild; data?: GameData; pageName?: string; championId?: number;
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
            {keystone && <RuneIcon id={keystone} data={data} tabTooltipId={`${tabsId}-rune-${i}`} />}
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
        {pageName && <RuneApplication name={pageName} runes={displayed} championId={championId} />}
        <RunePage runes={displayed} data={data}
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
const matchupTitles = { weak: '카운터 챔피언', strong: '유리한 챔피언', synergy: '듀오 시너지' };
const synergyTabs: Partial<Record<Lane, { lane: SynergyLane; label: string }[]>> = {
  jungle: [{ lane: 'mid', label: '미드' }, { lane: 'support', label: '서포터' }],
  support: [{ lane: 'bottom', label: '원딜' }, { lane: 'jungle', label: '정글' }],
};

function toChampionTiers(rows: TierEntry[]): ChampionTiers {
  return new Map(rows.map(({ championId, tier, isOp }) => [championId, isOp ? 0 : tier]));
}

// Keeps opponents that play the entered lane (present in that lane's tier list).
function laneOpponents(rows: MatchupRow[], tiers?: ChampionTiers) {
  if (!tiers) return [];
  const inLane = rows.filter(row => tiers.has(row.championId));
  return inLane.length > 0 ? inLane : rows;
}

type MatchupSortKey = 'games' | 'winRate' | 'synergy';

function MatchupGrid({ kind, rows, data, championTiers, controls, loading, onOpen, swapKey, swapFrom }: {
  swapKey?: string; swapFrom?: string; kind: MatchupKind; rows: MatchupRow[]; data?: GameData; championTiers?: ChampionTiers;
  controls?: ReactNode; loading?: boolean; onOpen?: (championId: number, name: string) => void;
}) {
  const titleId = useId();
  const isSynergy = kind === 'synergy';
  const [sort, setSort] = useState<{ key: MatchupSortKey; desc: boolean }>();
  const sortValue = (row: MatchupRow) => isSynergy ? (row.synergy ?? -1) : row.winRate;
  const direction = kind === 'weak' ? 1 : -1;
  const sorted = [...rows].sort((a, b) => {
    if (!sort) return direction * (sortValue(a) - sortValue(b));
    const pick = (row: MatchupRow) => sort.key === 'games' ? (row.games ?? -1) : sort.key === 'synergy' ? (row.synergy ?? -1) : row.winRate;
    return (sort.desc ? -1 : 1) * (pick(a) - pick(b));
  });
  const shown = sorted;
  const showSkeleton = loading && shown.length === 0;
  const toggleSort = (key: MatchupSortKey) => setSort(current => ({ key, desc: current?.key === key ? !current.desc : true }));
  const activeKey: MatchupSortKey = sort?.key ?? (isSynergy ? 'synergy' : 'winRate');
  const activeDesc = sort ? sort.desc : direction === -1;
  const sortButton = (key: MatchupSortKey, label: string) => <button type="button" className="rift-matchup-sort" onClick={() => toggleSort(key)}
    aria-label={`${label} 정렬`} data-active={activeKey === key ? "" : undefined}>
    {label}<svg className="rift-matchup-sort-icon" viewBox="0 0 8 12" width="8" height="12" aria-hidden="true">
      <path d="M4 1 7 4.5H1Z" data-on={activeKey === key && !activeDesc ? "" : undefined} />
      <path d="M4 11 1 7.5H7Z" data-on={activeKey === key && activeDesc ? "" : undefined} />
    </svg>
  </button>;

  return (
    <section className="build-matchup">
      <div className="build-matchup-heading">
        <h2 id={titleId}>{matchupTitles[kind]}</h2>
        <div className="rift-matchup-actions">
          {controls}
        </div>
        {shown.length > 0 && <div className="rift-matchup-head" data-synergy={isSynergy ? "" : undefined}>
          {isSynergy && sortButton('synergy', '시너지')}{sortButton('games', '게임수')}{sortButton('winRate', '승률')}
        </div>}
      </div>
      {shown.length > 0 ? (<>
        <ul key={swapKey} className="rift-matchup-grid" data-synergy={isSynergy ? "" : undefined} data-swap={swapKey ? "" : undefined} style={swapFrom ? { "--swap-from": swapFrom } as CSSProperties : undefined} aria-labelledby={titleId} role="list">
          {shown.map(({ championId, games, winRate, synergy }) => {
            const name = data?.champions[championId]?.name ?? `챔피언 ${championId}`;
            const tier = championTiers?.get(championId);
            return <li key={championId}>
              <button type="button" className="rift-matchup-row" onClick={onOpen && (() => onOpen(championId, name))}>
                <span className="rift-matchup-champ">
                  <span className="portrait-wrap counter-portrait">
                    <img className="champion-portrait tier-fade" src={portraitUrl(championId)} alt="" width={46} height={46} loading="lazy"
                      decoding="async" ref={showCachedPortrait} onLoad={revealPortrait} onError={recoverPortrait} />
                    {tier != null && <ArenaTierBadge tier={tier} />}
                  </span>
                  <span className="rift-matchup-name">{name}</span>
                </span>
                {isSynergy && <span className="rift-matchup-synergy" data-win={synergy == null ? undefined : synergy >= 0 ? "high" : "low"}>{synergy == null ? '—' : synergyScore.format(synergy)}</span>}
                <span className="rift-matchup-games">{games == null ? '—' : count.format(games)}</span>
                <span className="rift-matchup-rate" data-win={winRate >= 0.5 ? "high" : "low"}>{percent.format(winRate)}</span>
              </button>
            </li>;
          })}
        </ul>
      </>) : showSkeleton ? <>
        <p className="build-sr-only" role="status">불러오는 중입니다…</p>
        <DetailSkeletonBox className="rift-matchup-placeholder" step={3} />
      </> : <p className="rift-matchup-empty">데이터가 없습니다.</p>}
    </section>
  );
}

function SynergyGrid({ lane, groups, data, loadTiers, onOpen, icons }: {
  icons: readonly { id: Lane; icon: string }[];
  lane: Lane; groups?: RiftSynergyGroup[]; data?: GameData; onOpen?: (championId: number, name: string, lane: Lane) => void;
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
    onOpen={onOpen && activeLane ? (id, name) => onOpen(id, name, activeLane) : undefined}
    championTiers={activeLane ? tiersByLane[activeLane] : undefined}
    swapKey={selectedLane}
    swapFrom={selectedLane ? (tabs?.findIndex(({ lane }) => lane === selectedLane) ? "1rem" : "-1rem") : undefined}
    controls={tabs && <div className="build-tabs build-synergy-tabs" role="group" aria-label="듀오 라인 선택">
      {tabs.map(({ lane, label }) => <button key={lane} type="button" aria-pressed={lane === activeLane} disabled={!groups}
        aria-label={label} onClick={() => setSelectedLane(lane)}>
        <span className="lane-icon" aria-hidden="true" style={{ maskImage: `url("${icons.find(({ id }) => id === lane)?.icon}")` }} />
      </button>)}
    </div>} />;
}

type BuildProps = {
  onSkillOrder?: (order: Skill[]) => void;
  lcuApply?: {
    championName?: string; rune: boolean; item?: ItemSetApplication; spell?: SpellApplyOptions;
  };
  api: TierApi;
  selection: { championId: number; name: string; lane: Lane; tier?: number; isOp?: boolean };
  lanes: readonly { id: Lane; label: string; icon: string }[];
  /** 티어표에서 고른 티어·패치. 상세도 같은 조건으로 조회한다. */
  tier: TierId;
  version: number | null;
  onBack: () => void;
  /** 상대·시너지 챔피언 초상화를 눌렀을 때 그 챔피언의 빌드를 연다. */
  onOpenChampion?: (championId: number, name: string, lane: Lane) => void;
};

export function ChampionBuild(props: BuildProps) {
  const { championId, lane } = props.selection;
  return <ChampionBuildScreen key={`${championId}:${lane}`} {...props} />;
}

function ChampionBuildScreen({ api, selection, lanes, tier, version, onBack, lcuApply, onSkillOrder, onOpenChampion }: BuildProps) {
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
  const [historyOpen, setHistoryOpen] = useState(false);

  useLayoutEffect(() => {
    headingRef.current?.focus({ preventScroll: true });
  }, []);

  useLayoutEffect(() => {
    function onKeyDown(event: globalThis.KeyboardEvent) {
      if (event.key !== 'Escape' || event.defaultPrevented || event.repeat || event.isComposing) return;
      // 패치 내역이 열려 있으면 Esc는 그 창만 닫는다.
      if (document.querySelector('dialog[open]')) return;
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
  const skillOrder = data && displayedSkillOrder(data);
  useEffect(() => {
    if (skillOrder) onSkillOrder?.(skillOrder);
  }, [skillOrder, onSkillOrder]);
  const itemSetName = lcuApply?.item ? lcuApply.championName ?? name : undefined;
  const itemSet = useMemo(() => data && itemSetName ? riftItemSet(data, itemSetName) : undefined, [data, itemSetName]);
  useItemSetApplication(championId, itemSet, lcuApply?.item);
  const spellRows = useMemo(() => data?.spells.slice().sort(
    (a, b) => (b.pickRate ?? -1) - (a.pickRate ?? -1),
  ), [data]);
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
        {/* 오른쪽 묶음: 라인 선택 위, 패치 내역 아래. 둘을 합쳐도 초상화 높이 안이라 머리글은 안 커진다 */}
        <div className="build-header-side">
          {/* 라인 선택 */}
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
          <button className="patch-history-button" type="button" aria-haspopup="dialog"
            onClick={() => setHistoryOpen(true)}>패치 히스토리 ›</button>
        </div>
      </header>
      {/* 소환사 주문·시작 아이템은 머리글 아래 별도 카드 */}
      {data && <RiftHeaderBuild data={riftSectionData(data, assetsData, spellRows)} gameData={assetsData} />}
      {!data && showSkeleton && <DetailBuildHeaderSkeleton step={1} />}
    </>
  );
  return (
    <>
    <TitleBar onBack={onBack} crumbs={[{ label: '소환사의 협곡', onClick: onBack }, name]} />
    {showSkeleton && <p className="build-sr-only" role="status">빌드를 불러오는 중입니다…</p>}
    <main className="app build-screen rift-screen" aria-labelledby="build-heading" aria-busy={!current || undefined}>
      {lcuApply?.spell && <SpellApplication championId={championId} spellIds={spellRows?.[0]?.ids} options={lcuApply.spell} />}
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
              pageName={lcuApply?.rune && lcuApply.championName ? `PoroL ${query.lane === 'bottom' ? 'ADC' : query.lane === 'support' ? 'SUP' : query.lane === 'jungle' ? 'JUG' : query.lane.toUpperCase()} ${lcuApply.championName}` : undefined} /> : (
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
          <MatchupGrid kind="weak" rows={laneOpponents(data.weak, opponentTiers)} loading={!opponentTiers} data={assetsData} championTiers={opponentTiers}
            onOpen={onOpenChampion && ((id, name) => onOpenChampion(id, name, query.lane))} />
          <MatchupGrid kind="strong" rows={laneOpponents(data.strong, opponentTiers)} loading={!opponentTiers} data={assetsData} championTiers={opponentTiers}
            onOpen={onOpenChampion && ((id, name) => onOpenChampion(id, name, query.lane))} />
          <SynergyGrid key={requestKey} icons={lanes} lane={query.lane} data={assetsData} onOpen={onOpenChampion} loadTiers={loadSynergyTiers}
            groups={synergy?.request === synergyRequest ? synergy.groups : undefined} />
        </div>
      )}
      {showSkeleton && <DetailSkeletonBox className="build-matchups rift-matchups-box" step={3} />}
      {historyOpen && <PatchHistoryDrawer api={api} championId={championId} name={name}
        onClose={() => setHistoryOpen(false)} />}
    </main>
    </>
  );
}
