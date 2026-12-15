import { useEffect, useId, useLayoutEffect, useRef, useState, type InputHTMLAttributes } from 'react';
import { matchSearchApi, parseRiotId, type SummonerSuggestion } from './api/matchSearchApi';
import { MatchProfileIcon, rankName } from './MatchSearchAssets';

const historyKey = 'porol.search-history';

const favoriteKey = 'porol.search-favorites';
const metaKey = 'porol.search-meta';

type SummonerMeta = { iconId: number };

export const summonerHistoryChange = 'porol:summoner-history-change';
function isSummonerMeta(value: unknown): value is SummonerMeta {
  if (!value || typeof value !== 'object' || Array.isArray(value)) return false;
  const { iconId } = value as Partial<SummonerMeta>;
  return typeof iconId === 'number' && Number.isInteger(iconId) && iconId >= 0;
}

function readMeta(): Partial<Record<string, SummonerMeta>> {
  try {
    const saved: unknown = JSON.parse(localStorage.getItem(metaKey) ?? '{}');
    if (!saved || typeof saved !== 'object' || Array.isArray(saved)) return {};
    return Object.fromEntries(Object.entries(saved).filter(([, value]) => isSummonerMeta(value)));
  } catch { return {}; }
}

function readHistory(key = historyKey): string[] {
  try {
    const saved: unknown = JSON.parse(localStorage.getItem(key) ?? '[]');
    return Array.isArray(saved)
      ? saved.filter((id): id is string => typeof id === 'string' && !!parseRiotId(id)).slice(0, key === favoriteKey ? 30 : 10)
      : [];
  } catch { return []; }
}

function writeHistory(items: string[], key = historyKey, metaUpdate?: [string, SummonerMeta]) {
  try {
    if (items.length) localStorage.setItem(key, JSON.stringify(items));
    else localStorage.removeItem(key);
  } catch { return; }

  try {
    const retained = new Set([...readHistory(), ...readHistory(favoriteKey)].map(id => id.toLowerCase()));
    const meta = readMeta();
    if (metaUpdate && isSummonerMeta(metaUpdate[1])) meta[metaUpdate[0]] = metaUpdate[1];
    localStorage.setItem(metaKey, JSON.stringify(Object.fromEntries(
      Object.entries(meta).filter(([id]) => retained.has(id)),
    )));
  } catch { /* Search remains available when browser storage is disabled. */ }
  window.dispatchEvent(new Event(summonerHistoryChange));
}

export function homeSummoners() {
  const favorites = readHistory(favoriteKey);
  const favoriteIds = new Set(favorites.map(value => value.toLowerCase()));
  const seen = new Set<string>();
  const meta = readMeta();
  return favorites.filter(value => {
    const key = value.toLowerCase();
    if (seen.has(key)) return false;
    seen.add(key);
    return true;
  }).slice(0, 10).map(value => {
    const key = value.toLowerCase();
    return { ...parseRiotId(value)!, key, value, favorite: favoriteIds.has(key), meta: meta[key] };
  });
}

function removeRememberedSummoner(value?: string) {
  const next = value ? readHistory().filter(item => item.toLowerCase() !== value.toLowerCase()) : [];
  writeHistory(next);
  return next;
}

function shiftFavoriteSummoner(value: string, delta: number) {
  const current = readHistory(favoriteKey);
  const a = current.findIndex(item => item.toLowerCase() === value.toLowerCase());
  const b = a + delta;
  if (a < 0 || b < 0 || b >= current.length) return current;
  const next = [...current];
  next.splice(b, 0, ...next.splice(a, 1));
  writeHistory(next, favoriteKey);
  return next;
}

function toggleFavoriteSummoner(value: string) {
  const current = readHistory(favoriteKey);
  const exists = current.some(item => item.toLowerCase() === value.toLowerCase());
  const next = exists ? current.filter(item => item.toLowerCase() !== value.toLowerCase()) : [value, ...current].slice(0, 30);
  writeHistory(next, favoriteKey);
  return next;
}

