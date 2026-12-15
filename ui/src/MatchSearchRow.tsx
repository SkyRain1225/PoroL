import { useCallback, useEffect, useId, useLayoutEffect, useRef, useState } from 'react';
import { ArenaAugments } from './ArenaAugments';
import { AugmentTooltip } from './Arena';
import { arenaTeamIcon, arenaTeams } from './arenaTeams';
import { matchSearchApi, type FowLpGame, type OpggGame, type OpggPage, type OpggPlayer, type RiotId } from './api/matchSearchApi';
import type { GameData, Lane } from './api/tierApi';
import bottomIcon from './assets/lanes/bottom.svg';
import jungleIcon from './assets/lanes/jungle.svg';
import midIcon from './assets/lanes/middle.svg';
import topIcon from './assets/lanes/top.svg';
import supportIcon from './assets/lanes/utility.svg';
import { tierCrest, championName, MatchAsset, MatchChampion, MatchProfileIcon } from './MatchSearchAssets';
import { MatchSearchBuild, type MatchBuildState } from './MatchSearchBuild';
import { MatchPlayerName, MatchSearchDetail, positionRank } from './MatchSearchDetail';
import { MatchRowsSkeleton } from './Skeleton';

// 라인전 비율은 라인이 있는 큐에서만 의미가 있다
const laneQueues = new Set([400, 420, 430, 440, 480, 490, 700]);
const arenaQueues = new Set([1700, 1710, 1740, 1750]);
const queues: Record<number, string> = {
  400: '일반', 420: '솔로랭크', 430: '일반', 440: '자유랭크', 450: '칼바람 나락',
  480: '신속 대전', 490: '빠른 대전', 700: '격전', 720: '칼바람 격전', 1700: '아레나', 1710: '아레나', 1740: '아레나', 1750: '아레나',
};
const queueFilters = [
  ['total', '전체'], ['SOLORANKED', '솔로랭크'], ['FLEXRANKED', '자유랭크'], ['NORMAL', '일반'], ['ARAM', '칼바람'], ['ARENA', '아레나'],
] as const;
const relativeTime = new Intl.RelativeTimeFormat('ko-KR');

const tiers: Record<string, string> = {
  IRON: '아이언', BRONZE: '브론즈', SILVER: '실버', GOLD: '골드', PLATINUM: '플래티넘', EMERALD: '에메랄드',
  DIAMOND: '다이아몬드', MASTER: '마스터', GRANDMASTER: '그랜드마스터', CHALLENGER: '챌린저',
};
const tierName = (tier: string) => tiers[tier.toUpperCase()] ?? tier;
const multiKills: Record<number, string> = { 2: '더블킬', 3: '트리플킬', 4: '쿼드라킬', 5: '펜타킬', 6: '헥사킬' };

function badges(me: OpggGame['me'], game: OpggGame) {
  if (game.remake) return [];
  const multiKill = multiKills[me.largestMultiKill ?? 0];
  return [
    multiKill && { kind: 'multikill', label: multiKill },
    me.isOpscoreMaxInTeam && game.win != null && (game.win ? { kind: 'mvp', label: 'MVP' } : { kind: 'ace', label: 'ACE' }),
    me.keyword === 'UNSTOPPABLE' && { kind: 'unstoppable', label: '저지불가' },
  ].filter(badge => !!badge);
}

function timeAgo(timestamp: number) {
  const minutes = Math.floor(Math.max(0, Date.now() - timestamp) / 60_000);
  if (minutes < 1) return '방금';
  if (minutes < 60) return relativeTime.format(-minutes, 'minute');
  if (minutes < 1440) return relativeTime.format(-Math.floor(minutes / 60), 'hour');
  const days = Math.floor(minutes / 1440);
  if (days < 7) return relativeTime.format(-days, 'day');
  if (days < 30) return relativeTime.format(-Math.floor(days / 7), 'week');
  return relativeTime.format(-Math.floor(days / 30), 'month');
}

