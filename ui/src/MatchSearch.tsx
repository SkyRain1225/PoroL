import { invoke } from '@tauri-apps/api/core';
import { useCallback, useEffect, useLayoutEffect, useRef, useState } from 'react';
import { matchSearchApi, type FlexRank, type RiotId, type SummonerSearch } from './api/matchSearchApi';
import type { GameData, TierApi } from './api/tierApi';
import { useGameData } from './itemTooltip';
import { championName, MatchChampion, MatchProfileIcon, rankName } from './MatchSearchAssets';
import { GamePages } from './MatchSearchRow';
import { AugmentTooltip } from './Arena';
import { MatchRequestStatus, useMatchRequest } from './MatchSearchRequest';
import { FavoriteStar, rememberSummoner } from './SummonerSuggest';
import { TierGraph } from './MatchTierGraph';
import { MatchProfileSkeleton, MostPlayedSkeleton } from './Skeleton';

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
  const wins = profile.wins ?? 0;
  const losses = profile.losses ?? 0;
  // 게임 중일 때만 인게임 버튼을 보인다. 프로필을 열 때와 전적 갱신 뒤에 한 번씩 확인한다.
  const [playing, setPlaying] = useState(false);
  useEffect(() => {
    let cancelled = false;
    invoke('ingame_snapshot', { riotId: { name: profile.gameName, tag: profile.tagLine } })
      .then(result => { if (!cancelled) setPlaying(result != null); })
      .catch(() => { if (!cancelled) setPlaying(false); });
    return () => { cancelled = true; };
  }, [profile.gameName, profile.tagLine, graphKey]);
  const [cooldownEnd, setCooldownEnd] = useState(0);
  const [now, setNow] = useState(() => Date.now());
  const [graphOpen, setGraphOpen] = useState(false);
  // 한 번 열면 남겨 둔다. 다시 열 때 새로 불러오지 않는다.
  const [graphMounted, setGraphMounted] = useState(false);
  const [flex, setFlex] = useState<FlexRank | null>(null);
  useEffect(() => {
    let live = true;
    setFlex(null);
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
  const cooldown = Math.max(0, Math.ceil((cooldownEnd - now) / 1000));
  useEffect(() => {
    if (cooldownEnd <= Date.now()) return;
    const timer = window.setInterval(() => setNow(Date.now()), 1000);
    return () => window.clearInterval(timer);
  }, [cooldownEnd]);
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
          {playing && <button type="button" className="match-button"
            onClick={() => onInGame({ name: profile.gameName, tag: profile.tagLine })}>인게임</button>}
        </div>
        <p className="match-refresh-status match-muted" role="status">
          {cooldown > 0 ? `갱신 가능 시간: ${cooldown >= 60 ? '1분' : `${cooldown}초`} 후` : updatedText(profile.updatedAt, now)}
        </p>
      </div>
    </div>
    <div className="match-ranked">
      <div className="match-ranked-queue">
      <h2>솔로랭크</h2>
      <strong className="match-ranked-title">
        {typeof profile.tier === 'string' && profile.tier && <img className="match-ranked-crest" alt="" aria-hidden="true" width={28} height={28}
          src={`https://raw.communitydragon.org/latest/plugins/rcp-fe-lol-static-assets/global/default/images/ranked-mini-crests/${profile.tier.toLowerCase()}.svg`}
          onError={event => { event.currentTarget.style.display = 'none'; }} />}
        {rankName(profile.tier, profile.rank)}{profile.leaguePoints != null && ` · ${profile.leaguePoints} LP`}
      </strong>
      {profile.wins != null && profile.losses != null && <span className="match-muted">
        {wins}승 {losses}패{wins + losses > 0 && ` · 승률 ${Math.round(100 * wins / (wins + losses))}%`}
      </span>}
      </div>
      {flex && <div className="match-ranked-queue">
        <h2>자유랭크</h2>
        <strong className="match-ranked-title">
          {flex.tier && <img className="match-ranked-crest" alt="" aria-hidden="true" width={28} height={28}
            src={`https://raw.communitydragon.org/latest/plugins/rcp-fe-lol-static-assets/global/default/images/ranked-mini-crests/${flex.tier.toLowerCase()}.svg`}
            onError={event => { event.currentTarget.style.display = 'none'; }} />}
          {rankName(flex.tier, flex.rank)}{flex.leaguePoints != null && ` · ${flex.leaguePoints} LP`}
        </strong>
        <span className="match-muted">
          {flex.wins}승 {flex.losses}패{flex.wins + flex.losses > 0 && ` · 승률 ${Math.round(100 * flex.wins / (flex.wins + flex.losses))}%`}
        </span>
      </div>}
    </div>
    {graphMounted && <div className="match-tier-graph-fold" data-open={graphOpen} {...(!graphOpen && { inert: '' })}>
      <div><div className="match-tier-graph-panel"><TierGraph key={graphKey} summoner={summoner} /></div></div>
    </div>}
  </header>;
}

const MOST_PLAYED_ROWS = 7;

function MostPlayed({ champions, data }: { champions: SummonerSearch['mostPlayed']; data?: GameData }) {
  const [all, setAll] = useState(false);
  if (champions.length === 0) return null;
  return <section className="match-most-played">
    <h2>이번 시즌 모스트</h2>
    <ul>
      {(all ? champions : champions.slice(0, MOST_PLAYED_ROWS)).map(champion => {
        const games = champion.wins + champion.losses;
        const rate = games > 0 ? Math.round(100 * champion.wins / games) : 0;
        const kda = champion.deaths === 0 ? '퍼펙트' : ((champion.kills + champion.assists) / champion.deaths).toFixed(2);
        return <li key={champion.championId}>
          <MatchChampion id={champion.championId} data={data} label />
          <span className="match-most-name">
            <strong>{championName(champion.championId, data)}</strong>
            <small data-tier={champion.deaths === 0 ? 5 : Math.min(5, Math.max(2, Math.floor(Number(kda))))}>KDA {kda}</small>
          </span>
          <span className="match-most-record">
            <strong data-rate={rate >= 60 ? 'high' : rate >= 50 ? 'mid' : 'low'}>{rate}%</strong>
            <small>{champion.wins + champion.losses}게임</small>
          </span>
        </li>;
      })}
    </ul>
    {champions.length > MOST_PLAYED_ROWS && <button type="button" className="match-most-toggle" aria-expanded={all} onClick={() => setAll(!all)}>
      {all ? '접기' : '더 보기'}
    </button>}
  </section>;
}

type SearchProps = {
  onInGame: (id: RiotId) => void;
  riotId: RiotId; api: TierApi; gameData?: GameData; onBack: () => void; onSearch?: (name: string, tag: string) => void;
};

export function MatchSearch(props: SearchProps) {
  return <SearchResults key={`${props.riotId.name}#${props.riotId.tag}`} {...props} />;
}

function SearchResults({ riotId, api, gameData, onSearch, onInGame }: SearchProps) {
  const [refreshes, setRefreshes] = useState(0);
  const [refreshing, setRefreshing] = useState(false);
  const [gamesKey, setGamesKey] = useState(0);
  const request = useCallback(() => {
    const call = matchSearchApi.summoner(riotId, refreshes > 0);
    return call.finally(() => { setRefreshing(false); setGamesKey(refreshes); });
  }, [riotId, refreshes]);
  const { result, retry } = useMatchRequest(request);
  const catalog = useGameData(api, gameData);
  const data = catalog.result?.data;
  const summoner = result && 'data' in result ? result.data : undefined;
  useEffect(() => {
    if (summoner) rememberSummoner(summoner.profile.gameName, summoner.profile.tagLine);
  }, [summoner]);
  return <section className="match-search-page" aria-label="전적 검색">
    {!summoner && <div className="match-search-toolbar"><strong>{riotId.name}#{riotId.tag}</strong></div>}
    {summoner ? <>
      <Profile onInGame={onInGame} summoner={summoner} data={data} refreshing={refreshing} graphKey={gamesKey}
        onRefresh={() => { setRefreshing(true); setRefreshes(previous => previous + 1); }} />
    </> : !result ? <>
      <p className="build-sr-only" role="status">소환사 프로필을 불러오는 중입니다.</p>
      <MatchProfileSkeleton />
    </> : <MatchRequestStatus result={result} loading="" retry={retry} />}
    {catalog.result?.failed && <div className="match-status" role="status">
      <p>게임 아이콘과 이름을 불러오지 못했습니다.</p>
      <button className="match-button" type="button" onClick={catalog.retry}>다시 시도</button>
    </div>}
    <GamePages key={gamesKey} riotId={riotId} data={data} onSearch={onSearch}
      side={summoner ? <MostPlayed champions={summoner.mostPlayed} data={data} /> : !result && <MostPlayedSkeleton />} />
  </section>;
}
