import { useCallback, useDeferredValue, useEffect, useId, useLayoutEffect, memo, useMemo, useRef, useState } from 'react';
import type { CSSProperties, FocusEvent, PointerEvent, ReactNode, RefObject } from 'react';
import { createPortal } from 'react-dom';
import type { ArenaChampionAugment, ModeChampion, ModeList, ModeQuery, OpggMode, TierApi } from './api/tierApi';
// 롤 클라이언트 아이콘(Community Dragon)을 패치 아이콘과 같은 회색으로 바꿔 저장
import augmentIcon from './assets/marks/augment.svg';
import championIcon from './assets/marks/champion.svg';
import tier1 from './assets/marks/tier-1.svg';
import tier2 from './assets/marks/tier-2.svg';
import tier3 from './assets/marks/tier-3.svg';
import tier4 from './assets/marks/tier-4.svg';
import opMark from './assets/marks/tier-op.svg';
import tier5 from './assets/marks/tier-5.svg';
import { loadTierData, peekTierData, tierCacheKey, useCachedTierQuery } from './api/tierCache';
import { MayhemAugment } from './Mayhem';
import { portraitUrl, recoverPortrait, revealPortrait, showCachedPortrait } from './portrait';
import { DetailSkeletonBox, FORCE_SKELETON, Skeleton, TierSkeleton } from './Skeleton';
import emptyEmote from './assets/emote-empty.png';

export const tierIcons: Record<number, string> = { 1: tier1, 2: tier2, 3: tier3, 4: tier4, 5: tier5 };

export const arenaPercent = new Intl.NumberFormat('ko-KR', {
  style: 'percent', minimumFractionDigits: 1, maximumFractionDigits: 2,
});
export const arenaPlacement = new Intl.NumberFormat('ko-KR', {
  minimumFractionDigits: 2, maximumFractionDigits: 2,
});

type SortDirection = 'ascending' | 'descending';

export function winRateClassName(rate: number | null) {
  return rate === null ? 'rate' : rate >= 0.5 ? 'rate is-good' : 'rate is-bad';
}

export function TierSortHeader({ label, className, colSpan, direction, onSort }: {
  label: string;
  className: string;
  colSpan?: number;
  direction?: SortDirection;
  onSort: () => void;
}) {
  return (
    <th scope="col" className={className} colSpan={colSpan} aria-sort={direction}>
      <button type="button" className="tier-sort-button" onClick={onSort}>
        {label}
      </button>
    </th>
  );
}

/** 순위 칸과 그 오른쪽의 이전 패치 대비 변동 칸. 그대로면 회색 -, 값이 없으면 비운다. */
export function RankCell({ rank, change }: { rank: number | string; change: number | null | undefined }) {
  return (
    <>
      <td className="wide-column rank">{rank}</td>
      <td className="wide-column rank-change-column">
        {!!change && (
          <span className="rank-change" data-direction={change > 0 ? 'up' : 'down'}>
            <span aria-hidden="true">{Math.abs(change)}</span>
            <span className="build-sr-only">{`${Math.abs(change)}계단 ${change > 0 ? '상승' : '하락'}`}</span>
          </span>
        )}
        {change === 0 && (
          <span className="rank-change" data-direction="same">
            <span aria-hidden="true">-</span>
            <span className="build-sr-only">변동 없음</span>
          </span>
        )}
      </td>
    </>
  );
}

const augmentIconLabels = new Map([
  ['Augment', '증강'],
  ['AugmentLevel', '증강 레벨'],
  ['cooldown', '재사용 대기시간'],
  ['goldCoins', '골드'],
  ['meleeActive', '근접'],
  ['miniAdaptiveForce', '적응형 능력치'],
  ['OnHit', '적중 시'],
  ['rangedActive', '원거리'],
  ['Reroll', '새로고침'],
  ['scaleAD', '공격력'],
  ['scaleAH', '스킬 가속'],
  ['scaleAP', '주문력'],
  ['scaleAPen', '방어구 관통력'],
  ['scaleArmor', '방어구'],
  ['scaleAS', '공격 속도'],
  ['scaleCooldown', '재사용 대기시간'],
  ['scaleCrit', '치명타 확률'],
  ['scaleCritMult', '치명타 피해량'],
  ['scaleHealShield', '체력 회복 및 보호막 효과'],
  ['scaleHealth', '체력'],
  ['scaleMana', '마나'],
  ['scaleMPen', '마법 관통력'],
  ['scaleMR', '마법 저항력'],
  ['scaleMS', '이동 속도'],
  ['scaleSV', '모든 피해 흡혈'],
  ['scaleTenacity', '강인함'],
  ['SpellcraftBlueShard', '파란 주문제작 파편'],
  ['SpellcraftGreenShard', '초록 주문제작 파편'],
  ['SpellcraftRedShard', '빨간 주문제작 파편'],
  ['StatAnvil', '능력치 모루'],
]);

const descriptionEntities = new Map([
  ['amp', '&'], ['lt', '<'], ['gt', '>'], ['quot', '"'], ['apos', "'"], ['nbsp', ' '],
]);

