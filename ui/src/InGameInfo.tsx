import { AugmentTooltip } from './Arena';
import type { GameData } from './api/tierApi';
import ghostPoro from './assets/emote-ghost-poro.png';
import emptyEmote from './assets/emote-empty.png';
import bottomIcon from './assets/lanes/bottom.svg';
import jungleIcon from './assets/lanes/jungle.svg';
import midIcon from './assets/lanes/middle.svg';
import topIcon from './assets/lanes/top.svg';
import supportIcon from './assets/lanes/utility.svg';
import { championName, MatchAsset, MatchChampion } from './MatchSearchAssets';
import { portraitUrl, recoverPortrait } from './portrait';
import type { InGameParticipant, InGameSnapshot, InGameState, Timeline } from './inGameTypes';

const lanes = [
  { id: 0, label: '탑' },
  { id: 1, label: '정글' },
  { id: 2, label: '미드' },
  { id: 3, label: '원딜' },
  { id: 4, label: '서포터' },
] as const;

const laneIcons = [topIcon, jungleIcon, midIcon, bottomIcon, supportIcon];

// 밴을 안 한 칸에 쓰는 클라이언트 기본 아이콘.
const noBanIcon = 'https://raw.communitydragon.org/latest/plugins/rcp-be-lol-game-data/global/default/v1/champion-icons/-1.png';

const teams = {
  blue: { id: 100, label: '블루 팀' },
  red: { id: 200, label: '레드 팀' },
} as const;

const divisions: Record<string, string> = { I: '1', II: '2', III: '3', IV: '4' };
const apexTiers: Record<string, string> = { MASTER: 'M', GRANDMASTER: 'GM', CHALLENGER: 'C' };

function shortRank(tier: string, rank: string | null) {
  if (tier === 'UNRANKED') return 'U';
  return apexTiers[tier] ?? `${tier.charAt(0)}${rank ? divisions[rank] ?? rank : ''}`;
}

const rankedTiers = ['IRON', 'BRONZE', 'SILVER', 'GOLD', 'PLATINUM', 'EMERALD', 'DIAMOND'];
const rankOrder = ['IV', 'III', 'II', 'I'];
const apexOrder = ['MASTER', 'GRANDMASTER', 'CHALLENGER'];

// 언랭크를 뺀 팀 평균 티어. 한 단계(디비전)를 1점으로 센다.
function averageTier(snapshot: InGameSnapshot, teamId: number) {
  const scores = snapshot.participants.filter(player => player.teamId === teamId).flatMap(player => {
    const info = snapshot.participantInfo[player.puuid];
    if (!info || info.tier === 'UNRANKED') return [];
    const apex = apexOrder.indexOf(info.tier);
    if (apex >= 0) return [rankedTiers.length * 4 + apex];
    if (!rankedTiers.includes(info.tier)) return [];
    return [rankedTiers.indexOf(info.tier) * 4 + Math.max(0, rankOrder.indexOf(info.rank ?? ''))];
  });
  if (!scores.length) return { tier: 'UNRANKED', rank: null };
  const score = Math.round(scores.reduce((sum, value) => sum + value, 0) / scores.length);
  const apex = score - rankedTiers.length * 4;
  return apex >= 0
    ? { tier: apexOrder[apex]!, rank: null }
    : { tier: rankedTiers[Math.floor(score / 4)]!, rank: rankOrder[score % 4]! };
}

const damageTypes = [
  { key: 'ap', label: 'AP' },
  { key: 'ad', label: 'AD' },
  { key: 'trueDamage', label: '고정 피해' },
] as const;

// 참고 사이트 그래프의 픽셀 비율을 옮긴 좌표. 세로는 조금 키웠다(사용자 지시).
const graphBox = { left: 10, width: 118, height: 64 };
const gridLeft = 12;
const axisX = 22;
const gridRight = 124.5;
const plotTop = 4;
const plotBottom = 52;
const minuteWidth = (gridRight - axisX) / 25;

