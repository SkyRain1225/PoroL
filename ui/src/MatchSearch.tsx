import { invoke } from '@tauri-apps/api/core';
import { WindowVisible } from './useWindowVisible';
import { useCallback, useContext, useEffect, useLayoutEffect, useRef, useState } from 'react';
import { matchSearchApi, type FlexRank, type MostPlayedChampion, type MostPlayedQueue, type RiotId, type SummonerSearch } from './api/matchSearchApi';
import type { GameData, TierApi } from './api/tierApi';
import { useGameData } from './itemTooltip';
import { championName, MatchChampion, MatchProfileIcon, rankName } from './MatchSearchAssets';
import { GamePages, type OpenMatchChampion } from './MatchSearchRow';
import { AugmentTooltip } from './Arena';
import { MatchRequestStatus, useMatchRequest } from './MatchSearchRequest';
import { FavoriteStar, rememberSummoner } from './SummonerSuggest';
import { TierGraph } from './MatchTierGraph';
import { MatchProfileSkeleton, MostPlayedRowsSkeleton, MostPlayedSkeleton } from './Skeleton';
import ironEmblem from './assets/emblems/iron.png';
import bronzeEmblem from './assets/emblems/bronze.png';
import silverEmblem from './assets/emblems/silver.png';
import goldEmblem from './assets/emblems/gold.png';
import platinumEmblem from './assets/emblems/platinum.png';
import emeraldEmblem from './assets/emblems/emerald.png';
import diamondEmblem from './assets/emblems/diamond.png';
import masterEmblem from './assets/emblems/master.png';
import grandmasterEmblem from './assets/emblems/grandmaster.png';
import challengerEmblem from './assets/emblems/challenger.png';
import unrankedEmblem from './assets/emblems/unranked.png';
import emptyEmote from './assets/emote-empty.png';

function englishTier(tier: string | number | null) {
  const text = String(tier ?? '');
  return !text || text.toUpperCase() === 'UNRANKED' ? 'Unranked' : text.charAt(0).toUpperCase() + text.slice(1).toLowerCase();
}

function seasonTierText(tier: string | number | null, rank: string | number | null, lp: number | null | undefined) {
  const apex = /^(MASTER|GRANDMASTER|CHALLENGER)$/i.test(String(tier));
  return `${englishTier(tier)}${rank && !apex ? ` ${rank}` : ''}${lp != null ? ` - ${lp}` : ''}`;
}

function PastSeasons({ seasons }: { seasons: SummonerSearch['pastSeasons'] }) {
  if (seasons.length === 0) return null;
  return <ul className="match-past-seasons" aria-label="지난 시즌 티어">
    {seasons.map(({ season, tier, rank, lp, highRank }) => <li key={season} data-tier={tier}>
      <AugmentTooltip anchorClassName="match-season-chip" tabIndex={0} text={() => <>
        <strong className="counter-tooltip-heading">시즌 {season.replace(/^S/i, '')}</strong>
        <span className="counter-tooltip-stat"><span>최종 티어</span><strong>
          {seasonTierText(tier, rank, lp)}
        </strong></span>
        {highRank && <span className="counter-tooltip-stat"><span>최고 티어</span><strong>
          {seasonTierText(highRank.tier, highRank.rank, highRank.lp)}
        </strong></span>}
      </>}>
        <span>{season}</span> {englishTier(tier)}
      </AugmentTooltip>
    </li>)}
  </ul>;
}

function CopyRiotId({ name, tag }: { name: string; tag: string }) {
  const [copied, setCopied] = useState<boolean | null>(null);
  useEffect(() => { setCopied(null); }, [name, tag]);
  const copy = () => {
    navigator.clipboard.writeText(`${name}#${tag}`).then(() => setCopied(true), () => setCopied(false));
  };
  return <AugmentTooltip anchorClassName="match-copy-name" placement="cursor" button={{ ariaLabel: `${name}#${tag} 복사`, onClick: copy }}
    text={copied === true ? '복사됨' : copied === false ? '복사하지 못했습니다' : '복사하기'}>
    {name}<small> #{tag}</small>
  </AugmentTooltip>;
}