function arenaDescription(text: string) {
  return text
    .replace(/&(#x[\da-f]+|#\d+|amp|lt|gt|quot|apos|nbsp);/gi, (entity, name: string) => {
      const key = name.toLowerCase();
      if (!key.startsWith('#')) return descriptionEntities.get(key) ?? entity;
      const hex = key.startsWith('#x');
      const code = Number.parseInt(key.slice(hex ? 2 : 1), hex ? 16 : 10);
      return code > 0 && code <= 0x10ffff && (code < 0xd800 || code > 0xdfff)
        ? String.fromCodePoint(code) : entity;
    })
    .replace(/<br\s*\/?\s*>/gi, '\n')
    .replace(/<\/?[a-z][\w:-]*(?:\s[^>]*)?\/?>/gi, '')
    // 원문이 게임 설명창 폭에 맞춰 문장 중간에 넣은 줄바꿈은 잇는다. 빈 줄(문단)과 소제목 줄은 둔다.
    .replace(/(?<=이|가|으면)[ \t]*\n(?!\n)[ \t]*/g, ' ')
    .replace(/%i:([^%]*)%/g, (_token, key: string) => augmentIconLabels.get(key) ?? '')
    .replace(/(?<!\p{N})%[\p{L}_][\p{L}\p{M}\p{N}_]*%|@[\p{L}_][\p{L}\p{M}\p{N}_]*@/gu, '?')
    .trim();
}

type AugmentButton = {
  ariaLabel?: string;
  pressed?: boolean;
  championId?: number;
  onClick: (element: HTMLButtonElement) => void;
};

// 스크롤 중에는 행이 커서 밑으로 지나가며 툴팁이 번쩍이지 않게, 마지막 스크롤 직후 잠깐은 hover를 무시한다.
let lastScrollAt = 0;
if (typeof window !== 'undefined') {
  const markScroll = () => { lastScrollAt = performance.now(); };
  window.addEventListener('scroll', markScroll, { capture: true, passive: true });
  window.addEventListener('wheel', markScroll, { capture: true, passive: true });
}
const recentlyScrolled = () => performance.now() - lastScrollAt < 250;

export function AugmentTooltip({ text, children, button, tabIndex = 0, anchorClassName = 'champion-info', tooltipClassName = 'arena-tooltip', rarity, placement, onClick }: {
  placement?: 'cursor' | 'cursor-above'; onClick?: () => void;
  text: ReactNode | (() => ReactNode); children: ReactNode; tabIndex?: number; button?: AugmentButton; anchorClassName?: string; tooltipClassName?: string;
  rarity?: number;
}) {
  const id = useId();
  const [hover, setHover] = useState(false);
  const [focus, setFocus] = useState(false);
  const anchor = useRef<HTMLElement | null>(null);
  const setAnchor = useCallback((element: HTMLElement | null) => { anchor.current = element; }, []);
  const tooltip = useRef<HTMLSpanElement>(null);
  const pointer = useRef({ x: 0, y: 0 });
  const visible = hover || focus;
  useLayoutEffect(() => {
    if (!visible || !anchor.current || !tooltip.current) return;
    // 앵커가 글자보다 넓으면 data-tooltip-target 위치에 맞춰 띄운다.
    const bounds = (anchor.current.querySelector('[data-tooltip-target]') ?? anchor.current).getBoundingClientRect();
    const { width, height } = tooltip.current.getBoundingClientRect();
    const { clientWidth, clientHeight } = document.documentElement;
    const cursor = placement === 'cursor' || placement === 'cursor-above';
    const top = cursor ? placement === 'cursor-above' ? pointer.current.y - height - 14 : pointer.current.y + 18 : bounds.top >= height + 16 ? bounds.top - height - 8 : bounds.bottom + 8;
    const left = cursor ? pointer.current.x - width / 2 : bounds.left;
    tooltip.current.style.left = `${Math.max(8, Math.min(left, clientWidth - width - 8))}px`;
    tooltip.current.style.top = `${Math.max(8, Math.min(top, clientHeight - height - 8))}px`;
    const dismiss = () => { setHover(false); setFocus(false); };
    function onKeyDown(event: KeyboardEvent) {
      if (event.key !== 'Escape' || event.repeat || event.isComposing) return;
      event.preventDefault();
      dismiss();
    }
    window.addEventListener('scroll', dismiss, true);
    window.addEventListener('resize', dismiss);
    window.addEventListener('keydown', onKeyDown, true);
    return () => {
      window.removeEventListener('scroll', dismiss, true);
      window.removeEventListener('resize', dismiss);
      window.removeEventListener('keydown', onKeyDown, true);
    };
  }, [visible, text, placement]);

  const anchorProps = {
    className: anchorClassName,
    'data-rarity': rarity,
    ref: setAnchor,
    'aria-describedby': visible ? id : undefined,
    onPointerEnter: (event: PointerEvent) => { pointer.current = { x: event.clientX, y: event.clientY }; if (event.pointerType !== 'touch' && !recentlyScrolled()) setHover(true); },
    onPointerMove: (event: PointerEvent) => { if (!hover) pointer.current = { x: event.clientX, y: event.clientY }; if (!hover && event.pointerType !== 'touch' && !recentlyScrolled()) setHover(true); },
    onPointerLeave: () => setHover(false),
    // 마우스 클릭으로 생긴 포커스에는 툴팁을 붙잡지 않는다(키보드 포커스만).
    onFocus: (event: FocusEvent<HTMLElement>) => setFocus(event.currentTarget.matches(':focus-visible')),
    onBlur: () => setFocus(false),
  };
  return (
    <>
      {button
        ? <button {...anchorProps} type="button" aria-label={button.ariaLabel} aria-pressed={button.pressed} data-champion-id={button.championId}
            onClick={event => button.onClick(event.currentTarget)}>{children}</button>
        : <span {...anchorProps} tabIndex={tabIndex} onClick={onClick}
          onKeyDown={onClick ? event => { if (event.key === 'Enter') onClick(); } : undefined}>{children}</span>}
      {visible && createPortal(
        <span id={id} ref={tooltip} className={`counter-tooltip ${tooltipClassName}`} role="tooltip">
          {typeof text === 'function' ? text() : text}
        </span>,
        document.body,
      )}
    </>
  );
}

