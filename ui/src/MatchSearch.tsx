import { useCallback, useEffect, useRef, useState, type ReactNode } from 'react';
import { matchSearchApi, type FlexRank, type RiotId, type SummonerSearch } from './api/matchSearchApi';
import type { GameData, TierApi } from './api/tierApi';
import { useGameData } from './itemTooltip';
import { championName, MatchChampion, MatchProfileIcon, rankName } from './MatchSearchAssets';
import { GamePages } from './MatchSearchRow';
import { AugmentTooltip } from './Arena';
import { MatchRequestStatus, useMatchRequest } from './MatchSearchRequest';
import { FavoriteStar, rememberSummoner } from './SummonerSuggest';
import { TierGraph } from './MatchTierGraph';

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

function Profile({ summoner, data, refreshing, onRefresh }: { summoner: SummonerSearch; data?: GameData; refreshing: boolean; onRefresh: () => void }) {
  const { profile } = summoner;
  const wins = profile.wins ?? 0;
  const losses = profile.losses ?? 0;
  const [cooldownEnd, setCooldownEnd] = useState(0);
  const [now, setNow] = useState(() => Date.now());
  const [graphOpen, setGraphOpen] = useState(false);
  const [flex, setFlex] = useState<FlexRank | null>(null);
  useEffect(() => {
    let live = true;
    setFlex(null);
    matchSearchApi.flexRank({ name: profile.gameName, tag: profile.tagLine }).then(value => { if (live) setFlex(value); }, () => {});
    return () => { live = false; };
  }, [profile.gameName, profile.tagLine]);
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
          <button type="button" className="match-button" disabled={refreshing || cooldown > 0}
            onClick={() => { setCooldownEnd(Date.now() + REFRESH_COOLDOWN_MS); setNow(Date.now()); onRefresh(); }}>
            {refreshing ? '갱신 중…' : '전적 갱신'}
          </button>
          <button type="button" className="match-button match-tier-graph-toggle" aria-expanded={graphOpen}
            onClick={() => setGraphOpen(open => !open)}>티어 그래프</button>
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
    {summoner.mostPlayed.length > 0 && <section className="match-most-played">
      <h2>이번 시즌 모스트</h2>
      <MostPlayedScroller><ul>
        {summoner.mostPlayed.map(champion => {
          const games = champion.wins + champion.losses;
          const kda = champion.deaths === 0 ? '퍼펙트' : ((champion.kills + champion.assists) / champion.deaths).toFixed(2);
          return <li key={champion.championId}>
            <MatchChampion id={champion.championId} data={data} label />
            <span>
              <strong>{championName(champion.championId, data)}</strong>
              <small className="match-muted">{champion.wins}승 {champion.losses}패{games > 0 && ` · ${Math.round(100 * champion.wins / games)}%`} · KDA {kda}</small>
            </span>
          </li>;
        })}
      </ul></MostPlayedScroller>
    </section>}
    {graphOpen && <div className="match-tier-graph-panel"><TierGraph summoner={summoner} /></div>}
  </header>;
}

function MostPlayedScroller({ children }: { children: ReactNode }) {
  const box = useRef<HTMLDivElement>(null);
  const [edge, setEdge] = useState({ start: true, end: true });
  const update = useCallback(() => {
    const el = box.current;
    if (el) setEdge({ start: el.scrollLeft <= 1, end: el.scrollLeft + el.clientWidth >= el.scrollWidth - 1 });
  }, []);
  useEffect(() => {
    const el = box.current;
    if (!el) return;
    update();
    const observer = new ResizeObserver(update);
    observer.observe(el);
    return () => observer.disconnect();
  }, [update]);
  const go = (dir: number) => {
    const el = box.current;
    if (!el) return;
    const items = Array.from(el.querySelectorAll('li'));
    const view = el.scrollLeft + el.clientWidth;
    if (dir > 0) {
      const last = items.filter(item => item.offsetLeft < view - 1).pop();
      const target = last && last.offsetLeft > el.scrollLeft + 1 ? last.offsetLeft : el.scrollLeft + el.clientWidth * 0.8;
      el.scrollTo({ left: target, behavior: 'smooth' });
    } else {
      const first = items.find(item => item.offsetLeft + item.offsetWidth > el.scrollLeft + 1);
      const target = first && first.offsetLeft + first.offsetWidth < view - 1 ? first.offsetLeft + first.offsetWidth - el.clientWidth : el.scrollLeft - el.clientWidth * 0.8;
      el.scrollTo({ left: target, behavior: 'smooth' });
    }
  };
  return <div className="match-most-scroller" data-start={edge.start} data-end={edge.end}>
    <button type="button" aria-label="이전 챔피언" hidden={edge.start && edge.end} disabled={edge.start} onClick={() => go(-1)}>‹</button>
    <div ref={box} className="match-most-track" onScroll={update}>{children}</div>
    <button type="button" aria-label="다음 챔피언" hidden={edge.start && edge.end} disabled={edge.end} onClick={() => go(1)}>›</button>
  </div>;
}

type SearchProps = {
  riotId: RiotId; api: TierApi; gameData?: GameData; onBack: () => void; onSearch?: (name: string, tag: string) => void;
};

export function MatchSearch(props: SearchProps) {
  return <SearchResults key={`${props.riotId.name}#${props.riotId.tag}`} {...props} />;
}

function SearchResults({ riotId, api, gameData, onSearch }: SearchProps) {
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
      <Profile summoner={summoner} data={data} refreshing={refreshing}
        onRefresh={() => { setRefreshing(true); setRefreshes(previous => previous + 1); }} />
    </> : <MatchRequestStatus result={result} loading="소환사 프로필을 불러오는 중입니다." retry={retry} />}
    {catalog.result?.failed && <div className="match-status" role="status">
      <p>게임 아이콘과 이름을 불러오지 못했습니다.</p>
      <button className="match-button" type="button" onClick={catalog.retry}>다시 시도</button>
    </div>}
    <GamePages key={gamesKey} riotId={riotId} data={data} onSearch={onSearch} />
  </section>;
}