export function rememberSummoner(name: string, tag: string, meta?: SummonerMeta) {
  const id = `${name}#${tag}`;
  const key = id.toLowerCase();
  const next = [id, ...readHistory().filter(item => item.toLowerCase() !== key)].slice(0, 10);
  writeHistory(next, historyKey, meta && [key, meta]);
}

export function useSummonerSuggest(onSearch?: (name: string, tag: string) => void) {
  const listId = useId();
  const input = useRef<HTMLInputElement | null>(null);
  const [query, setQuery] = useState('');
  const [open, setOpen] = useState(false);
  const [history, setHistory] = useState<string[]>([]);
  const [favorites, setFavorites] = useState<string[]>([]);
  const [pickedTab, setTab] = useState<'recent' | 'favorite'>();
  const [activeKey, setActiveKey] = useState<string>();
  const [suggestions, setSuggestions] = useState<{ query: string; rows: SummonerSuggestion[] }>();
  // 고른 탭이 없으면 즐겨찾기가 먼저, 즐겨찾기가 없을 때만 최근 검색을 연다.
  const tab = pickedTab ?? (favorites.length ? 'favorite' : 'recent');
  const trimmed = query.trim();
  const queryLength = [...trimmed].length;
  const canSuggest = queryLength >= 2 && queryLength <= 64;
  const found = open && suggestions?.query === query ? suggestions.rows : [];
  const profiles = new Map<string, { key: string; value: string; profile: SummonerSuggestion }>();
  for (const profile of found) {
    const value = `${profile.gameName}#${profile.tagLine}`;
    const id = parseRiotId(value);
    if (!id) continue;
    const key = `profile:${id.name.toLowerCase()}#${id.tag}`;
    if (!profiles.has(key)) profiles.set(key, { key, value, profile });
  }
  const profileOptions = [...profiles.values()];
  const historyPrefix = queryLength < 2 ? '' : trimmed.split('#').map(part => part.trim()).join('#').toLowerCase();
  const showTabs = queryLength < 2;
  const favoriteTab = showTabs && tab === 'favorite';
  const recent = (favoriteTab ? favorites : history).filter(item => item.toLowerCase().startsWith(historyPrefix))
    .map(value => ({ key: `history:${value}`, value }));
  const items = [...profileOptions, ...recent];
  const activeIndex = items.findIndex(item => item.key === activeKey);
  const loading = open && canSuggest && suggestions?.query !== query;
  const expanded = open && (items.length > 0 || loading || queryLength < 2);
  const activeId = expanded && activeIndex >= 0 ? `${listId}-${activeIndex}` : undefined;

  useEffect(() => {
    setSuggestions(undefined);
    if (!open || !canSuggest) return;
    let current = true;
    const suggestTimer = window.setTimeout(async () => {
      try {
        const rows = await matchSearchApi.suggest(query);
        if (current) setSuggestions({ query, rows });
      } catch {
        if (current) setSuggestions({ query, rows: [] });
      }
    }, 250);
    return () => {
      current = false;
      window.clearTimeout(suggestTimer);
    };
  }, [open, query, canSuggest]);

  useEffect(() => {
    if (activeId) document.getElementById(activeId)?.scrollIntoView({ block: 'nearest' });
  }, [activeId]);

  useEffect(() => {
    if (!open) return;
    function dismiss(event: Event) {
      if (event.target instanceof Node && !input.current?.form?.contains(event.target)) {
        setOpen(false);
        setActiveKey(undefined);
      }
    }
    document.addEventListener('pointerdown', dismiss);
    document.addEventListener('focusin', dismiss);
    return () => {
      document.removeEventListener('pointerdown', dismiss);
      document.removeEventListener('focusin', dismiss);
    };
  }, [open]);

  function show(node: HTMLInputElement) {
    input.current = node;
    setHistory(readHistory());
    setFavorites(readHistory(favoriteKey));
    setOpen(true);
  }

  function select(value: string) {
    const id = parseRiotId(value);
    if (!id) return;
    setOpen(false);
    setActiveKey(undefined);
    setQuery(value);
    onSearch?.(id.name, id.tag);
  }

  function remove(value?: string) {
    const next = removeRememberedSummoner(value);
    input.current?.focus();
    setHistory(next);
    setActiveKey(undefined);
  }


  function toggleFavorite(value: string) {
    const next = toggleFavoriteSummoner(value);
    setTab(tab); // 별을 눌러도 보던 탭은 그대로 둔다.
    input.current?.focus();
    setFavorites(next);
    setActiveKey(undefined);
  }

  function moveFavorite(value: string, delta: number) {
    setFavorites(shiftFavoriteSummoner(value, delta));
    input.current?.focus();
  }

  function close() {
    input.current?.focus();
    setOpen(false);
    setActiveKey(undefined);
  }

  const inputProps: InputHTMLAttributes<HTMLInputElement> = {
    value: query, role: 'combobox', 'aria-autocomplete': 'list',
    'aria-expanded': expanded, 'aria-controls': expanded ? listId : undefined,
    'aria-activedescendant': activeId,
    onFocus: event => show(event.currentTarget),
    onClick: event => show(event.currentTarget),
    onChange: event => {
      setQuery(event.currentTarget.value);
      setOpen(true);
      setActiveKey(undefined);
    },
    onKeyDown: event => {
      if (event.nativeEvent.isComposing || event.nativeEvent.keyCode === 229) return;
      if (event.key === 'Escape' && open) {
        event.preventDefault();
        close();
      } else if (items.length && (event.key === 'ArrowDown' || event.key === 'ArrowUp')) {
        event.preventDefault();
        setOpen(true);
        const step = event.key === 'ArrowDown' ? 1 : -1;
        const start = activeIndex < 0 && step < 0 ? 0 : activeIndex;
        setActiveKey(items[(start + step + items.length) % items.length]?.key);
      } else if (event.key === 'Enter' && activeId) {
        event.preventDefault();
        const item = items[activeIndex];
        if (item) select(item.value);
      }
    },
  };
  return {
    query, inputProps,
    clear: () => {
      setQuery('');
      setActiveKey(undefined);
      if (input.current) {
        show(input.current);
        input.current.focus();
      }
    },
    listProps: expanded ? { listId, recent, favorites, favoriteTab, showTabs, tab, setTab, toggleFavorite, moveFavorite, profileOptions, query, loading, activeIndex, select, remove, close } : undefined,
  };
}