export const rarityLabels: Record<number, string> = { 0: '실버', 1: '골드', 2: '프리즘' };
const rarityOptions = [null, 0, 1, 2] as const;
type AugmentRarityFilter = (typeof rarityOptions)[number];

export function augmentName(name: string | null, augmentId: number) {
  return name?.trim() || '증강 ' + augmentId;
}

export function searchableName(name: string) {
  return name.toLowerCase().replace(/\s+/g, '');
}

const CHOSUNG = 'ㄱㄲㄴㄷㄸㄹㅁㅂㅃㅅㅆㅇㅈㅉㅊㅋㅌㅍㅎ';
// 받침 → 다음 글자 초성(겹받침은 뒤 자음)
const JONG_TO_CHO = ['', 'ㄱ', 'ㄲ', 'ㅅ', 'ㄴ', 'ㅈ', 'ㅎ', 'ㄷ', 'ㄹ', 'ㄱ', 'ㅁ', 'ㅂ', 'ㅅ', 'ㅌ', 'ㅍ', 'ㅎ',
  'ㅁ', 'ㅂ', 'ㅅ', 'ㅅ', 'ㅆ', 'ㅇ', 'ㅈ', 'ㅊ', 'ㅋ', 'ㅌ', 'ㅍ', 'ㅎ'];
const JONG_KEEP = [0, 0, 0, 1, 0, 4, 4, 0, 0, 1, 16, 17, 19, 8, 8, 8, 0, 0, 17, 0, 0, 0, 0, 0, 0, 0, 0, 0];

function syllable(char: string) {
  const code = char.charCodeAt(0) - 0xac00;
  return code >= 0 && code < 11172 ? code : -1;
}

function takesNextChosung(query: number, name: number, next: number) {
  const jong = query % 28;
  return jong > 0 && Math.floor(name / 28) === Math.floor(query / 28)
    && name % 28 === JONG_KEEP[jong] && next >= 0
    && CHOSUNG[Math.floor(next / 588)] === JONG_TO_CHO[jong];
}

function charMatches(query: string, name: string, next: string | undefined, last: boolean) {
  if (query === name) return true;
  const n = syllable(name);
  if (n < 0) return false;
  if (CHOSUNG.includes(query)) return CHOSUNG[Math.floor(n / 588)] === query;
  if (!last) return false;
  // 입력 중인 마지막 글자: "팀"(티+ㅁ)은 "티모", "티"는 "팀"에도 맞게 본다
  const q = syllable(query);
  if (q < 0) return false;
  if (q % 28 === 0) return Math.floor(n / 28) === Math.floor(q / 28);
  return takesNextChosung(q, n, next ? syllable(next) : -1);
}

function abbreviationMatches(query: string, name: string, next: string) {
  const q = syllable(query);
  const n = syllable(name);
  const following = syllable(next);
  if (q < 0 || n < 0 || following < 0) return false;
  if (takesNextChosung(q, n, following)) return true;

  // 야스오 → 야소: 받침 없는 ㅡ 음절에 다음 ㅇ 음절의 모음과 받침을 붙인다.
  const vowelAndJong = n % 588;
  return vowelAndJong === 18 * 28 && Math.floor(q / 588) === Math.floor(n / 588)
    && CHOSUNG[Math.floor(following / 588)] === 'ㅇ' && q % 588 === following % 588;
}

/** searchableName으로 처리한 이름을 초성, 입력 중인 마지막 글자, 줄임말로 검색한다. */
export function nameMatches(name: string, needle: string) {
  if (!needle) return true;
  for (let start = 0; start + needle.length <= name.length; start += 1) {
    let ok = true;
    for (let i = 0; i < needle.length && ok; i += 1) {
      ok = charMatches(needle[i]!, name[start + i]!, name[start + i + 1], i === needle.length - 1);
    }
    if (ok) return true;
  }
  if (needle.length < 2 || needle.length > name.length) return false;

  // 줄임말은 이름의 첫 글자부터 맞춰야 하며, 합쳐진 음절은 두 글자를 소비한다.
  let matched = 0;
  for (let i = 0; i < name.length; i += 1) {
    const query = needle[matched]!;
    const current = name[i]!;
    const next = name[i + 1];
    if (charMatches(query, current, next, matched === needle.length - 1)) {
      matched += 1;
    } else if (next && abbreviationMatches(query, current, next)) {
      matched += 1;
      i += 1;
    } else if (i === 0) {
      return false;
    }
    if (matched === needle.length) return true;
  }
  return false;
}


