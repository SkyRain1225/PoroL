import { useEffect, useMemo, useState, type CSSProperties, type SyntheticEvent } from 'react';
import { Skeleton } from './Skeleton';
import { AugmentEmpty, SearchBox, nameMatches, searchableName } from './Arena';
import { loadHomeArtPick, saveHomeArtPick, type HomeArtPick } from './homeArtPick';
import { revealPortrait, showCachedPortrait } from './portrait';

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
// 캐시된 이미지는 onLoad가 붙기 전에 이미 로드될 수 있어 마운트 때도 확인한다.
function markLoaded(img: HTMLImageElement | null) { if (img?.complete && img.naturalWidth > 0) img.setAttribute('data-loaded', ''); }

export function HomeArt({ champions }: { champions?: Record<string, { name: string }> }) {
  const [query, setQuery] = useState('');
  const [arts, setArts] = useState<Map<number, Art[]>>();
  const [failed, setFailed] = useState(false);
  const [picked, setPicked] = useState(loadHomeArtPick);

  // 무작위 상태의 카드 배경용 스킨 3장. 목록을 불러온 뒤 한 번만 뽑는다.
  const samples = useMemo(() => {
    if (!arts) return [];
    const all = [...arts.values()].flat();
    const out: string[] = [];
    for (let i = 0; i < 3 && all.length > 0; i++) {
      const [art] = all.splice(Math.floor(Math.random() * all.length), 1);
      if (art) out.push(art.splash);
    }
    return out;
  }, [arts]);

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
  // 챔피언 이름이 맞으면 스킨 전체, 아니면 이름이 맞는 스킨만 보여준다.
  const found = arts ? Object.entries(champions ?? {})
    .map(([id, champion]) => {
      const list = arts.get(Number(id)) ?? [];
      const all = nameMatches(searchableName(champion.name), needle);
      return { id, name: champion.name, list: all ? list : list.filter(art => nameMatches(searchableName(art.name), needle)) };
    })
    .filter(entry => entry.list.length > 0 || (!needle && arts))
    .sort((a, b) => a.name.localeCompare(b.name, 'ko')) : [];

  // 검색 중에는 챔피언별로 나누지 않고 한 목록으로 보여준다.
  const flat = needle !== '';

  const tile = (art: Art, artIndex: number, priority: boolean) => <li key={art.id} className="home-art-tile" style={{ '--tile-index': artIndex } as CSSProperties}>
    <button type="button" aria-pressed={picked?.id === art.id} onClick={() => choose({ id: art.id, name: art.name, splash: art.splash })}>
      <img className="tier-fade" ref={showCachedPortrait} onLoad={revealPortrait} src={art.url} alt="" width={128} height={128} loading={priority ? 'eager' : 'lazy'} fetchPriority={priority ? 'high' : 'auto'} decoding="async" onError={hideBroken} />
      <span>{art.name}</span>
    </button>
  </li>;

  return <section className="home-art-page" aria-label="홈 화면 일러스트">
    <h1 className="build-sr-only">홈 화면 일러스트</h1>
    <div className="home-art-current">
      {picked ? <img key={picked.splash} src={picked.splash} alt="" decoding="async" ref={markLoaded} onLoad={(event) => event.currentTarget.setAttribute('data-loaded', '')} onError={hideBroken} />
        : samples.map((splash, index) => <img key={splash} className="home-art-random" src={splash} alt="" decoding="async"
          style={{ '--fade-delay': `${index * 4}s` } as CSSProperties} onError={hideBroken} />)}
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
    <SearchBox label="챔피언·스킨 검색" value={query} onChange={setQuery} />
    {failed ? <p className="settings-desc">일러스트 목록을 불러오지 못했습니다. <button type="button" className="home-art-retry" onClick={() => setFailed(false)}>다시 시도</button></p>
      : !champions || !arts ? <div className="home-art-skeleton" role="status" aria-label="일러스트 목록을 불러오는 중입니다.">
        {Array.from({ length: 3 }, (_, group) => <div className="home-art-champion" key={group} aria-hidden="true">
          <Skeleton width={group === 1 ? '5rem' : '6.5rem'} height="1.25rem" />
          <div className="home-art-grid">
            {Array.from({ length: 8 }, (_, tile) => <div key={tile} className="home-art-skeleton-tile">
              <Skeleton shape="block" />
              <Skeleton width={tile % 2 ? '70%' : '90%'} />
            </div>)}
          </div>
        </div>)}
      </div>
      : found.length === 0 ? <AugmentEmpty className="home-art-empty" message="검색 결과가 없습니다." />
      : flat ? <div className="home-art-results"><section className="home-art-champion" aria-label="스킨 검색 결과">
        <ul className="home-art-grid">{found.flatMap(entry => entry.list).map((art, artIndex) => tile(art, artIndex, artIndex < 16))}</ul>
      </section></div>
      : <div className="home-art-results">{found.map(({ id, name, list }, index) => <section className="home-art-champion" key={id} data-enter style={{ '--enter-index': index } as CSSProperties}>
        <h2>{name}</h2>
        <ul className="home-art-grid">{list.map((art, artIndex) => tile(art, artIndex, index === 0 && artIndex < 16))}</ul>
      </section>)}</div>}
  </section>;
}