// 점 사이를 넘치지 않게 잇는 단조 3차 곡선.
function smoothPath(dots: [number, number][]) {
  if (dots.length < 2) return '';
  const slopes = dots.slice(1).map(([x, y], index) => (y - dots[index]![1]) / (x - dots[index]![0]));
  const tangents = dots.map((_, index) => {
    const before = slopes[index - 1] ?? slopes[index]!;
    const after = slopes[index] ?? before;
    return before * after <= 0 ? 0 : (2 * before * after) / (before + after);
  });
  return dots.slice(1).reduce((path, [x, y], index) => {
    const [fromX, fromY] = dots[index]!;
    const third = (x - fromX) / 3;
    return `${path} C${fromX + third},${fromY + tangents[index]! * third} ${x - third},${y - tangents[index + 1]! * third} ${x},${y}`;
  }, `M${dots[0]![0]},${dots[0]![1]}`);
}

// 50%를 지나는 눈금: 칸이 2~3개가 되는 가장 작은 간격을 고른다.
function percentTicks(values: number[]) {
  const min = Math.min(50, ...values);
  const max = Math.max(50, ...values);
  const step = [0.5, 1, 2, 2.5, 5, 10, 25, 50].find(size => Math.ceil(max / size) - Math.floor(min / size) <= 3) ?? 50;
  let first = Math.floor(min / step);
  const last = Math.max(Math.ceil(max / step), first + 1);
  if (last - first < 2) first -= 1;
  return Array.from({ length: last - first + 1 }, (_, index) => (first + index) * step);
}

function PowerGraph({ values, label, names }: {
  values: Record<keyof typeof teams, Timeline>; label: string; names?: { blue: string; red: string };
}) {
  // lol.ps 배열은 첫 칸이 5분이다.
  const minutes = values.blue.map((_, index) => index + 5).filter(minute => minute <= 30 && values.blue[minute - 5] != null && values.red[minute - 5] != null);
  if (!minutes.length) return <span className="match-muted">승률 정보 없음</span>;
  const ticksAtFiveMinutes = minutes.filter(minute => minute % 5 === 0);
  const marks = ticksAtFiveMinutes.length ? ticksAtFiveMinutes : minutes;
  const x = (minute: number) => axisX + (minute - 5) * minuteWidth;
  const percentOf = (side: keyof typeof teams, minute: number) => values[side][minute - 5]!;
  const ticks = percentTicks(marks.flatMap(minute => [percentOf('blue', minute), percentOf('red', minute)]));
  const low = ticks[0]!;
  const high = ticks[ticks.length - 1]!;
  const y = (percent: number) => plotBottom - ((percent - low) / (high - low)) * (plotBottom - plotTop);
  const path = (side: keyof typeof teams) =>
    smoothPath(marks.map(minute => [x(minute), y(percentOf(side, minute))]));
  const dots = (side: keyof typeof teams) => marks.map(minute => (
    <circle key={`${side}-${minute}`} className={`ingame-graph-dot ingame-graph-${side}`}
      cx={x(minute)} cy={y(percentOf(side, minute))} r="2.4" />
  ));

  // 마우스를 올리는 칸: 1분마다 하나씩. 가로 위치는 viewBox에 맞춘 %.
  const hitWidth = (minuteWidth / graphBox.width) * 100;
  const hits = minutes
    .map(minute => {
      const left = Math.max(0, ((x(minute) - graphBox.left) / graphBox.width) * 100 - hitWidth / 2);
      return (
        <div key={minute} className="ingame-graph-hit" style={{ left: `${left}%`, width: `${Math.min(hitWidth, 100 - left)}%` }}>
          <AugmentTooltip anchorClassName="ingame-graph-hit-area" tooltipClassName="ingame-graph-tooltip" tabIndex={-1} text={<>
            <strong className="counter-tooltip-heading">{minute}분</strong>
            {(['blue', 'red'] as const).map(side => (
              <span key={side} className={`counter-tooltip-stat ingame-graph-value ingame-graph-value-${side}`}>
                <span>{names?.[side] ?? teams[side].label}</span>
                <strong>{percentOf(side, minute).toFixed(1)}%</strong>
              </span>
            ))}
          </>}>
            <span className="build-sr-only">{minute}분 승률</span>
          </AugmentTooltip>
        </div>
      );
    });

  return (
    <div className="ingame-graph">
      <svg className="ingame-power-graph" viewBox={`${graphBox.left} 0 ${graphBox.width} ${graphBox.height}`} role="img"
        aria-label={`${label}. ${teams.blue.label} 파란 선, ${teams.red.label} 빨간 선. 50% 기준선`}>
        {ticks.map(tick => (
          <line key={tick} className={tick === 50 ? 'ingame-graph-baseline' : 'ingame-graph-gridline'}
            x1={gridLeft} x2={gridRight} y1={y(tick)} y2={y(tick)} />
        ))}
        <line className="ingame-graph-gridline" x1={axisX} x2={axisX} y1={plotTop} y2={plotBottom} />
        {[5, 15, 25].map(minute => (
          <text key={minute} x={x(minute)} y={graphBox.height - 1} textAnchor="middle">{minute}</text>
        ))}
        <path className="ingame-graph-line ingame-graph-blue" d={path('blue')} />
        <path className="ingame-graph-line ingame-graph-red" d={path('red')} />
        {dots('blue')}
        {dots('red')}
      </svg>
      {hits}
    </div>
  );
}