const listKinds = [
  { augments: false, label: '챔피언', icon: championIcon },
  { augments: true, label: '증강', icon: augmentIcon },
];

/** 챔피언/증강 목록 전환: 옆 모드·패치 선택 상자와 같은 아이콘 선택 상자 */
export function ListKindSelect({ label, augments, onChange }: {
  label: string; augments: boolean; onChange: (augments: boolean) => void;
}) {
  return <div className="tier-filters">
    <span className="select-box has-icon list-kind-select">
    <img className="select-icon" src={augments ? augmentIcon : championIcon} alt="" width={18} height={18} />
      <select aria-label={label} value={augments ? 'augment' : 'champion'}
        onChange={event => onChange(event.target.value === 'augment')}>
        {listKinds.map(kind => (
          <option key={kind.label} value={kind.augments ? 'augment' : 'champion'} className="has-icon"
            style={{ '--option-icon': `url("${kind.icon}")` } as CSSProperties}>{kind.label}</option>
        ))}
      </select>
    </span>
  </div>;
}

export function SearchBox({ label, value, onChange }: {
  label: string; value: string; onChange: (value: string) => void;
}) {
  return <label className="augment-search">
    <input type="search" aria-label={label} placeholder={label} value={value}
      onChange={(event) => onChange(event.currentTarget.value)} />
    <svg viewBox="0 0 16 16" width="16" height="16" aria-hidden="true" focusable="false">
      <circle cx="7" cy="7" r="4.5" />
      <path d="m10.5 10.5 3 3" />
    </svg>
  </label>;
}

export function useAugmentFilter(panelRef: RefObject<HTMLElement>, { resetAppScroll = true } = {}) {
  const [rarity, setRarity] = useState<AugmentRarityFilter>(null);
  const [query, setQuery] = useState('');
  const needle = useDeferredValue(searchableName(query));

  function resetScroll() {
    const panel = panelRef.current;
    if (!panel) return;
    panel.scrollTop = 0;
    if (!resetAppScroll) return;
    const app = panel.closest('.app');
    if (app) app.scrollTop = 0;
  }

  const matches = useCallback((augment: { augmentId: number; name: string | null; rarity: number | null }) => {
    return (rarity === null || rarity === augment.rarity)
      && nameMatches(searchableName(augmentName(augment.name, augment.augmentId)), needle);
  }, [rarity, needle]);

  const rarityControls = (
    <div className="lane-picker aram-tabs" role="group" aria-label="증강체 등급">
      {rarityOptions.map((option) => (
        <button key={option ?? 'all'} type="button" aria-pressed={rarity === option}
          onClick={() => { setRarity(option); resetScroll(); }}>
          {option === null ? '전체' : rarityLabels[option]}
        </button>
      ))}
    </div>
  );
  const search = <SearchBox label="증강체 검색" value={query}
    onChange={(value) => { setQuery(value); resetScroll(); }} />;

  return {
    matches,
    resetScroll,
    active: rarity !== null || needle !== '',
    rarityControls,
    search,
    controls: (
      <div className="tier-toolbar augment-filters">
        {rarityControls}
        {search}
      </div>
    ),
  };
}

const hideBrokenImage = ({ currentTarget }: { currentTarget: HTMLImageElement }) => {
  currentTarget.style.visibility = 'hidden';
};

export function ChampionAugmentState({ loading, failed, retry, empty, placeholder, controls, children }: {
  loading: boolean; failed: boolean; retry: () => void; empty: boolean; placeholder: ReactNode;
  controls?: ReactNode; children: ReactNode;
}) {
  if (loading && empty) return <>
    {controls}
    <p className="build-sr-only" role="status">증강을 불러오는 중입니다…</p>
    <div className="augment-loading" aria-busy="true">{placeholder}</div>
  </>;
  if (failed) return <div>
    <p className="build-muted" role="alert">증강을 불러오지 못했습니다.</p>
    <button className="retry-button" type="button" onClick={retry}>다시 시도</button>
  </div>;
  if (empty) return <p className="build-muted">증강 데이터가 없습니다.</p>;
  return <>{controls}{children}</>;
}

// Blitz 숫자 티어가 1부터 S, A, B, C, D 순이라는 미확인 가정.
const augmentGrades = ['S', 'A', 'B', 'C', 'D'];

