import { useEffect, useId, useRef, useState, type KeyboardEvent, type ReactNode } from 'react';
import { markChanged, skillKey } from './PatchHistory';
import { SummonerSuggest, useSuggestPresence, useSummonerSuggest } from './SummonerSuggest';
import { parseRiotId } from './api/matchSearchApi';
import { mockTierApi } from './api/mockTierApi';
import { openOfficialPatchNotes, tauriTierApi } from './api/tauriTierApi';
import { tierCacheKey, useCachedTierQuery } from './api/tierCache';
import type { PatchNoteChange } from './api/tierApi';
import { portraitUrl, recoverPortrait } from './portrait';

const TABS = [
  { key: 'champions', label: '챔피언' },
  { key: 'items', label: '아이템' },
  { key: 'runesSystems', label: '룬·시스템' },
  { key: 'arenaAram', label: '아레나·칼바람' },
  { key: 'classic', label: '클래식' },
] as const;
const OFFICIAL_PATCH_NOTES_URL = 'https://www.leagueoflegends.com/ko-kr/news/tags/patch-notes/';
const useTauri = '__TAURI_INTERNALS__' in window;
const patchNotesApi = useTauri ? tauriTierApi : mockTierApi;
const patchNotesKey = tierCacheKey(patchNotesApi, 'latest-patch-notes');
const loadPatchNotes = () => patchNotesApi.latestPatchNotes().catch(() => null);

function officialPatchNotesUrl(value?: string) {
  if (value) {
    try {
      const url = new URL(value);
      if (url.protocol === 'https:' && !url.username && !url.password && !url.port
        && (url.hostname === 'www.leagueoflegends.com' || url.hostname === 'leagueoflegends.com')) {
        return url.href;
      }
    } catch {
      return OFFICIAL_PATCH_NOTES_URL;
    }
  }
  return OFFICIAL_PATCH_NOTES_URL;
}

function patchLabel(type: string) {
  switch (type) {
    case 'buff': return '버프';
    case 'nerf': return '너프';
    case 'added': return '추가';
    default: return '변경';
  }
}

function gameModeLabel(mode: string) {
  switch (mode.toLowerCase()) {
    case 'arena': return '아레나';
    case 'aram': return '칼바람';
    case 'classic': return '클래식';
    case 'aram_mayhem': return '칼바람';
    default: return mode;
  }
}

const isClassic = (mode?: string | null) => mode?.toLowerCase() === 'classic';

function splitChanges(changes: PatchNoteChange[], classic: boolean) {
  return changes.flatMap((change) => {
    const details = change.details.filter(({ gameMode }) => isClassic(gameMode) === classic);
    return details.length ? [{ ...change, details }] : [];
  });
}

const isAram = (mode?: string | null) => mode?.toLowerCase().startsWith('aram') ?? false;

function splitAugments(changes: PatchNoteChange[], aram: boolean) {
  return changes.flatMap((change) => {
    if (!change.details.length) return aram ? [] : [change];
    const details = change.details.filter(({ gameMode }) => isAram(gameMode) === aram);
    return details.length ? [{ ...change, details }] : [];
  });
}

const iconMaps =new Map<string, Promise<Map<number, string>>>();
function loadIcons(file: 'items' | 'cherry-augments', field: string) {
  let map = iconMaps.get(file);
  if (!map) {
    map = (async () => {
      const response = await fetch(`${GAME_DATA}/v1/${file}.json`);
      if (!response.ok) throw new Error('아이콘 목록을 불러오지 못했습니다.');
      const list: Record<string, unknown>[] = await response.json();
      return new Map(list.flatMap((entry) => {
        const path = entry[field];
        return typeof path === 'string' && path.startsWith('/lol-game-data/assets/')
          ? [[Number(entry.id), `${GAME_DATA}/${path.slice('/lol-game-data/assets/'.length).toLowerCase()}`] as const]
          : [];
      }));
    })().catch(() => {
      iconMaps.delete(file);
      return new Map<number, string>();
    });
    iconMaps.set(file, map);
  }
  return map;
}

function useIcons(file: 'items' | 'cherry-augments', field: string, enabled: boolean) {
  const [icons, setIcons] = useState<Map<number, string>>();
  useEffect(() => {
    if (!enabled) return;
    let active = true;
    void loadIcons(file, field).then((map) => { if (active) setIcons(map); });
    return () => { active = false; };
  }, [file, field, enabled]);
  return icons;
}