const REFRESH_COOLDOWN_MS = 60_000;

function updatedText(updatedAt: string | null, now: number) {
  const time = updatedAt ? Date.parse(updatedAt) : NaN;
  if (Number.isNaN(time)) return '';
  const minutes = Math.max(0, Math.floor((now - time) / 60_000));
  const ago = minutes < 1 ? '방금' : minutes < 60 ? `${minutes}분 전` : minutes < 1440 ? `${Math.floor(minutes / 60)}시간 전` : `${Math.floor(minutes / 1440)}일 전`;
  return `최근 업데이트: ${ago}`;
}

function Profile({ summoner, data, refreshing, onRefresh, graphKey, onInGame }: { summoner: SummonerSearch; data?: GameData; refreshing: boolean; onRefresh: () => void; graphKey: number; onInGame: (id: RiotId) => void }) {
  const { profile } = summoner;
  // 협곡 게임 중일 때만 인게임 버튼을 켠다. 프로필을 열 때와 전적 갱신 뒤에 한 번씩 확인한다.
  const [playing, setPlaying] = useState(false);
  useEffect(() => {
    let cancelled = false;
    invoke<{ snapshot: { mapId: number | null } } | null>('ingame_snapshot', { riotId: { name: profile.gameName, tag: profile.tagLine } })
      .then(result => { if (!cancelled) setPlaying(result?.snapshot.mapId === 11); })
      .catch(() => { if (!cancelled) setPlaying(false); });
    return () => { cancelled = true; };
  }, [profile.gameName, profile.tagLine, graphKey]);
  const [cooldownEnd, setCooldownEnd] = useState(0);
  const [now, setNow] = useState(() => Date.now());
  const [graphOpen, setGraphOpen] = useState(false);
  // 한 번 열면 남겨 둔다. 다시 열 때 새로 불러오지 않는다.
  const [graphMounted, setGraphMounted] = useState(false);
  // undefined는 조회 중이거나 실패, null은 자유랭크 기록 없음.
  const [flex, setFlex] = useState<FlexRank | null | undefined>(undefined);
  useEffect(() => {
    let live = true;
    setFlex(undefined);
    matchSearchApi.flexRank({ name: profile.gameName, tag: profile.tagLine }).then(value => { if (live) setFlex(value); }, () => {});
    return () => { live = false; };
  }, [profile.gameName, profile.tagLine]);
  const wasRefreshing = useRef(refreshing);
  // 재사용 대기는 갱신이 끝나 새 데이터가 도착한 뒤부터 센다.
  useLayoutEffect(() => {
    if (wasRefreshing.current && !refreshing) {
      const done = Date.now();
      setNow(done);
      setCooldownEnd(done + REFRESH_COOLDOWN_MS);
    }
    wasRefreshing.current = refreshing;
  }, [refreshing]);
  const visible = useContext(WindowVisible);
  const cooldown = Math.max(0, Math.ceil((cooldownEnd - now) / 1000));
  useEffect(() => {
    if (!visible || !cooldownEnd) return;
    setNow(Date.now());
    if (cooldownEnd <= Date.now()) return;
    const timer = window.setInterval(() => setNow(Date.now()), 1000);
    return () => window.clearInterval(timer);
  }, [cooldownEnd, visible]);
  return <header className="match-profile">
    <PastSeasons seasons={summoner.pastSeasons} />
    <div className="match-identity">
      <div className="match-identity-icon">
        <MatchProfileIcon id={profile.profileIconId} />
        {profile.summonerLevel > 0 && <span className="match-identity-level" aria-label={`레벨 ${profile.summonerLevel}`}>{profile.summonerLevel}</span>}
      </div>
      <div>
        <h1><CopyRiotId name={profile.gameName} tag={profile.tagLine} /><FavoriteStar name={profile.gameName} tag={profile.tagLine} /></h1>
        <div className="match-identity-meta">
          <button type="button" className="match-button match-refresh-button" disabled={refreshing || cooldown > 0}
            aria-busy={refreshing} aria-label={refreshing ? '전적 갱신 중' : undefined} onClick={onRefresh}>
            <span>전적 갱신</span>
            {refreshing && <i className="match-refresh-spinner" aria-hidden="true" />}
          </button>
          <button type="button" className="match-button match-tier-graph-toggle" aria-expanded={graphOpen}
            onClick={() => { setGraphMounted(true); setGraphOpen(!graphOpen); }}>티어 그래프</button>
          <button type="button" className="match-button match-ingame-button" disabled={!playing}
            onClick={() => onInGame({ name: profile.gameName, tag: profile.tagLine })}>인게임</button>
        </div>
        <p className="match-refresh-status match-muted" role="status">
          {cooldown > 0 ? `갱신 가능 시간: ${cooldown >= 60 ? '1분' : `${cooldown}초`} 후` : updatedText(profile.updatedAt, now)}
        </p>
      </div>
    </div>
    <div className="match-ranked">
      <div className="match-ranked-queue">
      <h2>솔로랭크</h2>
      <div className="match-ranked-body">
        {typeof profile.tier !== 'number' && <TierEmblem tier={profile.tier} />}
        <div className="match-ranked-info">
          <strong className="match-ranked-title">{rankName(profile.tier, profile.rank)}</strong>
          <RankRecord tier={profile.tier} leaguePoints={profile.leaguePoints} wins={profile.wins} losses={profile.losses} />
        </div>
      </div>
      </div>
      {flex === null && <div className="match-ranked-queue">
        <h2>자유랭크</h2>
        <div className="match-ranked-body">
          <TierEmblem tier={null} />
          <div className="match-ranked-info">
            <strong className="match-ranked-title">{rankName(null, null)}</strong>
            <RankRecord tier={null} leaguePoints={null} wins={0} losses={0} />
          </div>
        </div>
      </div>}
      {flex && <div className="match-ranked-queue">
        <h2>자유랭크</h2>
        <div className="match-ranked-body">
          <TierEmblem tier={flex.tier} />
          <div className="match-ranked-info">
            <strong className="match-ranked-title">{rankName(flex.tier, flex.rank)}</strong>
            <RankRecord tier={flex.tier} leaguePoints={flex.leaguePoints} wins={flex.wins} losses={flex.losses} />
          </div>
        </div>
      </div>}
    </div>
    {graphMounted && <div className="match-tier-graph-fold" data-open={graphOpen} {...(!graphOpen && { inert: '' })}>
      <div><div className="match-tier-graph-panel"><TierGraph key={graphKey} summoner={summoner} /></div></div>
    </div>}
  </header>;
}