function SummonerSuggestStatus() {
  return <div className="summoner-suggest-heading" role="status">검색 중…</div>;
}

type SuggestionList = NonNullable<ReturnType<typeof useSummonerSuggest>['listProps']>;

/** 프로필 머리말용 즐겨찾기 별. 검색창 패널과 같은 저장소를 쓴다. */
export function FavoriteStar({ name, tag }: { name: string; tag: string }) {
  const value = `${name}#${tag}`;
  const has = () => readHistory(favoriteKey).some(item => item.toLowerCase() === value.toLowerCase());
  const [starred, setStarred] = useState(has);
  useEffect(() => setStarred(has()), [value]);
  function toggle() {
    const current = readHistory(favoriteKey);
    const next = has() ? current.filter(item => item.toLowerCase() !== value.toLowerCase()) : [value, ...current].slice(0, 30);
    writeHistory(next, favoriteKey);
    setStarred(!starred);
  }
  return <button type="button" className={starred ? 'match-favorite-star on' : 'match-favorite-star'} aria-pressed={starred}
    aria-label={`${value} 즐겨찾기 ${starred ? '해제' : '추가'}`} onClick={toggle}>
    <svg viewBox="0 0 24 24" width="22" height="22" aria-hidden="true">
      <path d="M12 3.2l2.6 5.3 5.8.8-4.2 4.1 1 5.8L12 16.5l-5.2 2.7 1-5.8-4.2-4.1 5.8-.8z"
        fill={starred ? 'currentColor' : 'none'} stroke="currentColor" strokeWidth="2" strokeLinejoin="round" />
    </svg>
  </button>;
}