const augmentStatKinds = new Map([
  ['최대 체력', 'health'], ['체력 재생', 'health'], ['체력', 'health'], ['회복', 'health'],
  ['모든 피해 흡혈', 'lifesteal'], ['생명력 흡수', 'lifesteal'], ['흡혈', 'lifesteal'],
  ['방어력', 'defense'], ['마법 저항력', 'defense'], ['보호막', 'defense'],
  ['공격력', 'physical'], ['물리 피해', 'physical'], ['치명타', 'physical'],
  ['주문력', 'magic'], ['마법 피해', 'magic'],
  ['공격 속도', 'speed'], ['이동 속도', 'speed'], ['스킬 가속', 'speed'],
  ['고정 피해', 'true'],
]);
const augmentStatPattern = Array.from(augmentStatKinds.keys()).join('|');
const augmentValuePattern = String.raw`[+−-]?\d+(?:[.,]\d+)*%?`;
// '20 - 80' 같은 범위는 한 덩어리로 칠한다.
const augmentNumberPattern = String.raw`${augmentValuePattern}(?:[ \t]*[-~–][ \t]*${augmentValuePattern})?`;
const augmentHighlightPattern = new RegExp([
  String.raw`${augmentNumberPattern}의[ \t]+(${augmentStatPattern})`,
  // '추가 방어력이 25% 증가'에서 25%는 추가 방어력에 적용되는 증가율이다.
  String.raw`(?<=추가[ \t])(${augmentStatPattern})(?=(?:이|가)[ \t]+${augmentNumberPattern}[ \t]+증가)`,
  String.raw`(${augmentStatPattern})(?:(?:이|가|을|를)?[ \t]+${augmentNumberPattern})?`,
  augmentNumberPattern,
].join('|'), 'g');

function highlightAugmentDescription(detail: string): ReactNode[] {
  const parts: ReactNode[] = [];
  let end = 0;
  for (const match of detail.matchAll(augmentHighlightPattern)) {
    const [value, numberFirstStat, bonusStat, statFirst] = match;
    const start = match.index;
    const stat = numberFirstStat ?? bonusStat ?? statFirst;
    const kind = stat && augmentStatKinds.get(stat);
    parts.push(detail.slice(end, start), kind
      ? <span key={start} data-stat={kind}>{value}</span>
      : <span key={start} className="tooltip-number">{value}</span>);
    end = start + value.length;
  }
  parts.push(detail.slice(end));
  return parts;
}


export function AugmentEmpty({ message = '조건에 맞는 증강체가 없습니다.', className }: { message?: string; className?: string }) {
  return <div className={className ? `augment-empty ${className}` : 'augment-empty'} role="status">
    <img src={emptyEmote} alt="" width={72} height={72} decoding="async"
      onError={({ currentTarget }) => { currentTarget.hidden = true; }} />
    <p>{message}</p>
  </div>;
}

export function ArenaAugmentInfo({ augment, showRarity, iconOnly = false, button, badge, rank, tier, subtitle, children }: {
  augment: { augmentId: number; name: string | null; icon: string | null; rarity: number | null; description: string | null };
  showRarity?: boolean;
  iconOnly?: boolean;
  button?: AugmentButton;
  badge?: ReactNode;
  tier?: number | string;
  rank?: number;
  subtitle?: ReactNode;
  children?: ReactNode;
}) {
  const { name, icon, rarity, description, augmentId } = augment;
  const label = augmentName(name, augmentId);
  const rarityLabel = rarity !== null && showRarity ? rarityLabels[rarity] : undefined;
  const iconContent = (
    <>
      <span className="build-asset">
        {icon && <img className="tier-fade" src={icon} alt={button ? '' : label} width={40} height={40} loading="lazy" decoding="async"
          ref={showCachedPortrait} onLoad={revealPortrait} onError={hideBrokenImage} />}
      </span>
      {badge}
    </>
  );
  const text = (
    <span className={iconOnly ? 'build-sr-only' : undefined}>
        {label}
        {rank !== undefined && <span className="compact-row-label">, {rank}위</span>}
        {rarityLabel && <small className="arena-muted">{rarityLabel}</small>}
        {subtitle && <small className="arena-muted">{subtitle}</small>}
      </span>
  );
  const tooltipText = useCallback(() => {
    const detail = description && arenaDescription(description);
    const grade = tier === 0 || tier === '0' ? 'OP' : augmentGrades[Number(tier) - 1] ?? tier;
    return <>
      <span className="tooltip-asset-heading">
        {icon && <img src={icon} alt="" width={48} height={48} data-rarity={rarity ?? undefined} loading="lazy" onError={hideBrokenImage} />}
        <span><strong>{label}</strong>
          <span className="tooltip-meta">
            {rarity != null && rarityLabels[rarity] && <span className="tooltip-rarity" data-rarity={rarity}>{rarityLabels[rarity]}</span>}
            {grade != null && <span className="tooltip-tier"><strong className="tooltip-grade" data-grade={grade}>{grade}</strong></span>}
          </span>
        </span>
      </span>
      {detail && <span className="tooltip-body">{highlightAugmentDescription(detail)}</span>}
    </>;
  }, [description, icon, label, rarity, tier]);
  // 버튼이면 행 전체가 누르는 대상이므로 그대로 두고, 아니면 설명은 아이콘에 hover할 때만 띄운다
  if (button) return <AugmentTooltip button={button} tooltipClassName="arena-tooltip augment-tooltip" text={tooltipText}>
    <span className="portrait-wrap arena-augment-icon" data-rarity={rarity ?? undefined}>{iconContent}</span>{text}{children}
  </AugmentTooltip>;
  return <span className="champion-info">
    <AugmentTooltip anchorClassName="portrait-wrap arena-augment-icon" tooltipClassName="arena-tooltip augment-tooltip"
      rarity={iconOnly ? rarity ?? undefined : undefined} text={tooltipText}>{iconContent}</AugmentTooltip>
    {text}{children}
  </span>;
}