function TeamHeader({ side, data, snapshot }: { side: keyof typeof teams; data?: GameData; snapshot: InGameSnapshot }) {
  const team = teams[side];
  const ratio = snapshot.adApRatio[side];
  const average = averageTier(snapshot, team.id);
  const bans = snapshot.bannedChampions.filter(ban => ban.teamId === team.id);
  return (
    <section className={`ingame-team-header ingame-${side}`} aria-label={team.label}>
      <h2>
        <strong className="ingame-team-name">{team.label}</strong>
        <span className="ingame-average">
          <span>평균 티어</span>
          <b>{average.rank ? `${average.tier} ${average.rank}` : average.tier}</b>
        </span>
      </h2>
      <div className="ingame-prediction">
        <span className="build-sr-only">예측 승률</span>
        <strong>{snapshot.predictedWinrate[side] == null ? '—' : <>{snapshot.predictedWinrate[side]}<small>%</small></>}</strong>
      </div>
      <div className="ingame-team-details">
        <div className="ingame-bans" role="group" aria-label="밴 챔피언">
          <span className="ingame-ban-label">BAN</span>
          {bans.map(({ championId }, index) => (
            <AugmentTooltip key={index} anchorClassName="ingame-ban" text={
              <strong className="counter-tooltip-heading">{championId === -1 ? '밴 없음' : championName(championId, data)}</strong>
            }>
              {championId === -1
                ? <img className="match-champion" src={noBanIcon} alt="밴 없음" width={32} height={32} decoding="async" />
                : <MatchChampion id={championId} data={data} label />}
            </AugmentTooltip>
          ))}
        </div>
        <div className="ingame-damage" role="group" aria-label="피해 비율">
          <div className="ingame-damage-bar" aria-hidden="true">
            {damageTypes.map(({ key }) => (
              <span key={key} data-damage={key} style={{ flexBasis: `${ratio[key] ?? 0}%` }} />
            ))}
          </div>
          <div className="ingame-damage-labels">
            {damageTypes.map(({ key, label }) => (
              <span key={key} data-damage={key}>{label} <b>{ratio[key] == null ? '—' : Math.round(ratio[key]) + '%'}</b></span>
            ))}
          </div>
        </div>
      </div>
    </section>
  );
}