function ArenaTeams({ game, data, onSearch }: {
  game: OpggGame;
  data?: GameData;
  onSearch?: (name: string, tag: string) => void;
}) {
  const teams = new Map<string, { players: OpggPlayer[]; placement: number | null }>();
  for (const player of game.players) {
    const team = teams.get(player.teamKey) ?? { players: [], placement: null };
    team.players.push(player);
    team.placement ??= player.placement;
    teams.set(player.teamKey, team);
  }
  const rankedTeams = [...teams].sort(([, a], [, b]) => (a.placement ?? Infinity) - (b.placement ?? Infinity));

  const ownTeamIndex = rankedTeams.findIndex(([key]) => key === game.me.teamKey);
  const visibleTeams = rankedTeams.length <= 6 ? rankedTeams
    : [...rankedTeams.slice(0, 3), rankedTeams[ownTeamIndex >= 4 ? ownTeamIndex : 3]!];

  return <div className="match-row-teams match-row-arena-teams">
    {visibleTeams.map(([key, team]) =>
      <ul key={key} data-own-team={key === game.me.teamKey || undefined} aria-label={arenaTeams.get(key)?.[0]}>
        <li className="match-row-arena-rank">{team.placement == null ? '–' : `#${team.placement}`}</li>
        {team.players.map((player, index) =>
          <li key={player.puuid || index} data-me={!!game.me.puuid && player.puuid === game.me.puuid}>
            <MatchPlayerName player={player} data={data} onSearch={onSearch} showChampion />
          </li>)}
      </ul>)}
  </div>;
}

const matchViews = [['detail', '상세'], ['build', '빌드']] as const;
type MatchView = typeof matchViews[number][0];

export type OpenMatchChampion = (championId: number, name: string, button: HTMLButtonElement, lane?: Lane) => void;

const positionLanes: Record<string, Lane> = { TOP: 'top', JUNGLE: 'jungle', MID: 'mid', ADC: 'bottom', SUPPORT: 'support' };