export function ArenaTierBadge({ tier }: { tier: number }) {
  if (tier === 0) return <img className="tier-badge" src={opMark} alt="OP" width={18} height={20} />;
  return tierIcons[tier] ? <img className="tier-badge" src={tierIcons[tier]} alt={`${tier}티어`} width={18} height={20} /> : null;
}

export function AugmentTierBadge({ tier, overlay = false }: { tier: number; overlay?: boolean }) {
  const grade = augmentGrades[tier - 1];
  return grade
    ? <span className={overlay ? 'augment-grade tier-badge' : 'augment-grade'}
        data-grade={grade} role="img" aria-label={`${grade}티어`}>{grade}</span>
    : null;
}

type AugmentSortColumn = 'rank' | 'tier' | 'pickRate';
const augmentColumns = ['rank', 'champion-head', 'rate'];

function compareArenaAugments(a: ArenaChampionAugment, b: ArenaChampionAugment) {
  return a.tier - b.tier || b.pickRate - a.pickRate || a.augmentId - b.augmentId;
}

type ArenaAugmentQuery = { api: TierApi; championKey: string; query: ModeQuery };

function useArenaAugments({ api, championKey, query }: ArenaAugmentQuery) {
  const load = useCallback(async () => {
    const listKey = (patch?: string) => tierCacheKey(api, 'opgg', 'arena', 'list', query.region, query.tier, patch);
    const latest = peekTierData<ModeList>(listKey())?.data;
    const list = latest?.patch === query.patch && latest
      ? latest
      : await loadTierData(listKey(query.patch), () => api.modeList('arena', query));
    const champion = list.entries.find(row => row.key === championKey);
    if (champion) return api.arenaAugments(champion.id);

    // 목록에서 빠진 챔피언도 추천 팀원에서 상세를 열 수 있다.
    const buildKey = tierCacheKey(api, 'opgg', 'arena', 'build', championKey, query.region, query.tier, query.patch);
    const build = await loadTierData(buildKey, () => api.modeBuild('arena', championKey, query));
    return api.arenaAugments(build.champion.id);
  }, [api, championKey, query]);
  return useCachedTierQuery(tierCacheKey(api, 'blitz', 'arena', 'augments', championKey), load);
}

const arenaAugmentRarities = ['silver', 'gold', 'prismatic'] as const;

export function ArenaAugmentGroups(props: ArenaAugmentQuery) {
  const result = useArenaAugments(props);
  const panelRef = useRef<HTMLDivElement>(null);
  const filter = useAugmentFilter(panelRef, { resetAppScroll: false });
  const rows = (result.data ?? []).filter(filter.matches).sort(compareArenaAugments);

  return <ChampionAugmentState {...result} empty={!result.data?.length} controls={filter.controls}
    placeholder={<DetailSkeletonBox className="mayhem-augment-panel arena-detail-augment-scroll" step={3} />}>
    {rows.length ? (
      <div className="tier-panel arena-panel mayhem-augment-panel mayhem-augment-groups arena-detail-augment-scroll" ref={panelRef} data-read-only
        role="region" aria-label="챔피언 증강 결과" tabIndex={0}>
        <ul className="mayhem-augment-grid" role="list">
          {rows.map(augment => {
            const rarity = augment.rarity === null ? undefined : arenaAugmentRarities[augment.rarity];
            const badge = <AugmentTierBadge tier={augment.tier} overlay />;

            return <li key={augment.augmentId}>
              {rarity ? (
                <MayhemAugment augment={{ ...augment, rarity, name: augmentName(augment.name, augment.augmentId), topChampions: [] }}
                  showRarity={false} badge={badge} />
              ) : (
                <ArenaAugmentInfo augment={augment} tier={augment.tier} showRarity={false} badge={badge} />
              )}
            </li>;
          })}
        </ul>
      </div>
    ) : <AugmentEmpty />}
  </ChampionAugmentState>;
}

