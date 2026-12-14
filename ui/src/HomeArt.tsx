import { useEffect, useState, type SyntheticEvent } from 'react';
import { SearchBox, nameMatches, searchableName } from './Arena';
import { loadHomeArtPick, saveHomeArtPick, type HomeArtPick } from './homeArtPick';

const GAME_DATA = 'https://raw.communitydragon.org/latest/plugins/rcp-be-lol-game-data/global';

type Art = { id: number; name: string; url: string; splash: string };
type Skin = { id: number; name: string; tilePath?: string; splashPath?: string };

const assetUrl = (path: string) => `${GAME_DATA}/default${path.replace('/lol-game-data/assets/', '/').toLowerCase()}`;

let artCache: Promise<Map<number, Art[]>> | undefined;

/** 챔피언 id별 일러스트 목록. 기본 일러스트가 맨 앞이다. */
function loadArts() {
  artCache ??= fetch(`${GAME_DATA}/ko_kr/v1/skins.json`)
    .then(response => {
      if (!response.ok) throw new Error(`skins.json ${response.status}`);
      return response.json() as Promise<Record<string, Skin>>;
    })
    .then(skins => {
      const arts = new Map<number, Art[]>();
      for (const skin of Object.values(skins).sort((a, b) => a.id - b.id)) {
        if (!skin.tilePath || !skin.splashPath) continue;
        const champion = Math.floor(skin.id / 1000);
        const list = arts.get(champion) ?? [];
        list.push({ id: skin.id, name: skin.name, url: assetUrl(skin.tilePath), splash: assetUrl(skin.splashPath) });
        arts.set(champion, list);
      }
      return arts;
    })
    .catch(error => { artCache = undefined; throw error; });
  return artCache;
}

const hideBroken = (event: SyntheticEvent<HTMLImageElement>) => { event.currentTarget.style.visibility = 'hidden'; };

/** 홈 화면 일러스트 목록. 챔피언별로 묶어 보여준다. */
export function HomeArt({ champions }: { champions?: Record<string, { name: string }> }) {
  const [query, setQuery] = useState('');
  const [arts, setArts] = useState<Map<number, Art[]>>();
  const [failed, setFailed] = useState(false);
  const [picked, setPicked] = useState(loadHomeArtPick);

  const choose = (next: HomeArtPick | undefined) => { saveHomeArtPick(next); setPicked(next); };

  useEffect(() => {
    if (failed) return;
    let alive = true;
    loadArts().then(
      loaded => { if (alive) setArts(loaded); },
      () => { if (alive) setFailed(true); },
    );
    return () => { alive = false; };
  }, [failed]);

  const needle = searchableName(query);
  const found = Object.entries(champions ?? {})
    .filter(([, champion]) => nameMatches(searchableName(champion.name), needle))
    .sort(([, a], [, b]) => a.name.localeCompare(b.name, 'ko'));

  return <section className="home-art-page" aria-label="홈 화면 일러스트">
    <h1 className="build-sr-only">홈 화면 일러스트</h1>
    <div className="home-art-current">
      {picked && <img key={picked.splash} src={picked.splash} alt="" decoding="async" onError={hideBroken} />}
      <div className="home-art-current-text">
        <span>홈 화면 일러스트</span>
        <strong aria-live="polite">{picked ? picked.name : '무작위'}</strong>
        {!picked && <p>홈을 열 때마다 스킨이 바뀝니다. 아래에서 고르면 고정됩니다.</p>}
      </div>
      {picked && <button type="button" onClick={() => choose(undefined)}>
        <svg viewBox="0 0 24 24" aria-hidden="true"><path d="M16 3h5v5M4 20 21 3M21 16v5h-5M15 15l6 6M4 4l5 5" /></svg>
        무작위로 되돌리기
      </button>}
    </div>
    <SearchBox label="챔피언 검색" value={query} onChange={setQuery} />
    {failed ? <p className="settings-desc">일러스트 목록을 불러오지 못했습니다. <button type="button" className="home-art-retry" onClick={() => setFailed(false)}>다시 시도</button></p>
      : !champions || !arts ? <p className="settings-desc">일러스트 목록을 불러오는 중입니다.</p>
      : found.length === 0 ? <p className="settings-desc">검색 결과가 없습니다.</p>
      : found.map(([id, champion]) => <section className="home-art-champion" key={id}>
        <h2>{champion.name}</h2>
        <ul className="home-art-grid">
          {arts.get(Number(id))?.map(art => <li key={art.id}>
            <button type="button" aria-pressed={picked?.id === art.id} onClick={() => choose({ id: art.id, name: art.name, splash: art.splash })}>
              <img src={art.url} alt="" width={128} height={128} loading="lazy" decoding="async" onError={hideBroken} />
              <span>{art.name}</span>
            </button>
          </li>)}
        </ul>
      </section>)}
  </section>;
}