function Player({ player, data, info, isSelf, onSearch }: { player: InGameParticipant; data?: GameData; info: InGameSnapshot['participantInfo'][string]; isSelf: boolean; onSearch?: (name: string, tag: string) => void }) {
  const side = player.teamId === 100 ? 'blue' : 'red';
  const { tier, rank, lp, psScore, mainLane, mainLanes, ganked, turrets, seasonStat, championStat, matchResults } = info;
  const champion = player.championId == null ? '챔피언 정보 없음' : championName(player.championId, data);
  const kda = championStat?.kda == null ? null : championStat.kda.toFixed(2);
  const winrate = championStat?.winrate == null ? null : Math.round(championStat.winrate);
  // 승률이 없으면 빈 자리를 두지 않고 게임 수를 LP 바로 옆에 붙인다.
  const games = seasonStat?.count ?? null;
  const seasonRate = games && seasonStat?.winrate != null ? Math.round(seasonStat.winrate) : null;
  const wins = matchResults.filter(match => match.win).length;
  // matchResults는 오래된 판부터라 뒤에서부터 센다.
  const lastWin = matchResults[matchResults.length - 1]?.win;
  const breakAt = [...matchResults].reverse().findIndex(match => match.win !== lastWin);
  const streak = breakAt < 0 ? matchResults.length : breakAt;
  // 태그 조건과 순서는 lol.ps 소환사 화면과 같다.
  const offRole = player.laneId != null && mainLanes != null && !mainLanes.includes(player.laneId);
  const tags: { label: string; tone: 'win' | 'loss' | 'good' }[] = [];
  if (offRole) tags.push({ label: '라인꼬임', tone: 'loss' });
  if (streak >= 3) tags.push({ label: `${streak}${lastWin ? '연승' : '연패'}`, tone: lastWin ? 'win' : 'loss' });
  if (!offRole && psScore != null && psScore >= 65) tags.push({ label: '캐리후보', tone: 'good' });
  if (player.laneId !== 1 && turrets != null && turrets >= 2) tags.push({ label: '철거왕', tone: 'good' });
  if (player.laneId !== 1 && ganked != null && ganked >= 1) tags.push({ label: '갱킹 맛집', tone: 'loss' });
  const laneIcon = mainLane == null ? undefined : laneIcons[mainLane];
  const [riotName, riotTag] = player.riotId.split('#');
  const search = riotName && riotTag && onSearch ? () => onSearch(riotName, riotTag) : undefined;
  // 이름을 숨긴 선수는 riotId 자리에 '#' 없는 영어 챔피언 이름이 온다. 한글 챔피언 이름으로 바꿔 보여준다.
  const displayName = riotTag ? player.riotId : champion;

  return (
    <article className={`ingame-player ingame-${side}`} aria-label={`${displayName}${isSelf ? ' (조회한 소환사)' : ''}`}>
      <div className="ingame-player-info">
        <div className="ingame-identity">
          <strong className="ingame-tier-badge" data-tier={tier}>{shortRank(tier, rank)}</strong>
          <AugmentTooltip anchorClassName={`ingame-name${search ? ' is-link' : ''}`} onClick={search} text={
            <strong className="counter-tooltip-heading">{displayName}</strong>
          }>
            <strong data-self={isSelf}>{displayName}</strong>
          </AugmentTooltip>
          <span className={`ingame-lp${seasonRate == null ? ' is-wide' : ''}`}>
            {lp == null ? '—' : lp + 'LP'}
            {seasonRate == null && <span className="ingame-season">{games == null ? '—' : `${games.toLocaleString()} 게임`}</span>}
          </span>
          {seasonRate != null && <span className="ingame-season"><b>{seasonRate}%</b> {games!.toLocaleString()} 게임</span>}
        </div>
        <div className="ingame-rank">
          {tags.length > 0 && <div className="ingame-tags" aria-label="선수 태그" role="group">
            {tags.map(({ label, tone }) => <span key={label} className={`ingame-tag is-${tone}`}>{label}</span>)}
          </div>}
        </div>
      </div>
      <div className="ingame-stats">
        <span className="ingame-kda" data-hot={winrate != null && winrate >= 60}>
          <span data-tier={Math.min(5, Math.floor(Number(kda ?? 0)))}>{kda ?? '—'} KDA</span>
          <b>{winrate == null ? '—' : winrate + '%'}</b>
        </span>
        <span>{champion} {championStat?.count == null ? '—' : championStat.count.toLocaleString() + ' 게임'}</span>
      </div>
      <div className="ingame-history" role="group" aria-label="최근 10판">
        {laneIcon && <span className="ingame-main-lane" role="img" aria-label={`주 라인 ${lanes[mainLane!]?.label}`}>
          <span className="lane-icon" style={{ maskImage: `url("${laneIcon}")` }} />
        </span>}
        <div className="ingame-history-icons">
          {/* 데이터는 오래된 판부터라 뒤집어 최신 판을 앞에 둠 */}
          {[...matchResults].reverse().map(({ championId, win }, index) => (
            <AugmentTooltip key={index} anchorClassName={`ingame-result ${win ? 'is-win' : 'is-loss'}`} tabIndex={-1}
              text={<strong className="counter-tooltip-heading">{championName(championId, data)} · {win ? '승리' : '패배'}</strong>}>
              <MatchChampion id={championId} data={data} label />
              <span className="build-sr-only">{win ? '승리' : '패배'}</span>
            </AugmentTooltip>
          ))}
        </div>
      </div>
      <div className="ingame-loadout">
        <div className="ingame-spells" role="group" aria-label="소환사 주문">
          <MatchAsset id={player.spell1Id ?? undefined} data={data} kind="spells" />
          <MatchAsset id={player.spell2Id ?? undefined} data={data} kind="spells" />
        </div>
        <div className="ingame-runes" role="group" aria-label="핵심 룬과 보조 계열">
          <MatchAsset id={player.keystone ?? undefined} data={data} kind="runes" />
          <MatchAsset id={player.subStyle ?? undefined} data={data} kind="runes" />
        </div>
      </div>
      <div className="ingame-champion">
        {player.championId != null && <img className="ingame-portrait" src={portraitUrl(player.championId)} onError={recoverPortrait}
          alt={champion} width={64} height={64} />}
        <span className="ingame-record" aria-label={`최근 10판 ${wins}승 ${matchResults.length - wins}패`} role="img">
          <span className="is-win">{wins}W</span>
          <span className="is-loss">{matchResults.length - wins}L</span>
        </span>
      </div>
    </article>
  );
}