export function ModeAugments({ filter, ...props }: ArenaAugmentQuery & {
  filter: (row: ArenaChampionAugment) => boolean;
}) {
  const result = useArenaAugments(props);
  const [sort, setSort] = useState<{ key: AugmentSortColumn; direction: SortDirection }>({
    key: 'tier', direction: 'ascending',
  });
  const ranked = useMemo(() => [...result.data ?? []].sort(compareArenaAugments)
    .map((row, index) => ({ ...row, rank: index + 1 })), [result.data]);
  const rows = ranked.filter(filter).sort((a, b) =>
    (a[sort.key] - b[sort.key]) * (sort.direction === 'ascending' ? 1 : -1) || a.rank - b.rank);

  function sortHeader(key: AugmentSortColumn, label: string, className = 'rate') {
    return <TierSortHeader className={className} label={label} direction={sort.key === key ? sort.direction : undefined}
      onSort={() => setSort(previous => ({ key, direction: (
        previous.key === key ? previous.direction === 'descending' : key !== 'pickRate'
      ) ? 'ascending' : 'descending' }))} />;
  }
  const table = <>
    <table className="tier-results-table augment-tier-table arena-augment-table" aria-label="챔피언별 증강체 티어표">
      <thead><tr>
        {sortHeader('rank', '#', 'rank')}
        {sortHeader('tier', '증강체', 'champion-head')}
        {sortHeader('pickRate', '픽률')}
      </tr></thead>
      <tbody>{rows.map((row, index) => {
        const tierStart = sort.key !== 'pickRate' && index > 0 && rows[index - 1]?.tier !== row.tier;
        return <tr key={row.augmentId} data-tier={row.tier} data-rarity={row.rarity ?? undefined}
          className={tierStart ? 'tier-start' : undefined}>
          <td className="rank">{row.rank}</td>
          <th scope="row" className="champion">
            <ArenaAugmentInfo tier={row.tier} augment={row} showRarity
              badge={<AugmentTierBadge tier={row.tier} overlay />} />
          </th>
          <td className="rate">{arenaPercent.format(row.pickRate)}</td>
        </tr>;
      })}</tbody>
    </table>
    {!rows.length && <AugmentEmpty className="search-empty" />}
  </>;

  return <ChampionAugmentState {...result} empty={!ranked.length}
    placeholder={<TierSkeleton columns={augmentColumns} labels={['#', '증강체', '픽률']} augment />}>
    {table}
  </ChampionAugmentState>;
}

type Column = 'rank' | 'avg_place' | 'win_rate' | 'pick_rate';
const columns: [Column, string][] = [['win_rate', '승률'], ['pick_rate', '픽률']];
const ArenaRow = memo(function ArenaRow({ row, mode, tierStart, eager }: {
  row: ModeChampion; mode: OpggMode; tierStart: boolean; eager: boolean;
}) {
  return (
    <tr data-tier={row.tier} data-row-key={row.id} className={tierStart ? 'tier-start' : undefined}>
      <RankCell rank={row.rank ?? '—'} change={row.rank_change} />
      <th scope="row" className="champion">
        <button className="champion-info" data-champion-id={row.id} type="button">
          <span className="portrait-wrap">
            <img className="champion-portrait tier-fade" src={row.image_url || portraitUrl(row.id)} alt=""
              ref={showCachedPortrait} onLoad={revealPortrait}
              width={40} height={40} loading={eager ? 'eager' : 'lazy'} decoding="async"
              onError={row.image_url ? hideBrokenImage : recoverPortrait} />
            {row.tier != null && <ArenaTierBadge tier={row.tier} />}
          </span>
          <span>{row.name}{row.rank != null && <span className="compact-row-label">, {row.rank}위</span>}</span>
        </button>
      </th>
      {mode === 'arena' && <td className="rate">{row.avg_place == null ? '—' : arenaPlacement.format(row.avg_place)}</td>}
      <td className={winRateClassName(row.win_rate)}>{row.win_rate === null ? '—' : arenaPercent.format(row.win_rate)}</td>
      <td className="rate">{row.pick_rate === null ? '—' : arenaPercent.format(row.pick_rate)}</td>
    </tr>
  );
});