export function MatchSearchRow({ game, riotId, data, onSearch, onOpenChampion, enterIndex }: {
  game: OpggGame; riotId?: RiotId; data?: GameData; onSearch?: (name: string, tag: string) => void; onOpenChampion?: OpenMatchChampion; enterIndex?: number;
}) {
  const [foldState, setFoldState] = useState<'closed' | 'open' | 'closing'>('closed');
  const [view, setView] = useState<MatchView>('detail');
  const [build, setBuild] = useState<MatchBuildState>({ status: 'idle' });
  const mounted = useRef(false);
  const buildPending = useRef(false);
  const foldId = useId();
  const fold = useRef<HTMLDivElement>(null);
  const open = foldState === 'open';
  const buildOpen = open && view === 'build';

  useLayoutEffect(() => {
    mounted.current = true;
    return () => { mounted.current = false; };
  }, []);

  useLayoutEffect(() => {
    if (foldState !== 'closing' || !fold.current) return;
    const animations = fold.current.getAnimations();
    if (!animations.length) {
      setFoldState('closed');
      return;
    }
    let active = true;
    void Promise.allSettled(animations.map(animation => animation.finished)).then(() => {
      if (active) setFoldState(current => current === 'closing' ? 'closed' : current);
    });
    return () => { active = false; };
  }, [foldState]);

  const { me, lengthSeconds, queueId } = game;
  const arena = me.placement != null;
  const canBuild = !arena && !arenaQueues.has(queueId ?? 0) && !game.remake;
  async function loadBuild() {
    if (buildPending.current || build.status === 'ready') return;
    buildPending.current = true;
    setBuild({ status: 'loading' });
    try {
      const value = await matchSearchApi.opggBuild(riotId ?? { name: me.gameName, tag: me.tagLine }, {
        gameId: game.gameId, version: game.version, createdAt: game.createdAtRaw, puuid: me.puuid,
      });
      if (mounted.current) setBuild({ status: 'ready', value });
    } catch {
      if (mounted.current) setBuild({ status: 'failed' });
    } finally {
      buildPending.current = false;
    }
  }

  function selectView(next: MatchView) {
    setView(next);
    if (next === 'build' && build.status === 'idle') void loadBuild();
  }

  function toggleBuild() {
    if (buildOpen) {
      setFoldState('closing');
    } else {
      selectView('build');
      setFoldState('open');
    }
  }

  function toggleDetail() {
    if (open) {
      setFoldState('closing');
    } else {
      selectView('detail');
      setFoldState('open');
    }
  }

  const arenaTeam = arena ? arenaTeams.get(me.teamKey) : undefined;
  const runes = [me.runeKeystone ?? me.runePrimary, me.runeSecondary];
  const loadout = <>
    <div className="match-row-loadout">
      {[0, 1].map(i => <MatchAsset key={i} kind="spells" id={me.spells[i]} data={data} />)}
    </div>
    <div className="match-row-loadout">
      {runes.map((id, i) => <MatchAsset key={i} kind="runes" id={id ?? undefined} data={data} />)}
    </div>
  </>;
  const teamKills = game.players.filter(p => p.teamKey === me.teamKey).reduce((n, p) => n + p.kills, 0);
  const outcome = game.win == null ? (game.remake ? '다시하기' : '결과 미상') : (game.win ? '승리' : '패배');
  const win = me.placement != null ? me.placement <= 3 : game.win;
  return <li className="match-row-game" data-win={win ?? undefined} data-enter={enterIndex != null || undefined}
    style={enterIndex != null ? { '--enter-index': enterIndex } as React.CSSProperties : undefined}>
    <div className="match-row-overview" data-arena={arena || undefined}>
      <div className="match-row-meta">
        <strong>{queueId == null ? '큐 미상' : queues[queueId] ?? `큐 #${queueId}`}</strong>
        <time dateTime={new Date(game.createdAt).toISOString()}>{timeAgo(game.createdAt)}</time>
        {/* LP가 없어도 한 줄을 비워 둬 큐·시간과 승패·길이가 같은 간격으로 떨어지게 한다. */}
        {!arena && <span className="match-row-lp">{me.lpChange == null ? '\u00a0' : `${me.lpChange > 0 ? '+' : ''}${me.lpChange} LP`}</span>}
        {arena ? <b className="match-row-place">{me.placement}등</b> : <b>{outcome}</b>}
        <span>{Math.floor(lengthSeconds / 60)}분 {lengthSeconds % 60}초</span>
      </div>
      <div className="match-row-build">
        <div className="match-row-performance">
          <span className="match-row-portrait">
            {onOpenChampion && laneQueues.has(queueId ?? 0)
              ? <button type="button" className="match-row-champion-open" data-champion-id={me.championId}
                aria-label={`${championName(me.championId, data)} 빌드 보기`}
                onClick={event => onOpenChampion(me.championId, championName(me.championId, data), event.currentTarget,
                  positionLanes[me.position ?? ''])}>
                <MatchChampion id={me.championId} data={data} />
              </button>
              : <MatchChampion id={me.championId} data={data} label />}
            {me.level != null && <small aria-label={`레벨 ${me.level}`}>{me.level}</small>}
          </span>
          {/* Keep the focusable tooltip anchors beside the button. Both columns share its click area. */}
          {arena ? <ArenaAugments ids={me.augments} /> : canBuild ?
            <div className="match-row-build-trigger" onClick={event => {
              if (event.target instanceof Node && event.currentTarget.contains(event.target)) toggleBuild();
            }}>
              <button type="button" aria-expanded={buildOpen} aria-controls={foldId}
                aria-label={buildOpen ? '빌드 닫기' : '빌드 보기'} />
              {loadout}
            </div> : loadout}
          <div className="match-row-stats">
            <strong aria-label={`${me.kills}킬 ${me.deaths}데스 ${me.assists}어시스트`}>{me.kills} <i>/</i> <em>{me.deaths}</em> <i>/</i> {me.assists}</strong>
            <span>{me.deaths === 0 && me.kills + me.assists > 0 ? '퍼펙트' : `${((me.kills + me.assists) / Math.max(1, me.deaths)).toFixed(2)}`} 평점</span>
          </div>
        </div>
        <div className="match-row-gear">
          <div className="match-row-items">{me.items.map((id, i) => <MatchAsset key={i} id={id} data={data} />)}</div>
          <div className="match-row-marks">
            {!arena && me.opScoreRank != null && me.opScoreRank > 0 && <span aria-label={`OP 스코어 ${me.opScoreRank}등`}>
              {me.opScoreRank}등
            </span>}
            {badges(me, game).map(badge => <span key={badge.kind} data-kind={badge.kind}>{badge.label}</span>)}
          </div>
        </div>
        {arena ? <div className="match-row-extra match-row-arena-placement">
          {arenaTeam && <span className="match-row-arena-team">
            <img src={arenaTeamIcon(arenaTeam[1])} alt="" />({arenaTeam[0]}팀)
          </span>}
        </div> : <div className="match-row-extra">
          {me.laneScore != null && laneQueues.has(queueId ?? 0) && <span><span className="match-row-laning">라인전 <b>{me.laneScore}</b></span> : {100 - me.laneScore}</span>}
          <span>킬관여 {teamKills > 0 ? Math.round((me.kills + me.assists) / teamKills * 100) : 0}%</span>
          <span>CS {me.cs}{lengthSeconds > 0 && ` (${(60 * me.cs / lengthSeconds).toFixed(1)})`}</span>
          {game.averageTier && <span className="match-row-tier"><img src={tierCrest(game.averageTier)} alt="" />{tierName(game.averageTier)}{game.averageTierDivision != null && !/^(MASTER|GRANDMASTER|CHALLENGER)$/i.test(game.averageTier) && ` ${game.averageTierDivision}`}</span>}
        </div>}
      </div>
      {arena ? <ArenaTeams game={game} data={data} onSearch={onSearch} /> : <div className="match-row-teams">
        {Array.from(new Set(game.players.map(player => player.teamKey))).sort().map(team =>
          <ul key={team} aria-label={team === 'BLUE' ? '블루 팀' : team === 'RED' ? '레드 팀' : team}>
            {game.players.filter(player => player.teamKey === team).sort((a, b) => positionRank(a) - positionRank(b)).map((player, i) =>
              <li key={player.puuid || i} data-me={!!me.puuid && player.puuid === me.puuid}>
                <MatchPlayerName player={player} data={data} onSearch={onSearch} showChampion />
              </li>)}
          </ul>)}
      </div>}
      <button type="button" className="match-row-toggle" aria-expanded={open}
        aria-controls={foldId}
        aria-label={open ? (buildOpen ? '빌드 닫기' : '세부 내역 닫기') : '세부 내역 열기'} onClick={toggleDetail}>
        <svg viewBox="0 0 16 16" aria-hidden="true">
          <path d="m3 6 5 5 5-5" fill="none" stroke="currentColor" strokeWidth="1.75" strokeLinecap="round" strokeLinejoin="round" />
        </svg>
      </button>
    </div>
    <div id={foldId} ref={fold} className="match-row-detail-fold" data-open={open} hidden={foldState === 'closed'}
      aria-hidden={!open || undefined} {...(!open && { inert: '' })}>
      {foldState !== 'closed' && <div>
        {canBuild ? <div className="match-row-detail match-row-tabbed">
          <div className="match-row-tabs" role="tablist" aria-label="경기 정보" onKeyDown={event => {
            let next: MatchView;
            switch (event.key) {
              case 'ArrowLeft':
              case 'ArrowRight': next = view === 'detail' ? 'build' : 'detail'; break;
              case 'Home': next = 'detail'; break;
              case 'End': next = 'build'; break;
              default: return;
            }
            event.preventDefault();
            selectView(next);
            event.currentTarget.querySelector<HTMLButtonElement>(`[data-view="${next}"]`)?.focus();
          }}>
            {matchViews.map(([tab, label]) => <button key={tab} type="button" role="tab"
              id={`${foldId}-${tab}-tab`} data-view={tab} aria-controls={`${foldId}-${tab}`}
              aria-selected={view === tab} tabIndex={view === tab ? 0 : -1} onClick={() => selectView(tab)}>
              {label}
            </button>)}
          </div>
          {matchViews.map(([tab]) => <div key={tab} id={`${foldId}-${tab}`} role="tabpanel" tabIndex={0}
            aria-labelledby={`${foldId}-${tab}-tab`} hidden={view !== tab}>
            {view === tab && (tab === 'detail'
              ? <MatchSearchDetail game={game} data={data} onSearch={onSearch} />
              : <MatchSearchBuild state={build} data={data} onRetry={() => void loadBuild()} />)}
          </div>)}
        </div> : <MatchSearchDetail game={game} data={data} onSearch={onSearch} />}
      </div>}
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
  const mates = new Map<string, { name: string; tag: string; icon: number; level: number; games: number; wins: number }>();
  for (const game of played) for (const p of game.players) {
    if (p.teamKey !== game.me.teamKey || p.puuid === game.me.puuid || !p.gameName) continue;
    const entry = mates.get(p.puuid) ?? { name: p.gameName, tag: p.tagLine, icon: p.profileIconId, level: 0, games: 0, wins: 0 };
      entry.level = Math.max(entry.level, p.summonerLevel ?? 0);
    entry.games++; entry.wins += game.win ? 1 : 0;
    mates.set(p.puuid, entry);
  }
  const teammates = [...mates.values()].filter(m => m.games >= 2).sort((x, y) => y.games - x.games || y.wins - x.wins).slice(0, 10);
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
  const positionGames = positions.map(([key, label, icon]) => {
    const list = ranked.filter(game => game.me.position === key);
    return { key, label, icon, games: list.length, wins: list.filter(game => game.win).length };
  });
  const maxPosition = Math.max(1, ...positionGames.map(p => p.games));
  const rankedTotal = positionGames.reduce((total, p) => total + p.games, 0);
  const percent = (part: number, whole: number) => whole ? `${(part / whole * 100).toFixed(1).replace('100.0', '100')}%` : '-';
  const kda = (kills: number, deaths: number, assists: number) => deaths === 0 && kills + assists > 0 ? '퍼펙트' : ((kills + assists) / Math.max(1, deaths)).toFixed(2);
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
        <strong>{kda(k, d, a)}</strong>
        {teamKills > 0 && <small>킬관여 {Math.round((k + a) / teamKills * 100)}%</small>}
      </div>
    </div>
    <div className="match-summary-champions">
      <h3>최근 플레이한 챔피언 ({played.length}게임)</h3>
      <ul>
        {topChampions.map(([id, c]) => {
          const ratio = kda(c.k, c.d, c.a);
          const winRate = Math.round(c.wins / c.games * 100);
          return <li key={id}>
            <MatchChampion id={id} data={data} />
            <span className="match-most-name">
              <strong>{championName(id, data)}</strong>
              <small data-tier={c.d === 0 && c.k + c.a > 0 ? 5 : Math.min(5, Math.max(2, Math.floor(Number(ratio))))}>{ratio} 평점</small>
            </span>
            <span className="match-most-record">
              <strong data-rate={winRate >= 60 ? 'high' : winRate >= 50 ? 'mid' : 'low'}>{winRate}%</strong>
              <small>{c.games}게임</small>
            </span>
          </li>;
        })}
      </ul>
    </div>
    <div className="match-summary-positions">
      <h3>선호 포지션 (랭크)</h3>
      <div className="match-position-graph">
        {positionGames.map(p => <AugmentTooltip key={p.key} anchorClassName="match-position-item" tooltipClassName="match-position-tooltip" text={<>
          <div className="match-position-head"><span className="lane-icon" aria-hidden="true" style={{ maskImage: `url("${p.icon}")` }} />{p.label}</div>
          <dl className="match-position-stats">
            <div><dt>비율</dt><dd>{percent(p.games, rankedTotal)}</dd></div>
            <div><dt>승률</dt><dd>{percent(p.wins, p.games)}</dd></div>
            <div><dt>게임수</dt><dd>{p.games}</dd></div>
          </dl>
        </>}>
          <span className="lane-icon" role="img" aria-label={p.label} style={{ maskImage: `url("${p.icon}")` }} />
          <span style={{ '--w': `${p.games / maxPosition * 100}%` } as React.CSSProperties} />
        </AugmentTooltip>)}
      </div>
    </div>
    <div className="match-summary-mates">
      <h3>함께한 소환사 (최근 {played.length}게임)</h3>
      {teammates.length === 0 ? <p>2게임 이상 함께한 소환사가 없습니다.</p> : <ul>
        {teammates.map(m => <li key={`${m.name}#${m.tag}`}>
          <button type="button" disabled={!onSearch || !m.tag} onClick={() => onSearch?.(m.name, m.tag)}>
            <MatchProfileIcon id={m.icon} />
            <span className="match-mate-name">
              <strong>{m.name}{m.tag && <span>#{m.tag}</span>}</strong>
              {m.level > 0 && <small>레벨 {m.level}</small>}
            </span>
            <span className="match-mate-record">
              <span>{m.wins}승 / {m.games - m.wins}패</span>
              <small>{m.games}게임</small>
            </span>
            <span className="match-mate-rate">{Math.round(m.wins / m.games * 100)}%</span>
          </button>
        </li>)}
      </ul>}
    </div>
  </section>;
}

const LP_TIME_TOLERANCE = 5 * 60 * 1000;

function needsLp(game: OpggGame) {
  return game.me.lpChange == null && (game.queueId === 420 || game.queueId === 440);
}

function withFowLp(game: OpggGame, fowGames: FowLpGame[]): OpggGame {
  if (!needsLp(game)) return game;
  const { queueId, createdAt, me } = game;
  const matches = fowGames.filter(fow => fow.queueId === queueId
    && fow.championId === me.championId
    && fow.kills === me.kills && fow.deaths === me.deaths && fow.assists === me.assists
    && createdAt >= fow.startedAt - LP_TIME_TOLERANCE
    && createdAt <= fow.endedAt + LP_TIME_TOLERANCE);
  const [match] = matches;
  return match && matches.length === 1 ? { ...game, me: { ...me, lpChange: match.lpChange } } : game;
}

export function GamePages({ riotId, data, onSearch, onOpenChampion, side }: { riotId: RiotId; data?: GameData; onSearch?: (name: string, tag: string) => void; onOpenChampion?: OpenMatchChampion; side?: React.ReactNode }) {
  const [page, setPage] = useState<OpggPage>({ games: [], nextCursor: null });
  const [status, setStatus] = useState<'loading' | 'ready' | 'failed'>('loading');
  const [fowGames, setFowGames] = useState<FowLpGame[]>([]);
  const [queue, setQueue] = useState<string>('total');
  const fowRequested = useRef<string | null>(null);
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
      const next = await matchSearchApi.opggGames({ name, tag }, cursor, queue);
      if (current !== generation.current) return;
      setPage(previous => {
        revealFrom.current = cursor ? previous.games.length : null;
        const games = new Map((cursor ? previous.games : []).map(game => [game.gameId, game]));
        for (const game of next.games) games.set(game.gameId, game);
        return { games: [...games.values()], nextCursor: next.nextCursor === cursor ? null : next.nextCursor };
      });
      setStatus('ready');
      // fow 조회는 필터를 바꿔도 소환사당 한 번만 한다.
      const player = `${name}#${tag}`;
      if (next.games.some(needsLp) && fowRequested.current !== player) {
        fowRequested.current = player;
        void matchSearchApi.fowLp({ name, tag }).then(games => {
          if (fowRequested.current === player) setFowGames(games);
        }).catch(() => {});
      }
    } catch {
      if (current === generation.current) setStatus('failed');
    } finally {
      if (current === generation.current) pending.current = false;
    }
  }, [name, tag, queue]);
  useEffect(() => {
    fowRequested.current = null;
    setFowGames([]);
  }, [name, tag]);
  useEffect(() => {
    let active = true;
    void Promise.resolve().then(() => { if (active) void load(null); });
    return () => { active = false; generation.current++; pending.current = false; };
  }, [load]);

  return <div className="match-columns">
    <aside className="match-side">
      {side}
      <RecentSummary games={page.games} data={data} onSearch={onSearch} />
    </aside>
    <div className="match-feed">
    <div className="match-queue-filter" role="group" aria-label="큐 타입">
      {queueFilters.map(([value, label]) => <button key={value} type="button" aria-pressed={queue === value} onClick={() => {
        if (value === queue) return;
        setPage({ games: [], nextCursor: null });
        setStatus('loading');
        setQueue(value);
      }}>{label}</button>)}
    </div>
    {page.games.length > 0 && <ol className="match-results" aria-label="최근 경기">
      {page.games.map((game, i) => <MatchSearchRow key={game.gameId} game={withFowLp(game, fowGames)} riotId={riotId} data={data} onSearch={onSearch} onOpenChampion={onOpenChampion} enterIndex={revealFrom.current != null && i >= revealFrom.current ? i - revealFrom.current : undefined} />)}
    </ol>}
    {status === 'loading' && page.games.length === 0 && <>
      <p className="build-sr-only" role="status">경기를 불러오는 중입니다.</p>
      <MatchRowsSkeleton />
    </>}
    {status === 'failed' && <p className="match-status" role="status">OP.GG에서 경기 목록을 불러오지 못했습니다.</p>}
    {status === 'ready' && page.games.length === 0 && <p className="match-status">{queue === 'total' ? '최근 경기 기록이 없습니다.' : '이 큐의 최근 경기 기록이 없습니다.'}</p>}
    {(status === 'failed' || page.nextCursor) && <div className="match-more">
      <button className="match-more-button" type="button" data-loading={status === 'loading' || undefined} aria-busy={status === 'loading'} disabled={status === 'loading'} onClick={() => void load(page.nextCursor)}>
        <span className="match-more-label">{status === 'failed' ? '다시 시도' : <>더보기<svg viewBox="0 0 16 16" aria-hidden="true"><path d="M3.5 6l4.5 4.5L12.5 6" /></svg></>}</span>
        <span className="match-more-spinner" role="status" aria-label="불러오는 중" />
      </button>
    </div>}
    </div>
  </div>;
}
