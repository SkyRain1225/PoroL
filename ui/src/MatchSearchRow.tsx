import { useCallback, useEffect, useRef, useState } from 'react';
import { AugmentTooltip } from './Arena';
import { matchSearchApi, type OpggGame, type OpggPage, type RiotId } from './api/matchSearchApi';
import type { GameData } from './api/tierApi';
import bottomIcon from './assets/lanes/bottom.svg';
import jungleIcon from './assets/lanes/jungle.svg';
import midIcon from './assets/lanes/middle.svg';
import topIcon from './assets/lanes/top.svg';
import supportIcon from './assets/lanes/utility.svg';
import { championName, MatchAsset, MatchChampion } from './MatchSearchAssets';

const queues: Record<number, string> = {
  400: '일반 교차 선택', 420: '솔로랭크', 430: '일반', 440: '자유랭크', 450: '칼바람 나락',
  480: '신속 대전', 490: '빠른 대전', 700: '격전', 720: '칼바람 격전', 1700: '아레나',
};
const relativeTime = new Intl.RelativeTimeFormat('ko-KR');

function timeAgo(timestamp: number) {
  const minutes = Math.floor(Math.max(0, Date.now() - timestamp) / 60_000);
  if (minutes < 1) return '방금';
  if (minutes < 60) return relativeTime.format(-minutes, 'minute');
  if (minutes < 1440) return relativeTime.format(-Math.floor(minutes / 60), 'hour');
  return relativeTime.format(-Math.floor(minutes / 1440), 'day');
}

export function MatchSearchRow({ game, data, onSearch, enterIndex }: { game: OpggGame; data?: GameData; onSearch?: (name: string, tag: string) => void; enterIndex?: number }) {
  const { me, lengthSeconds, queueId } = game;
  const runes = [me.runePrimary, me.runeSecondary];
  const outcome = game.win == null ? (game.remake ? '다시하기' : '결과 미상') : (game.win ? '승리' : '패배');
  return <li className="match-row-game" data-win={game.win ?? undefined} data-enter={enterIndex != null || undefined} style={enterIndex != null ? { '--enter-index': enterIndex } as React.CSSProperties : undefined}>
    <div className="match-row-meta">
      <strong>{outcome}</strong>
      <span>{queueId == null ? '큐 미상' : queues[queueId] ?? `큐 #${queueId}`}</span>
      <span>{Math.floor(lengthSeconds / 60)}분 {lengthSeconds % 60}초</span>
      <time dateTime={new Date(game.createdAt).toISOString()}>{timeAgo(game.createdAt)}</time>
    </div>
    <div className="match-row-build">
      <div className="match-row-performance">
        <span className="match-row-portrait">
          <MatchChampion id={me.championId} data={data} label />
          {me.level != null && <small aria-label={`레벨 ${me.level}`}>{me.level}</small>}
        </span>
        <div className="match-row-loadout">
          {[0, 1].map(i => <MatchAsset key={i} kind="spells" id={me.spells[i]} data={data} />)}
        </div>
        <div className="match-row-loadout">
          {runes.map((id, i) => <MatchAsset key={i} kind="runes" id={id ?? undefined} data={data} />)}
        </div>
        <div className="match-row-stats">
          <strong aria-label={`${me.kills}킬 ${me.deaths}데스 ${me.assists}어시스트`}>{me.kills} / {me.deaths} / {me.assists}</strong>
          <span>{me.cs} CS{lengthSeconds > 0 && ` · 분당 ${(60 * me.cs / lengthSeconds).toFixed(1)}`}</span>
        </div>
      </div>
      <div className="match-row-items">{me.items.map((id, i) => <MatchAsset key={i} id={id} data={data} />)}</div>
      <div className="match-row-marks">
        {me.lpChange != null && <span>{me.lpChange > 0 && '+'}{me.lpChange} LP</span>}
        {me.opScoreRank != null && me.opScoreRank > 0 && <span aria-label={`OP 스코어 ${me.opScoreRank}등`}>
          {me.opScoreRank}등{me.opScoreRank === 1 && game.win && ' / MVP'}
        </span>}
      </div>
    </div>
    <div className="match-row-teams">
      {Array.from(new Set(game.players.map(player => player.teamKey))).sort().map(team =>
        <ul key={team} aria-label={team === 'BLUE' ? '블루 팀' : team === 'RED' ? '레드 팀' : team}>
          {game.players.filter(player => player.teamKey === team).map((player, i) =>
            <li key={player.puuid || i} data-me={!!me.puuid && player.puuid === me.puuid}>
              <AugmentTooltip anchorClassName={`match-row-person${player.gameName && player.tagLine && onSearch ? ' is-link' : ''}`}
                onClick={player.gameName && player.tagLine && onSearch ? () => onSearch(player.gameName, player.tagLine) : undefined} text={() => <>
                <strong className="counter-tooltip-heading">{player.gameName}{player.tagLine && `#${player.tagLine}`}</strong>
              </>}>
                <MatchChampion id={player.championId} data={data} />
                <span>{player.gameName || championName(player.championId, data)}</span>
              </AugmentTooltip>
            </li>)}
        </ul>)}
    </div>
  </li>;
}