function HomePatchNotes() {
  const id = useId();
  const [tab, setTab] = useState(0);
  // 처음에는 비워 두어 첫 화면에서는 움직이지 않는다.
  const [slide, setSlide] = useState<'next' | 'prev'>();

  function selectTab(next: number) {
    if (next === tab) return;
    setSlide(next > tab ? 'next' : 'prev');
    setTab(next);
  }
  const { data, loading } = useCachedTierQuery(patchNotesKey, loadPatchNotes);
  const officialUrl = officialPatchNotesUrl(data?.officialUrl);
  const itemIcons = useIcons('items', 'iconPath', true);
  const augmentIcons = useIcons('cherry-augments', 'augmentSmallIconPath', true);
  const officialLink = (
    <a className="home-notes-link" href={officialUrl} target="_blank" rel="noopener noreferrer"
      onClick={useTauri ? (event) => {
        event.preventDefault();
        void openOfficialPatchNotes(officialUrl).catch(console.error);
      } : undefined}>
      공식 패치노트 보기 <span aria-hidden="true">↗</span>
    </a>
  );

  function moveTab(event: KeyboardEvent<HTMLButtonElement>) {
    let next: number;
    switch (event.key) {
      case 'ArrowLeft': next = (tab + TABS.length - 1) % TABS.length; break;
      case 'ArrowRight': next = (tab + 1) % TABS.length; break;
      case 'Home': next = 0; break;
      case 'End': next = TABS.length - 1; break;
      default: return;
    }
    event.preventDefault();
    selectTab(next);
    document.getElementById(`${id}-tab-${next}`)?.focus();
  }

  return (
    <div className="home-notes">
      {loading ? <p className="home-empty" role="status">패치 노트를 불러오는 중입니다.</p> : !data ? (
        <div className="home-notes-head">{officialLink}</div>
      ) : (
        <>
          <div className="home-notes-head">
            <h2>{data.patchVersion} 패치 노트</h2>
            {officialLink}
          </div>
          <div className="home-tabs" role="tablist" aria-label="패치 노트 분류">
            {TABS.map(({ key, label }, index) => (
              <button key={key} id={`${id}-tab-${index}`} type="button" role="tab"
                aria-selected={tab === index} aria-controls={`${id}-panel-${index}`}
                tabIndex={tab === index ? 0 : -1} onClick={() => selectTab(index)} onKeyDown={moveTab}>
                {label}
              </button>
            ))}
          </div>
          <div className="home-notes-body">
          {TABS.map(({ key }, index) => {
            const items = key === 'classic' ? splitChanges(data.champions, true)
              : key === 'champions' ? splitChanges(data.champions, false) : data[key];
            return (
            <div key={key} id={`${id}-panel-${index}`} role="tabpanel"
              aria-labelledby={`${id}-tab-${index}`} hidden={tab !== index} tabIndex={0} data-slide={slide}>
              {tab === index && (items.length ? key === 'champions' || key === 'classic' ? (
                <HomeChampionChanges changes={items} />
              ) : (
                (key === 'arenaAram' ? [
                  { label: '칼바람', list: splitAugments(items, true) },
                  { label: '아레나', list: splitAugments(items, false) },
                ].filter(({ list }) => list.length) : [{ label: '', list: items }]).map(({ label, list }) => (
                  <section className="home-notes-section" key={label}>
                    {label && <h4>{label}</h4>}
                    <ul className="home-notes-list">
                      {list.map((change, changeIndex) => {
                        const icon = change.entityId == null ? undefined
                          : key === 'items' ? itemIcons?.get(change.entityId)
                            : key === 'arenaAram' ? augmentIcons?.get(change.entityId) : undefined;
                        return (
                          <li className="home-note" key={`${change.title}-${changeIndex}`}>
                            <div className="home-note-heading">
                              {icon && <img className="home-note-icon" src={icon} alt="" width={32} height={32}
                                onError={(event) => { event.currentTarget.hidden = true; }} />}
                              <span className="patch-label" data-label={change.type}>{patchLabel(change.type)}</span>
                              <h3>{change.title || '패치 변경 사항'}</h3>
                            </div>
                            {change.summary && <p>{change.summary}</p>}
                          </li>
                        );
                      })}
                    </ul>
                  </section>
                ))
              ) : <p className="home-empty">이 분류에 변경 사항이 없습니다.</p>)}
            </div>
            );
          })}
          </div>
        </>
      )}
    </div>
  );
}

