import { useEffect, useState } from 'react';

const TABS = ['패치 챔피언', '아이템', '룬·시스템', '아레나·칼바람'] as const;

const CDRAGON = 'https://raw.communitydragon.org/latest';
const GAME_DATA = `${CDRAGON}/plugins/rcp-be-lol-game-data/global/default`;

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
  const [query, setQuery] = useState('');
  const [name = '', tag = ''] = query.split('#');
  const valid = name.trim().length > 0 && tag.trim().length > 0;
  const [splash, setSplash] = useState('');
  useEffect(() => { let alive = true; void takeSplash().then(url => { if (alive) setSplash(url); }); return () => { alive = false; }; }, []);
  const [tab, setTab] = useState<(typeof TABS)[number]>(TABS[0]);
  return (
    <section className="home-page" aria-label="홈">
      {splash && <div className="home-backdrop" style={{ backgroundImage: `url(${splash})` }} aria-hidden="true" />}
      <div className="home-hero">
        <h1>전적 검색</h1>
        <form className="home-search" onSubmit={(event) => { event.preventDefault(); if (valid) onSearch?.(name.trim(), tag.trim()); }}>
          <div className="home-region"><span>한국</span>
            <svg viewBox="0 0 10 6" width={9} height={6} aria-hidden="true"><path d="M0 0h10L5 6z" fill="currentColor" /></svg>
          </div>
          <input value={query} onChange={(event) => setQuery(event.target.value)} spellCheck={false} autoComplete="off"
            placeholder="플레이어 이름 + #태그라인" aria-label="플레이어 이름과 태그라인" />
          {query && <button type="button" className="home-clear" aria-label="지우기" onClick={() => setQuery('')}>
            <svg viewBox="0 0 24 24" width={14} height={14} fill="none" stroke="currentColor" strokeWidth={2.6} strokeLinecap="round" aria-hidden="true"><path d="M6 6l12 12M18 6L6 18" /></svg>
          </button>}
          <button type="submit" className="home-go" disabled={!valid} aria-label="검색">
            <svg viewBox="0 0 24 24" width={18} height={18} fill="none" stroke="currentColor" strokeWidth={3} strokeLinecap="round" aria-hidden="true">
              <circle cx="10.5" cy="10.5" r="6.5" /><path d="M16 16l5 5" />
            </svg>
          </button>
        </form>
        <p className="home-hint">{query && !valid ? '이름과 태그를 #으로 나눠 입력해 주세요. 예: 포롤#KR1' : ' '}</p>
      </div>
      <div className="home-notes">
        <div className="home-notes-head"><h2>패치 노트</h2></div>
        <div className="home-tabs" role="tablist">
          {TABS.map((name) => (
            <button key={name} type="button" role="tab" aria-selected={tab === name} onClick={() => setTab(name)}>{name}</button>
          ))}
        </div>
        <div className="home-empty">패치 노트 데이터를 연결하는 중이에요.</div>
      </div>
    </section>
  );
}