export function Arena({ api, mode, query, list, panelRef, onOpen, filters, modeTabs, onAugmentsChange }: {
  api: TierApi; mode: OpggMode; query: ModeQuery;
  list: ReturnType<typeof useCachedTierQuery<ModeList>>;
  panelRef: RefObject<HTMLElement>; filters: ReactNode; modeTabs?: ReactNode;
  onAugmentsChange?: (augments: boolean) => void;
  onOpen: (row: ModeChampion, button: HTMLButtonElement) => void;
}) {
  const [augments, setAugments] = useState(false);
  const [selected, setSelected] = useState('');
  const [championQuery, setChampionQuery] = useState('');
  const championNeedle = searchableName(championQuery);
  useEffect(() => onAugmentsChange?.(augments), [augments, onAugmentsChange]);
  const [sort, setSort] = useState<{ key: Column; direction: SortDirection }>({ key: 'rank', direction: 'ascending' });
  const augmentFilter = useAugmentFilter(panelRef);
  const lastRows = useRef<{ mode: OpggMode; entries: ModeChampion[] }>();
  const freshEntries = list.data?.entries;
  // 필터를 바꾸는 동안에는 직전 표를 흐리게 남겨 두고, 처음 여는 경우에만 스켈레톤을 보여 준다.
  const entries = freshEntries ?? (lastRows.current?.mode === mode ? lastRows.current.entries : undefined);
  const stale = freshEntries === undefined && entries !== undefined && !list.failed;
  useEffect(() => { if (freshEntries) lastRows.current = { mode, entries: freshEntries }; }, [mode, freshEntries]);
  const sorted = useMemo(() => [...entries ?? []].sort((a,b) => {
    const x = a[sort.key], y = b[sort.key];
    if (x == null) return y == null ? 0 : 1;
    if (y == null) return -1;
    return (x-y) * (sort.direction === 'ascending' ? 1 : -1);
  }).filter(row => nameMatches(searchableName(row.name), championNeedle)), [entries,sort,championNeedle]);
  function changeSort(key: Column) {
    setSort(previous => {
      const ascending = previous.key === key ? previous.direction === 'descending' : key === 'rank' || key === 'avg_place';
      return { key, direction: ascending ? 'ascending' : 'descending' };
    });
  }
  function header(key: Column, label: string, className = 'rate') {
    return <TierSortHeader key={key} label={label} className={className} colSpan={key === 'rank' ? 2 : undefined}
      direction={sort.key === key ? sort.direction : undefined} onSort={() => changeSort(key)} />;
  }
  const current = entries?.find(c => c.key === selected) ?? entries?.[0];
  const showSkeleton = FORCE_SKELETON || (list.loading && !entries?.length);
  return <>
    {mode === 'arena' && <h1 className="build-sr-only">아레나 티어표</h1>}
    <div className="tier-toolbar">
      {modeTabs}
      {filters}
      {augments && (current || showSkeleton) && <div className="tier-filters arena-champion-picker">
        {current && entries ? (
          <span className="select-box has-icon">
            <img key={current.id} className="select-icon" src={current.image_url || portraitUrl(current.id)}
              alt="" width={18} height={18} onError={current.image_url ? hideBrokenImage : recoverPortrait} />
            <select aria-label="증강 챔피언" value={current.key} onChange={event => {
              augmentFilter.resetScroll();
              setSelected(event.target.value);
            }}>
              {entries.map(c => <option key={c.key} value={c.key} className="has-icon"
                style={{ '--option-icon': `url("${c.image_url || portraitUrl(c.id)}")` } as CSSProperties}>{c.name}</option>)}
            </select>
          </span>
        ) : <span className="select-box skeleton-champion-picker" aria-hidden="true">
          <Skeleton shape="circle" width="1.125rem" height="1.125rem" />
          <Skeleton width="4rem" />
        </span>}
      </div>}
      <div className="tier-filters aram-mode-tabs">
        {augments && augmentFilter.rarityControls}
        {augments ? augmentFilter.search : <SearchBox label="챔피언 검색" value={championQuery}
          onChange={value => { setChampionQuery(value); augmentFilter.resetScroll(); }} />}
      </div>
    </div>
    {showSkeleton && <p className="build-sr-only" role="status">티어표를 불러오는 중입니다…</p>}
    <section className="tier-panel arena-panel" ref={panelRef} tabIndex={0}
      aria-label={mode === 'arena' ? '아레나 티어표 결과' : '칼바람 티어표 결과'} aria-busy={list.loading} data-read-only={augments || undefined} data-stale={stale || undefined}>
      {showSkeleton && <TierSkeleton augment={augments} columns={augments ? augmentColumns : [
          'wide-column rank', 'wide-column rank-change-column', 'champion-head',...(mode === 'arena' ? ['rate'] : []), 'rate', 'rate',
      ]} labels={augments ? ['#', '증강체', '픽률'] : [
          '#', undefined, '챔피언', ...(mode === 'arena' ? ['평균 순위'] : []), ...columns.map(([, label]) => label),
      ]} />}
      {list.failed && <div className="status"><p role="alert">티어표를 불러오지 못했습니다.</p>
        <button className="retry-button" onClick={list.retry}>다시 시도</button></div>}
      {entries?.length === 0 && <p className="status">표시할 챔피언이 없습니다.</p>}
      {!FORCE_SKELETON && augments && current && <ModeAugments api={api} query={query} championKey={current.key} filter={augmentFilter.matches} />}
      {!FORCE_SKELETON && !augments && !!entries?.length && (
        <table className="tier-results-table" aria-label={mode === 'arena' ? '아레나 챔피언 티어표' : '칼바람 챔피언 티어표'}>
          <thead><tr>
            {header('rank', '#', 'wide-column rank')}
            <TierSortHeader className="champion-head" label="챔피언" onSort={() => changeSort('rank')} />
            {mode === 'arena' && header('avg_place', '평균 순위')}
            {columns.map(([key, label]) => header(key, label))}
          </tr></thead>
          <tbody onClick={event => {
            if (stale || !(event.target instanceof Element)) return;
            const id = event.target.closest('tr[data-row-key]')?.getAttribute('data-row-key');
            const row = id === null || id === undefined ? undefined : sorted.find(r => String(r.id) === id);
            const button = event.target.closest('tr')?.querySelector('button');
            if (row && button) onOpen(row, button);
          }}>{sorted.map((row, index) => (
            <ArenaRow key={row.id} row={row} mode={mode}
              tierStart={index > 0 && sorted[index - 1]?.tier !== row.tier} eager={index < 12} />
          ))}</tbody>
        </table>
      )}
      {!FORCE_SKELETON && !augments && !!entries?.length && !sorted.length && <AugmentEmpty className="search-empty" message="검색 결과가 없습니다." />}
    </section>
  </>;
}