const queueNames: Record<number, string> = {
  400: '일반', 420: '솔로랭크', 430: '일반', 440: '자유랭크', 450: '무작위 총력전', 490: '신속 대전', 700: '격전', 1700: '아레나', 1710: '아레나', 1740: '아레나', 1750: '아레나',
};
const mapNames: Record<number, string> = { 11: '소환사의 협곡', 12: '칼바람 나락', 30: '아레나' };

function GameLine({ snapshot, minutes }: { snapshot: InGameSnapshot; minutes: number | null }) {
  const { gameQueueConfigId, mapId } = snapshot;
  return (
    <p className="ingame-game-line">
      <span className="ingame-live">LIVE</span>
      <span className="ingame-started">{minutes == null ? '시작 시간 확인 중' : minutes < 1 ? '방금' : `${minutes}분 전`}</span>
      {gameQueueConfigId != null && queueNames[gameQueueConfigId] && <span className="ingame-queue">{queueNames[gameQueueConfigId]}</span>}
      {mapId != null && mapNames[mapId] && <span className="ingame-map">{mapNames[mapId]}</span>}
    </p>
  );
}

// 불러오는 동안 실제 화면과 같은 틀을 보여 줘서 데이터가 와도 자리가 밀리지 않게 한다.
function Bone({ shape = 'bar', width, height }: { shape?: 'bar' | 'circle' | 'block'; width?: string; height?: string }) {
  return <span className={`skeleton skeleton-${shape}`} style={{ width, height }} />;
}