// 언랭크는 LP를 '-'로, 전적이 없으면 0승 0패 (0%)로 보여준다.
function RankRecord({ tier, leaguePoints, wins, losses }: {
  tier: string | number | null; leaguePoints: number | null; wins: number | null; losses: number | null;
}) {
  const unranked = rankName(tier, null) === '언랭크';
  const games = (wins ?? 0) + (losses ?? 0);
  return <>
    {(unranked || leaguePoints != null) && <span className="match-muted">{unranked ? '-' : leaguePoints} LP</span>}
    {(unranked || (wins != null && losses != null)) && <span className="match-muted">
      {wins ?? 0}승 {losses ?? 0}패 ({games > 0 ? (100 * (wins ?? 0) / games).toFixed(2) : 0}%)
    </span>}
  </>;
}

// CommunityDragon의 티어 그림을 여백을 잘라 200×156으로 앱에 담아 둔 것. 언랭크는 어두워서 그림 자체를 밝게 했다.
const TIER_EMBLEMS: Record<string, string> = {
  iron: ironEmblem, bronze: bronzeEmblem, silver: silverEmblem, gold: goldEmblem,
  platinum: platinumEmblem, emerald: emeraldEmblem, diamond: diamondEmblem,
  master: masterEmblem, grandmaster: grandmasterEmblem, challenger: challengerEmblem,
  unranked: unrankedEmblem,
};