/** 닫힐 때 마지막 내용을 잠깐 붙들어 두어 퇴장 애니메이션이 재생되게 한다. */
export function useSuggestPresence(props: SuggestionList | undefined) {
  const last = useRef<SuggestionList>();
  const [, rerender] = useState(0);
  if (props) last.current = props;
  const leaving = !props && !!last.current;
  useEffect(() => {
    if (!leaving) return;
    const timer = window.setTimeout(() => { last.current = undefined; rerender(n => n + 1); }, 160);
    return () => window.clearTimeout(timer);
  }, [leaving]);
  return { props: props ?? last.current, leaving };
}

export function SummonerSuggest({ leaving, listId, recent, favorites, favoriteTab, showTabs, tab, setTab, toggleFavorite, moveFavorite, profileOptions, query, loading, activeIndex, select, remove, close }: SuggestionList & { leaving?: boolean }) {
  const offset = profileOptions.length;
  const optionIds = Array.from({ length: recent.length + offset }, (_, i) => `${listId}-${i}`);
  const prefix = query.split('#', 1)[0]?.trim() ?? '';
  const listRef = useRef<HTMLUListElement>(null);
  const tops = useRef(new Map<string, number>());
  const order = recent.map(item => item.key).join('|');
  useLayoutEffect(() => {
    const next = new Map<string, number>();
    for (const row of Array.from(listRef.current?.querySelectorAll<HTMLElement>('[data-value]') ?? [])) {
      const top = row.getBoundingClientRect().top;
      const key = row.dataset.value!;
      next.set(key, top);
      const before = tops.current.get(key);
      if (before !== undefined && before !== top && !window.matchMedia('(prefers-reduced-motion: reduce)').matches) {
        row.animate([{ transform: `translateY(${before - top}px)` }, { transform: 'none' }], { duration: 160, easing: 'cubic-bezier(.22, 1, .36, 1)' });
      }
    }
    tops.current = next;
  }, [order, tab]);
  return <div className="summoner-suggest-panel" data-leaving={leaving || undefined} onKeyDown={event => {
    if (event.key === 'Escape') { event.preventDefault(); close(); }
  }}>
    <div id={listId} role="listbox" aria-label="소환사 검색 후보" aria-busy={loading}
      aria-owns={optionIds.join(' ') || undefined} />
    {loading && <SummonerSuggestStatus />}
    {offset > 0 && <>
      <div className="summoner-suggest-heading">소환사 프로필</div>
      <ul className="summoner-suggest" role="presentation">
        {profileOptions.map(({ key, value, profile }, index) => {
          const { gameName, tagLine } = profile;
          const matched = gameName.slice(0, prefix.length);
          const highlight = prefix && matched.toLowerCase() === prefix.toLowerCase();
          const rank = rankName(profile.tier, profile.rank);
          const details = profile.lp == null ? rank : `${rank} · ${profile.lp} LP`;
          return <li key={key} id={optionIds[index]} role="option" aria-selected={activeIndex === index}
            onMouseDown={event => event.preventDefault()} onClick={() => select(value)}>
            <span className="summoner-suggest-icon" aria-hidden="true">
              {profile.profileIconId != null && <MatchProfileIcon key={profile.profileIconId} id={profile.profileIconId} />}
            </span>
            <div className="summoner-suggest-body">
              <strong className="summoner-suggest-id">
                {highlight ? <><mark className="summoner-suggest-match">{matched}</mark>{gameName.slice(matched.length)}</> : gameName}
                <span className="summoner-suggest-tag">#{tagLine}</span>
              </strong>
              <span className="summoner-suggest-tier">{details}</span>
            </div>
          </li>;
        })}
      </ul>
    </>}
    {showTabs && <div className="summoner-suggest-tabs" role="tablist" data-tab={tab}>
      <span className="summoner-suggest-tab-pill" aria-hidden="true" />
      {(['favorite', 'recent'] as const).map(id => <button key={id} type="button" role="tab" aria-selected={tab === id}
        onMouseDown={event => event.preventDefault()} onClick={() => setTab(id)}>{id === 'recent' ? '최근 검색' : '즐겨찾기'}</button>)}
      <button type="button" className="summoner-suggest-clear" data-off={favoriteTab || recent.length === 0 || undefined} tabIndex={favoriteTab ? -1 : 0}
        onMouseDown={event => event.preventDefault()} onClick={() => remove()}>전체 삭제</button>
    </div>}
    {!showTabs && recent.length > 0 && <div className="summoner-suggest-heading">최근 검색</div>}
    {showTabs && recent.length === 0 && !loading && <p key={tab} className="summoner-suggest-empty">
      {favoriteTab ? '즐겨찾기한 소환사가 없어요' : '최근 검색 기록이 없어요'}</p>}
    {recent.length > 0 && <ul key={tab} ref={listRef} className="summoner-suggest" role="presentation">
      {recent.map(({ key, value }, index) => {
        const starred = favorites.some(item => item.toLowerCase() === value.toLowerCase());
        return <li key={key} role="presentation" className="summoner-suggest-row" data-value={favoriteTab ? value : undefined}>
          <span id={optionIds[index + offset]} role="option" aria-selected={index + offset === activeIndex}
            onMouseDown={event => event.preventDefault()} onClick={() => select(value)}>{value.split('#')[0]}<span className="summoner-suggest-tag">#{value.split('#').slice(1).join('#')}</span></span>
          {favoriteTab && !prefix && recent.length > 1 && <>
            <button type="button" className="summoner-suggest-move" disabled={index === 0} aria-label={`${value} 위로`} onClick={() => moveFavorite(value, -1)}>
              <svg viewBox="0 0 24 24" width="18" height="18" aria-hidden="true"><path d="M6 15l6-6 6 6" fill="none" stroke="currentColor" strokeWidth="2.5" strokeLinecap="round" strokeLinejoin="round" /></svg>
            </button>
            <button type="button" className="summoner-suggest-move" disabled={index === recent.length - 1} aria-label={`${value} 아래로`} onClick={() => moveFavorite(value, 1)}>
              <svg viewBox="0 0 24 24" width="18" height="18" aria-hidden="true"><path d="M6 9l6 6 6-6" fill="none" stroke="currentColor" strokeWidth="2.5" strokeLinecap="round" strokeLinejoin="round" /></svg>
            </button>
          </>}
          <button type="button" className={starred ? 'summoner-suggest-star on' : 'summoner-suggest-star'} aria-pressed={starred}
            aria-label={`${value} 즐겨찾기 ${starred ? '해제' : '추가'}`} onClick={() => toggleFavorite(value)}>
            <svg viewBox="0 0 24 24" width="18" height="18" aria-hidden="true">
              <path d="M12 3.2l2.6 5.3 5.8.8-4.2 4.1 1 5.8L12 16.5l-5.2 2.7 1-5.8-4.2-4.1 5.8-.8z"
                fill={starred ? 'currentColor' : 'none'} stroke="currentColor" strokeWidth="2" strokeLinejoin="round" />
            </svg>
          </button>
          {<button type="button" className="summoner-suggest-remove" data-off={favoriteTab || undefined} tabIndex={favoriteTab ? -1 : 0} aria-label={`${value} 기록 삭제`} onClick={() => remove(value)}>
            <svg viewBox="0 0 24 24" width="18" height="18" aria-hidden="true">
              <path d="M6 6l12 12M18 6L6 18" fill="none" stroke="currentColor" strokeWidth="3" strokeLinecap="round" />
            </svg>
          </button>}
        </li>;
      })}
    </ul>}
  </div>;
}