function InGameSkeleton() {
  const score = (side: keyof typeof teams) => (
    <div className={`ingame-score ingame-${side} ingame-skeleton-score`}><Bone width="1.75rem" height="1rem" /></div>
  );
  const teamHeader = (side: keyof typeof teams) => (
    <div className={`ingame-team-header ingame-${side}`}>
      <h2>
        <strong className="ingame-team-name">{teams[side].label}</strong>
        <span className="ingame-average"><span>평균 티어</span><Bone width="4rem" /></span>
      </h2>
      <div className="ingame-prediction is-skeleton" />
      <div className="ingame-team-details">
        <div className="ingame-bans">
          <span className="ingame-ban-label">BAN</span>
          {lanes.map(lane => <Bone key={lane.id} shape="circle" width="1.875rem" height="1.875rem" />)}
        </div>
        <div className="ingame-damage">
          <div className="ingame-damage-bar"><Bone width="100%" height="100%" /></div>
          <div className="ingame-damage-labels">{damageTypes.map(({ key }) => <Bone key={key} width="3rem" />)}</div>
        </div>
      </div>
    </div>
  );
  const player = (side: keyof typeof teams) => (
    <div className={`ingame-player ingame-${side}`}>
      <div className="ingame-player-info ingame-skeleton-lines">
        <Bone width="7rem" height="0.875rem" />
        <Bone width="9rem" />
        <Bone width="3.5rem" />
      </div>
      <div className="ingame-stats ingame-skeleton-lines"><Bone width="4.5rem" /><Bone width="5.5rem" /></div>
      <div className="ingame-history">
        <div className="ingame-history-icons">
          {Array.from({ length: 10 }, (_, index) => <Bone key={index} shape="block" width="1.1rem" height="1.1rem" />)}
        </div>
      </div>
      <div className="ingame-loadout">
        {(['spells', 'runes'] as const).map(kind => (
          <div key={kind} className={`ingame-${kind}`}>
            {[0, 1].map(index => <Bone key={index} shape={kind === 'runes' ? 'circle' : 'block'} width="1.375rem" height="1.375rem" />)}
          </div>
        ))}
      </div>
      <div className="ingame-champion">
        <span className="ingame-skeleton-portrait"><Bone shape="circle" width="3.5rem" height="3.5rem" /></span>
        <span className="ingame-record"><Bone width="2.5rem" /></span>
      </div>
    </div>
  );
  const graph = <div className="ingame-graph"><span className="skeleton skeleton-block ingame-skeleton-graph" /></div>;
  return (
    <section className="ingame-info" aria-label="인게임 정보" aria-busy="true">
      <span className="build-sr-only" role="status">인게임 정보를 불러오는 중입니다.</span>
      <header className="ingame-header" aria-hidden="true">
        <div className="ingame-grid ingame-summary">
          {teamHeader('blue')}
          <div className="ingame-team-power">{graph}</div>
          {teamHeader('red')}
        </div>
      </header>
      <div className="ingame-roster" aria-hidden="true">
        <div className="ingame-grid ingame-column-headings">
          <div className="ingame-matchup"><span>PS Score</span><h2>챔피언 파워 그래프</h2><span>PS Score</span></div>
        </div>
        {lanes.map(lane => (
          <section key={lane.id}>
            <div className="ingame-grid ingame-row">
              {player('blue')}
              <div className="ingame-matchup">
                {score('blue')}
                <div className="ingame-lane-power">{graph}</div>
                {score('red')}
              </div>
              {player('red')}
            </div>
          </section>
        ))}
      </div>
    </section>
  );
}