const CDRAGON = 'https://raw.communitydragon.org/latest';
const GAME_DATA = `${CDRAGON}/plugins/rcp-be-lol-game-data/global/default`;

let championNameIds: Promise<Map<string, number>> | undefined;
function loadChampionNameIds() {
  championNameIds ??= (async () => {
    const response = await fetch(`${CDRAGON}/plugins/rcp-be-lol-game-data/global/ko_kr/v1/champion-summary.json`);
    if (!response.ok) throw new Error('챔피언 목록을 불러오지 못했습니다.');
    const list: { id: number; name: string }[] = await response.json();
    return new Map(list.filter(({ id }) => id > 0 && id < 10000).map(({ name, id }) => [name.trim(), id]));
  })().catch(() => {
    championNameIds = undefined;
    return new Map<string, number>();
  });
  return championNameIds;
}

const CHAMPION_GROUPS = [
  { kind: 'buff', label: '버프', badge: '▲' },
  { kind: 'nerf', label: '너프', badge: '▼' },
  { kind: 'other', label: '변경', badge: '' },
] as const;

function HomeChampionCell({ change, championId, badge, loading }: {
  change: PatchNoteChange;
  championId?: number;
  loading?: boolean;
  badge: string;
}) {
  const tooltipId = useId();
  const tooltipRef = useRef<HTMLDivElement>(null);
  const [failedId, setFailedId] = useState<number>();
  const [position, setPosition] = useState<{ below: boolean; left: number; edge: number; space: number }>();
  const name = change.title.trim() || '패치 변경 사항';
  const summary = change.summary?.trim() || change.playerNote?.trim();
  const hasDetails = change.details.some(({ text }) => text?.trim());
  const hasDiff = change.details.some(({ text }) => text?.includes('⇒'));
  const hasTooltip = Boolean(summary || hasDetails);

  const groups: {
    key: string; title: string; skill?: string; label?: string; gameMode?: string | null;
    rows: { body: string; arrow: number; item: string; before: string }[];
  }[] = [];
  for (const { text, targetKey, type, gameMode } of change.details) {
    if (!text?.trim()) continue;
    const separator = text.indexOf(' · ');
    const title = separator < 0 ? '' : text.slice(0, separator).trim();
    const body = separator < 0 ? text : text.slice(separator + 3);
    const target = targetKey?.toLowerCase() ?? '';
    const skill = skillKey(title) ?? (/^[qwerp]$/.test(target) ? target : undefined);
    const label = type === 'buff' || type === 'nerf' ? type : undefined;
    const arrow = type === 'bugfix' ? -1 : body.indexOf('⇒');
    const left = arrow < 0 ? '' : body.slice(0, arrow);
    const colon = left.indexOf(': ');
    const row = {
      body, arrow,
      item: colon < 0 ? '' : left.slice(0, colon).trim(),
      before: left.slice(colon < 0 ? 0 : colon + 2).trim(),
    };
    const key = `${title}|${label ?? ''}|${gameMode ?? ''}`;
    const group = groups.find(g => g.key === key);
    if (group) group.rows.push(row);
    else groups.push({ key, title, skill, label, gameMode, rows: [row] });
  }

  function positionTooltip() {
    const tooltip = tooltipRef.current;
    const cell = tooltip?.parentElement;
    if (!tooltip || !cell || !tooltip.offsetWidth) return;

    const { clientHeight } = document.documentElement;
    const rect = cell.getBoundingClientRect();
    const bounds = cell.closest('.home-page')?.getBoundingClientRect();
    const minX = bounds?.left ?? 0;
    const maxX = bounds?.right ?? document.documentElement.clientWidth;
    const halfWidth = tooltip.offsetWidth / 2;
    const edge = Math.min(8, Math.max(0, (maxX - minX) / 2 - halfWidth));
    const center = Math.max(minX + halfWidth + edge, Math.min(maxX - halfWidth - edge, rect.left + rect.width / 2));
    const above = rect.top - Math.max(0, bounds?.top ?? 0) - 8;
    const below = clientHeight - rect.bottom - 12;
    const contentHeight = tooltip.scrollHeight + tooltip.offsetHeight - tooltip.clientHeight;
    const height = contentHeight;
    const opensBelow = false;
    setPosition({ below: opensBelow, left: center, edge: opensBelow ? rect.bottom + 6 : clientHeight - rect.top + 6, space: Math.max(0, opensBelow ? below : above) });
  }

  return (
    <div className="home-champion-cell">
      <button type="button" className="home-champion-button" aria-describedby={hasTooltip ? tooltipId : undefined}
        onMouseEnter={positionTooltip} onFocus={positionTooltip}>
        <span className="home-champion-portrait" aria-hidden="true">
          {championId !== undefined && championId !== failedId ? (
            <img src={portraitUrl(championId)} alt=""
              onError={(e) => { if (e.currentTarget.src.startsWith("http://portrait.localhost/")) recoverPortrait(e); else setFailedId(championId); }} />
          ) : loading ? <span className="home-champion-skeleton" />
            : <span className="home-champion-fallback">{name[0]}</span>}
        </span>
        <span className="home-champion-name">
          {badge && <span className="home-champion-badge" aria-hidden="true">{badge}</span>}
          <span className="home-champion-label">{name}</span>
        </span>
      </button>
      {hasTooltip && (
        <div ref={tooltipRef} id={tooltipId} className="home-champion-tooltip" role="tooltip"
          data-wide={hasDiff || undefined} data-below={position?.below || undefined}
          style={position ? { left: position.left, [position.below ? 'top' : 'bottom']: position.edge, maxHeight: position.space } : undefined}>
          {summary && <div className="home-champion-summary">{summary}</div>}
          {groups.map(({ key, title, skill, label, gameMode, rows }) => {
            const showIcon = championId !== undefined && Boolean(skill);
            return (
              <article className="patch-change" key={key} data-label={label} data-skill={showIcon ? skill : undefined}>
                {showIcon && (
                  <img className="patch-skill" alt=""
                    src={`https://cdn.communitydragon.org/latest/champion/${championId}/ability-icon/${skill}`}
                    onError={({ currentTarget }) => { currentTarget.style.visibility = 'hidden'; }} />
                )}
                {(title || label || gameMode) && (
                  <h4>
                    {title}
                    {label && <span className="patch-label" data-label={label}>{label === 'buff' ? '버프' : '너프'}</span>}
                    {gameMode && <span className="home-champion-tooltip-mode">{gameModeLabel(gameMode)}</span>}
                  </h4>
                )}
                {rows.map(({ body, arrow, item, before }, index) => arrow < 0 ? <p key={index}>{body}</p> : (
                  <div className="patch-diff" key={index}>
                    {item && <h5>{item}</h5>}
                    <dl>
                      <dt>전</dt>
                      <dd>{before}</dd>
                      <dt>후</dt>
                      <dd className="patch-after">{markChanged(before, body.slice(arrow + 1).trim())}</dd>
                    </dl>
                  </div>
                ))}
              </article>
            );
          })}
        </div>
      )}
    </div>
  );
}