function TierEmblem({ tier }: { tier: string | null }) {
  const src = TIER_EMBLEMS[tier?.toLowerCase() || 'unranked'];
  return src ? <img className="match-ranked-crest" alt="" aria-hidden="true" width={72} height={56} src={src} /> : null;
}

const MOST_PLAYED_ROWS = 7;
const mostPlayedQueues = [['RANKED', '전체 랭크'], ['SOLORANKED', '개인 랭크'], ['FLEXRANKED', '자유 랭크']] as const;

type MostPlayedResult = { data: MostPlayedChampion[] } | { error: unknown };

function MostPlayed({ summoner, data, queue, onQueueChange }: {
  summoner: SummonerSearch; data?: GameData; queue: MostPlayedQueue; onQueueChange: (queue: MostPlayedQueue) => void;
}) {
  const { gameName, tagLine } = summoner.profile;
  const [all, setAll] = useState(false);
  const [ranked, setRanked] = useState<MostPlayedResult>();
  const [flex, setFlex] = useState<MostPlayedResult>();
  const [attempt, setAttempt] = useState(0);

  // summoner는 전적 갱신 뒤 새 객체가 되므로 그때 다시 조회한다.
  useEffect(() => {
    let active = true;
    for (const [type, set] of [['RANKED', setRanked], ['FLEXRANKED', setFlex]] as const) {
      void matchSearchApi.mostChampions({ name: gameName, tag: tagLine }, type).then(
        data => { if (active) set({ data }); },
        error => { if (active) set({ error }); },
      );
    }
    return () => { active = false; };
  }, [gameName, tagLine, summoner, attempt]);

  const noFlex = !!flex && 'data' in flex && flex.data.length === 0;
  const shown = noFlex && queue === 'FLEXRANKED' ? 'RANKED' : queue;
  const result = shown === 'RANKED' ? ranked : flex;
  const champions = shown === 'SOLORANKED' ? summoner.mostPlayed : result && 'data' in result ? result.data : undefined;
  const label = mostPlayedQueues.find(([value]) => value === shown)?.[1];
  return <section className="match-most-played">
    <h2>이번 시즌 모스트</h2>
    <span className="select-box match-most-queue">
      <select aria-label="이번 시즌 모스트 큐" value={shown} onChange={event => {
        setAll(false);
        onQueueChange(event.target.value as MostPlayedQueue);
      }}>
        {mostPlayedQueues.map(([value, label]) => <option key={value} value={value}
          disabled={value === 'FLEXRANKED' && (flex === undefined || noFlex)}>{label}</option>)}
      </select>
    </span>
    <div className="match-most-box">
        {champions === undefined && !result && <>
          <p className="build-sr-only" role="status">{label} 기록을 불러오는 중입니다.</p>
          <MostPlayedRowsSkeleton />
        </>}
        {champions === undefined && result && <MatchRequestStatus result={result} loading=""
          retry={() => { setRanked(undefined); setFlex(undefined); setAttempt(previous => previous + 1); }} />}
      {champions?.length === 0 && <p className="match-status" role="status">이번 시즌 랭크 기록이 없습니다.</p>}
      {!!champions?.length && <ul>
        {(all ? champions : champions.slice(0, MOST_PLAYED_ROWS)).map(champion => {
          const { championId, counts, wins, losses, kills, deaths, assists, cs, gameLengthSecond } = champion;
          const games = wins + losses;
          const rate = games > 0 ? Math.round(100 * wins / games) : 0;
          const perfect = deaths === 0 && kills + assists > 0;
          const rating = ((kills + assists) / Math.max(1, deaths)).toFixed(2);
          const ratingTier = perfect ? 5 : Math.min(5, Math.max(2, Math.floor(Number(rating))));
          const averageKda = [kills, deaths, assists].map(total => (total / counts).toFixed(1)).join(' / ');
          return <li key={championId}>
            <span className="match-most-champion">
              <MatchChampion id={championId} data={data} label />
              <span className="match-most-name">
                <strong>{championName(championId, data)}</strong>
                {cs > 0 && gameLengthSecond > 0 && <small>CS {Math.round(cs / counts)} ({(cs / (gameLengthSecond / 60)).toFixed(1)})</small>}
              </span>
            </span>
            <span className="match-most-rating">
              <span data-tier={ratingTier}>{perfect ? '퍼펙트' : `${rating} 평점`}</span>
              <small>{averageKda}</small>
            </span>
            <span className="match-most-record">
              <strong data-rate={rate >= 60 ? 'high' : rate >= 50 ? 'mid' : 'low'}>{rate}%</strong>
              <small>{games}게임</small>
            </span>
          </li>;
        })}
      </ul>}
      {champions && champions.length > MOST_PLAYED_ROWS && <button type="button" className="match-most-toggle" aria-expanded={all} onClick={() => setAll(!all)}>
        {all ? '접기' : '더 보기'}
      </button>}
    </div>
  </section>;
}