const positions: [string, string, string][] = [['TOP', '탑', topIcon], ['JUNGLE', '정글', jungleIcon], ['MID', '미드', midIcon], ['ADC', '원딜', bottomIcon], ['SUPPORT', '서폿', supportIcon]];

function RecentSummary({ games, data, onSearch }: { games: OpggGame[]; data?: GameData; onSearch?: (name: string, tag: string) => void }) {
  const played = games.filter(game => game.win != null && !game.remake);
  if (played.length === 0) return null;
  const wins = played.filter(game => game.win).length;
  const sum = (pick: (p: OpggGame['me']) => number) => played.reduce((total, game) => total + pick(game.me), 0);
  const [k, d, a] = [sum(p => p.kills), sum(p => p.deaths), sum(p => p.assists)];
  const teamKills = played.reduce((total, game) =>
    total + game.players.filter(p => p.teamKey === game.me.teamKey).reduce((n, p) => n + p.kills, 0), 0);
  const n = played.length;
  const mates = new Map<string, { name: string; tag: string; games: number; wins: number }>();
  for (const game of played) for (const p of game.players) {
    if (p.teamKey !== game.me.teamKey || p.puuid === game.me.puuid || !p.gameName) continue;
    const entry = mates.get(p.puuid) ?? { name: p.gameName, tag: p.tagLine, games: 0, wins: 0 };
    entry.games++; entry.wins += game.win ? 1 : 0;
    mates.set(p.puuid, entry);
  }
  const teammates = [...mates.values()].filter(m => m.games >= 2).sort((x, y) => y.games - x.games || y.wins - x.wins).slice(0, 4);
  const rate = Math.round(wins / n * 100);
  const champions = new Map<number, { games: number; wins: number; k: number; d: number; a: number }>();
  for (const game of played) {
    const entry = champions.get(game.me.championId) ?? { games: 0, wins: 0, k: 0, d: 0, a: 0 };
    entry.games++; entry.wins += game.win ? 1 : 0;
    entry.k += game.me.kills; entry.d += game.me.deaths; entry.a += game.me.assists;
    champions.set(game.me.championId, entry);
  }
  const topChampions = [...champions.entries()].sort((x, y) => y[1].games - x[1].games).slice(0, 3);
  const ranked = played.filter(game => game.queueId === 420 || game.queueId === 440);
  const positionCount = positions.map(([key]) => ranked.filter(game => game.me.position === key).length);
  const maxPosition = Math.max(1, ...positionCount);
  const countAt = (i: number) => positionCount[i] ?? 0;
  const kda = (kills: number, deaths: number, assists: number) => deaths === 0 ? '퍼펙트' : ((kills + assists) / deaths).toFixed(2);
  return <section className="match-summary" aria-label="최근 게임 요약">
    <div className="match-summary-rate">
      <div className="match-summary-graph">
        <small>{n}게임 {wins}승 {n - wins}패</small>
        <div className="match-summary-donut" style={{ '--rate': `${rate}%` } as React.CSSProperties} role="img" aria-label={`승률 ${rate}%`}>
          <strong>{rate}%</strong>
        </div>
      </div>
      <div className="match-summary-kda">
        <span>{(k / n).toFixed(1)} / <em>{(d / n).toFixed(1)}</em> / {(a / n).toFixed(1)}</span>
        <strong>{kda(k, d, a)}{d > 0 && ' : 1'}</strong>
        {teamKills > 0 && <small>킬관여 {Math.round((k + a) / teamKills * 100)}%</small>}
      </div>
    </div>
    <div className="match-summary-champions">
      <h3>모스트 챔피언 (최근 {n}게임)</h3>
      <ul>
        {topChampions.map(([id, c]) => <li key={id}>
          <MatchChampion id={id} data={data} />
          <div>
            <span data-good={c.wins / c.games >= 0.5}>{Math.round(c.wins / c.games * 100)}%</span>
            <small>{c.wins}승 {c.games - c.wins}패</small>
            <small>{kda(c.k, c.d, c.a)}{c.d > 0 && ':1'} 평점</small>
          </div>
        </li>)}
      </ul>
    </div>
    <div className="match-summary-positions">
      <h3>선호 포지션 (랭크)</h3>
      <ul>
        {positions.map(([key, label, icon], i) => {
          const share = Math.round(countAt(i) / Math.max(1, positionCount.reduce((a, b) => a + b, 0)) * 100);
          return <li key={key}>
            <AugmentTooltip anchorClassName="match-position-item" tooltipClassName="match-position-tooltip" text={<>
              <div className="counter-tooltip-heading"><strong>{label}</strong></div>
              <div className="counter-tooltip-stat"><span>{countAt(i)}게임</span><strong>{share}%</strong></div>
            </>}>
              <span style={{ '--h': `${countAt(i) / maxPosition * 100}%` } as React.CSSProperties} />
              <span className="lane-icon" role="img" aria-label={label} style={{ maskImage: `url("${icon}")` }} />
            </AugmentTooltip>
          </li>;
        })}
      </ul>
    </div>
    <div className="match-summary-mates">
      <h3>함께한 소환사</h3>
      {teammates.length === 0 ? <p>2게임 이상 함께한 소환사가 없습니다.</p> : <ul>
        {teammates.map(m => <li key={`${m.name}#${m.tag}`}>
          <button type="button" disabled={!onSearch || !m.tag} onClick={() => onSearch?.(m.name, m.tag)}>
            <strong>{m.name}</strong>
            <small>{m.games}게임 · <span data-good={m.wins / m.games >= 0.5}>{Math.round(m.wins / m.games * 100)}%</span></small>
          </button>
        </li>)}
      </ul>}
    </div>
  </section>;
}