export function InGameInfo({ gameData: data, state, onRetry, onRedetect, redetecting, onSearch }: {
  gameData?: GameData; state: InGameState; onRetry: () => void;
  onRedetect: () => void; redetecting: boolean; onSearch?: (name: string, tag: string) => void;
}) {
  if (state.status === 'idle') {
    return <section className="live-page" role="status">
      <img src={emptyEmote} alt="" width={120} height={120} decoding="async" onError={event => { event.currentTarget.hidden = true; }} />
      <h1>현재 게임 중이 아닙니다</h1>
      <p>소환사의 협곡 게임이 시작되면 인게임 정보가 여기에 열려요.</p>
      <button type="button" disabled={redetecting} onClick={onRedetect}>
        <svg viewBox="0 0 24 24" width={14} height={14} fill="none" stroke="currentColor" strokeWidth={2.4}
          strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
          <path d="M21 12a9 9 0 1 1-2.64-6.36L21 8" />
          <path d="M21 3v5h-5" />
        </svg>
        {redetecting ? '확인 중…' : '다시 감지'}
      </button>
    </section>;
  }
  if (state.status !== 'ready') {
    if (state.status === 'loading') return <InGameSkeleton />;
    return <section className="live-page" role="status">
      <img className="live-ghost" src={ghostPoro} alt="" width={120} height={120} decoding="async" onError={event => { event.currentTarget.hidden = true; }} />
      <h1>인게임 정보를 불러오지 못했습니다</h1>
      <button type="button" onClick={onRetry}>
        <svg viewBox="0 0 24 24" width={14} height={14} fill="none" stroke="currentColor" strokeWidth={2.4}
          strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
          <path d="M21 12a9 9 0 1 1-2.64-6.36L21 8" />
          <path d="M21 3v5h-5" />
        </svg>
        다시 시도
      </button>
    </section>;
  }
  const { snapshot, selfPuuid } = state.result;
  if (snapshot.mapId !== 11 || snapshot.participants.length !== 10 || !Object.values(teams).every(team =>
    lanes.every(lane => snapshot.participants.some(p => p.teamId === team.id && p.laneId === lane.id)))) {
    return <section className="match-status" role="status">지원하지 않는 모드</section>;
  }
  return (
    <section className="ingame-info" aria-label="인게임 정보">
      <header className="ingame-header">
        <div className="ingame-grid ingame-summary">
          <TeamHeader snapshot={snapshot} side="blue" data={data} />
          <div className="ingame-team-power">
            <GameLine snapshot={snapshot} minutes={state.minutes} />
            <PowerGraph label="시간대별 팀 승률"
              values={{ blue: snapshot.timelineWinrate.blue.total, red: snapshot.timelineWinrate.red.total }} />
          </div>
          <TeamHeader snapshot={snapshot} side="red" data={data} />
        </div>
      </header>
      <div className="ingame-roster">
        <div className="ingame-grid ingame-column-headings">
          <div className="ingame-matchup">
            <span><span className="build-sr-only">블루 팀 </span>PS Score</span>
            <h2>챔피언 파워 그래프</h2>
            <span><span className="build-sr-only">레드 팀 </span>PS Score</span>
          </div>
        </div>
        {lanes.map(lane => {
          const blue = snapshot.participants.find(player => player.laneId === lane.id && player.teamId === 100);
          const red = snapshot.participants.find(player => player.laneId === lane.id && player.teamId === 200);
          if (!blue || !red) return null;
          const blueScore = snapshot.participantInfo[blue.puuid]?.psScore;
          const redScore = snapshot.participantInfo[red.puuid]?.psScore;
          const blueTimeline = snapshot.timelineWinrate.blue[blue.puuid];
          const redTimeline = snapshot.timelineWinrate.red[red.puuid];
          return (
            <section key={lane.id} aria-label={lane.label}>
              <div className="ingame-grid ingame-row">
                <Player info={snapshot.participantInfo[blue.puuid]!} isSelf={blue.puuid === selfPuuid} player={blue} data={data} onSearch={onSearch} />
                <div className="ingame-matchup">
                  <div className="ingame-score ingame-blue">
                    <strong data-higher={blueScore != null && redScore != null && Math.round(blueScore) > Math.round(redScore)}>
                      <span className="build-sr-only">블루 팀 PS Score </span>{blueScore == null ? '—' : Math.round(blueScore)}
                    </strong>
                  </div>
                  <div className="ingame-lane-power">
                    <PowerGraph values={{ blue: blueTimeline ?? [], red: redTimeline ?? [] }} label={`${lane.label} 챔피언 파워 그래프`}
                      names={{ blue: blue.championId == null ? teams.blue.label : championName(blue.championId, data), red: red.championId == null ? teams.red.label : championName(red.championId, data) }} />
                  </div>
                  <div className="ingame-score ingame-red">
                    <strong data-higher={redScore != null && blueScore != null && Math.round(redScore) > Math.round(blueScore)}>
                      <span className="build-sr-only">레드 팀 PS Score </span>{redScore == null ? '—' : Math.round(redScore)}
                    </strong>
                  </div>
                </div>
                <Player info={snapshot.participantInfo[red.puuid]!} isSelf={red.puuid === selfPuuid} player={red} data={data} onSearch={onSearch} />
              </div>
            </section>
          );
        })}
      </div>
    </section>
  );
}