type SearchProps = {
  onInGame: (id: RiotId) => void;
  riotId: RiotId; api: TierApi; gameData?: GameData; onBack: () => void; onHome: () => void; onSearch?: (name: string, tag: string) => void; onOpenChampion?: OpenMatchChampion;
};

export function MatchSearch(props: SearchProps) {
  return <SearchResults key={`${props.riotId.name}#${props.riotId.tag}`} {...props} />;
}

function SearchResults({ riotId, api, gameData, onSearch, onOpenChampion, onInGame, onHome }: SearchProps) {
  const [refreshes, setRefreshes] = useState(0);
  const [refreshing, setRefreshing] = useState(false);
  const [gamesKey, setGamesKey] = useState(0);
  const [mostQueue, setMostQueue] = useState<MostPlayedQueue>('RANKED');
  const request = useCallback(() => {
    const call = matchSearchApi.summoner(riotId, refreshes > 0);
    return call.finally(() => { setRefreshing(false); setGamesKey(refreshes); });
  }, [riotId, refreshes]);
  const { result, retry } = useMatchRequest(request);
  const catalog = useGameData(api, gameData);
  const data = catalog.result?.data;
  const summoner = result && 'data' in result ? result.data : undefined;
  const notFound = !!result && 'error' in result && result.error === 'notFound';
  useEffect(() => {
    if (summoner) {
      const { gameName, tagLine, profileIconId } = summoner.profile;
      rememberSummoner(gameName, tagLine, { iconId: profileIconId });
    }
  }, [summoner]);
  // 없는 소환사는 필터와 경기 목록 없이 안내만 보여 준다. 배치는 인게임 정보 대기 화면(.live-page)과 같다.
  if (notFound) return <section className="live-page" role="status">
    <img src={emptyEmote} alt="" width={120} height={120} decoding="async" />
    <h1>{riotId.name}#{riotId.tag} 소환사를 찾을 수 없습니다</h1>
    <p>이름과 태그를 확인해 주세요.</p>
    <button type="button" onClick={onHome}>메인으로 돌아가기</button>
  </section>;
  return <section className="match-search-page" aria-label="전적 검색" data-catalog-loading={!catalog.result || undefined}>
    {summoner ? <>
      <Profile onInGame={onInGame} summoner={summoner} data={data} refreshing={refreshing} graphKey={gamesKey}
        onRefresh={() => { setRefreshing(true); setRefreshes(previous => previous + 1); }} />
    </> : !result ? <>
      <p className="build-sr-only" role="status">소환사 프로필을 불러오는 중입니다.</p>
      <MatchProfileSkeleton name={riotId.name} tag={riotId.tag} />
    </> : <MatchRequestStatus result={result} loading="" retry={retry} />}
    {catalog.result?.failed && <div className="match-status" role="status">
      <p>게임 아이콘과 이름을 불러오지 못했습니다.</p>
      <button className="match-button" type="button" onClick={catalog.retry}>다시 시도</button>
    </div>}
    <GamePages key={gamesKey} riotId={riotId} data={data} onSearch={onSearch} onOpenChampion={onOpenChampion}
      side={summoner ? <MostPlayed summoner={summoner} data={data} queue={mostQueue} onQueueChange={setMostQueue} /> : !result && <MostPlayedSkeleton />} />
  </section>;
}