export function GamePages({ riotId, data, onSearch }: { riotId: RiotId; data?: GameData; onSearch?: (name: string, tag: string) => void }) {
  const [page, setPage] = useState<OpggPage>({ games: [], nextCursor: null });
  const [status, setStatus] = useState<'loading' | 'ready' | 'failed'>('loading');
  const pending = useRef(false);
  const generation = useRef(0);
  const revealFrom = useRef<number | null>(null);
  const { name, tag } = riotId;
  const load = useCallback(async (cursor: string | null) => {
    if (pending.current) return;
    const current = generation.current;
    pending.current = true;
    setStatus('loading');
    try {
      const next = await matchSearchApi.opggGames({ name, tag }, cursor);
      if (current !== generation.current) return;
      setPage(previous => {
        revealFrom.current = cursor ? previous.games.length : null;
        const games = new Map((cursor ? previous.games : []).map(game => [game.gameId, game]));
        for (const game of next.games) games.set(game.gameId, game);
        return { games: [...games.values()], nextCursor: next.nextCursor === cursor ? null : next.nextCursor };
      });
      setStatus('ready');
    } catch {
      if (current === generation.current) setStatus('failed');
    } finally {
      if (current === generation.current) pending.current = false;
    }
  }, [name, tag]);
  useEffect(() => {
    let active = true;
    void Promise.resolve().then(() => { if (active) void load(null); });
    return () => { active = false; generation.current++; pending.current = false; };
  }, [load]);

  return <>
    <RecentSummary games={page.games} data={data} onSearch={onSearch} />
    <h2 className="match-recent-title">최근 경기 {page.games.length > 0 && <small>{page.games.length}경기</small>}</h2>
    {page.games.length > 0 && <ol className="match-results">
      {page.games.map((game, i) => <MatchSearchRow key={game.gameId} game={game} data={data} onSearch={onSearch} enterIndex={revealFrom.current != null && i >= revealFrom.current ? i - revealFrom.current : undefined} />)}
    </ol>}
    {status === 'loading' && page.games.length === 0 && <p className="match-status" role="status">경기를 불러오는 중입니다.</p>}
    {status === 'failed' && <p className="match-status" role="status">OP.GG에서 경기 목록을 불러오지 못했습니다.</p>}
    {status === 'ready' && page.games.length === 0 && <p className="match-status">최근 경기 기록이 없습니다.</p>}
    {(status === 'failed' || page.nextCursor) && <div className="match-more">
      <button className="match-more-button" type="button" data-loading={status === 'loading' || undefined} aria-busy={status === 'loading'} disabled={status === 'loading'} onClick={() => void load(page.nextCursor)}>
        <span className="match-more-label">{status === 'failed' ? '다시 시도' : <>더보기<svg viewBox="0 0 16 16" aria-hidden="true"><path d="M3.5 6l4.5 4.5L12.5 6" /></svg></>}</span>
        <span className="match-more-spinner" role="status" aria-label="불러오는 중" />
      </button>
    </div>}
  </>;
}