function HomeChampionChanges({ changes }: { changes: PatchNoteChange[] }) {
  const [nameIds, setNameIds] = useState<Map<string, number>>();
  useEffect(() => {
    let active = true;
    loadChampionNameIds()
      .catch(() => new Map<string, number>())
      .then(ids => { if (active) setNameIds(ids); });
    return () => { active = false; };
  }, []);

  const groups = { buff: [], nerf: [], other: [] } as Record<
    (typeof CHAMPION_GROUPS)[number]['kind'], PatchNoteChange[]
  >;
  for (const change of changes) {
    const kind = change.type === 'buff' || change.type === 'nerf' ? change.type : 'other';
    groups[kind].push(change);
  }

  return (
    <div className="home-champion-card">
      {CHAMPION_GROUPS.map(({ kind, label, badge }) => groups[kind].length > 0 && (
        <section className="home-champion-group" data-kind={kind} key={kind}>
          <h3 className="home-champion-heading">{label} <em>{groups[kind].length}</em></h3>
          <div className="home-champion-grid">
            {groups[kind].map((change, index) => (
              <HomeChampionCell key={`${change.title}-${index}`} change={change}
                championId={nameIds?.get(change.title.trim())} badge={badge} loading={!nameIds} />
            ))}
          </div>
        </section>
      ))}
    </div>
  );
}

const pick = <T,>(items: T[]): T | undefined => items[Math.floor(Math.random() * items.length)];

/** 챔피언 목록은 앱을 켠 동안 한 번만 받는다. -1은 "전체 선택" 같은 자리표시라 뺀다. */
let championIds: Promise<number[]> | undefined;
function loadChampionIds() {
  championIds ??= (async () => {
    const list: { id: number }[] = await (await fetch(`${GAME_DATA}/v1/champion-summary.json`)).json();
    return list.map(champion => champion.id).filter(id => id > 0);
  })().catch(() => { championIds = undefined; return []; });
  return championIds;
}

/** 스킨의 splashPath(`/lol-game-data/assets/...`)를 받을 수 있는 주소로 바꾼다. */
const splashUrl = (path: string) => `${GAME_DATA}${path.replace('/lol-game-data/assets/', '/').toLowerCase()}`;

/** 무작위 챔피언의 기본 외형이 아닌 스킨 스플래시. 불러오지 못하면 다른 챔피언으로 몇 번 더 시도하고, 끝내 안 되면 빈 문자열을 돌려준다. */
async function pickSkinSplash(): Promise<string> {
  const ids = await loadChampionIds();
  for (let attempt = 0; attempt < 5; attempt++) {
    const id = pick(ids);
    if (id === undefined) break;
    try {
      const detail = await (await fetch(`${GAME_DATA}/v1/champions/${id}.json`)).json();
      const paths = ((detail.skins ?? []) as { isBase?: boolean; splashPath?: string }[])
        .filter(skin => !skin.isBase && skin.splashPath).map(skin => skin.splashPath ?? '');
      const path = pick(paths);
      if (path && await canLoad(splashUrl(path))) return splashUrl(path);
    } catch { /* 다른 챔피언으로 다시 */ }
  }
  return '';
}

/** 미리 받아 둔 스플래시 2장. 하나 꺼내 쓰면 뒤에서 하나를 다시 채운다. */
const POOL_SIZE = 2;
const splashPool: Promise<string>[] = [];
function refillSplashPool() {
  while (splashPool.length < POOL_SIZE) splashPool.push(pickSkinSplash());
}
async function takeSplash(): Promise<string> {
  refillSplashPool();
  const url = (await splashPool.shift()) ?? '';
  refillSplashPool();
  return url || pickSkinSplash();
}
refillSplashPool();

function canLoad(url: string): Promise<boolean> {
  return new Promise(resolve => {
    const image = new Image();
    image.onload = () => resolve(true);
    image.onerror = () => resolve(false);
    image.src = url;
  });
}

export function Home({ onSearch }: { onSearch?: (name: string, tag: string) => void } = {}) {
  const { query, clear, inputProps, listProps } = useSummonerSuggest(onSearch);
  const suggest = useSuggestPresence(listProps);
  const riotId = parseRiotId(query);
  const valid = riotId !== undefined;
  const [splash, setSplash] = useState('');
  useEffect(() => { let alive = true; void takeSplash().then(url => { if (alive) setSplash(url); }); return () => { alive = false; }; }, []);
  return (
    <section className="home-page" aria-label="홈">
      {splash && <div className="home-backdrop" style={{ backgroundImage: `url(${splash})` }} aria-hidden="true" />}
      <div className="home-hero">
        <h1>전적 검색</h1>
        <form className="home-search" onSubmit={(event) => { event.preventDefault(); if (riotId) onSearch?.(riotId.name, riotId.tag); }}>
          <div className="home-region"><span>한국</span>
            <svg viewBox="0 0 10 6" width={9} height={6} aria-hidden="true"><path d="M0 0h10L5 6z" fill="currentColor" /></svg>
          </div>
          <input {...inputProps} spellCheck={false} autoComplete="off"
            placeholder="플레이어 이름 + #태그라인" aria-label="플레이어 이름과 태그라인" />
          {query && <button type="button" className="home-clear" aria-label="지우기" onClick={clear}>
            <svg viewBox="0 0 24 24" width={14} height={14} fill="none" stroke="currentColor" strokeWidth={2.6} strokeLinecap="round" aria-hidden="true"><path d="M6 6l12 12M18 6L6 18" /></svg>
          </button>}
          <button type="submit" className="home-go" disabled={!query.trim()} aria-label="검색">
            <svg viewBox="0 0 24 24" width={18} height={18} fill="none" stroke="currentColor" strokeWidth={3} strokeLinecap="round" aria-hidden="true">
              <circle cx="10.5" cy="10.5" r="6.5" /><path d="M16 16l5 5" />
            </svg>
          </button>
          {suggest.props && <SummonerSuggest {...suggest.props} leaving={suggest.leaving} />}
        </form>
        <p className="home-hint">{query && !valid ? '이름과 태그를 #으로 나눠 입력해 주세요. 예: 포롤#KR1' : ' '}</p>
      </div>
      <HomePatchNotes />
    </section>
  );
}
