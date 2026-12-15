import { AugmentTooltip } from './Arena';
import { ArenaAugments } from './ArenaAugments';
import { arenaTeamIcon, arenaTeams } from './arenaTeams';
import type { OpggGame, OpggPlayer } from './api/matchSearchApi';
import type { GameData } from './api/tierApi';
import { championName, MatchAsset, MatchChampion, rankName, tierCrest } from './MatchSearchAssets';

type PlayerSearch = (name: string, tag: string) => void;
type PlayerNameProps = { player: OpggPlayer; data?: GameData; onSearch?: PlayerSearch; showChampion?: boolean };

export function MatchPlayerName({ player, data, onSearch, showChampion }: PlayerNameProps) {
  const { championId, gameName, tagLine } = player;
  const search = gameName && tagLine && onSearch ? () => onSearch(gameName, tagLine) : undefined;
  const name = gameName || (showChampion ? championName(championId, data) : '-');
  return <AugmentTooltip anchorClassName={`match-row-person${search ? ' is-link' : ''}`}
    onClick={search} text={() => <strong className="counter-tooltip-heading">{name}{tagLine && `#${tagLine}`}</strong>}>
    {showChampion && <MatchChampion id={championId} data={data} />}
    <span>{name}</span>
  </AugmentTooltip>;
}

const columns = [
  ['player', '플레이어'], ['rank', '순위'], ['kda', 'KDA'], ['damage', '피해량'],
  ['taken', '받은 피해'], ['gold', '골드'], ['cs', 'CS'], ['wards', '와드'], ['items', '아이템'],
] as const;
// 아레나에서는 의미 없는 열
const arenaHidden = new Set<string>(['rank', 'cs', 'wards']);
// op.gg 포지션 값. 없거나 모르는 값(아레나·칼바람 등)은 받은 순서를 유지한다.
const positionOrder: Record<string, number> = { TOP: 0, JUNGLE: 1, MID: 2, ADC: 3, BOTTOM: 3, SUPPORT: 4 };
export const positionRank = (player: OpggPlayer) => positionOrder[player.position ?? ''] ?? 5;
const numberFormat = new Intl.NumberFormat('ko-KR');
const stat = (value: number | null | undefined) => value == null ? '-' : numberFormat.format(value);
const count = (value: number | null | undefined) => value == null ? '-' : `${stat(value)}개`;

export function MatchSearchDetail({ game, data, onSearch }: { game: OpggGame; data?: GameData; onSearch?: PlayerSearch }) {
  const teams = new Map<string, OpggPlayer[]>([[game.me.teamKey, []]]);
  let maxDamage = 0;
  let maxTaken = 0;
  for (const player of game.players) {
    const team = teams.get(player.teamKey);
    if (team) team.push(player);
    else teams.set(player.teamKey, [player]);
    maxDamage = Math.max(maxDamage, player.totalDamageDealtToChampions ?? 0);
    maxTaken = Math.max(maxTaken, player.totalDamageTaken ?? 0);
  }

  const arena = game.me.placement != null;

  return <div className="match-row-detail">
    {[...teams].map(([team, players]) => {
      if (players.length === 0) return null;
      const myTeam = team === game.me.teamKey;
      // 아레나는 승패 대신 팀 순위로 표시한다(3등까지 파랑, 4등부터 빨강).
      const placement = arena ? players.find(player => player.placement != null)?.placement : null;
      const win = placement != null ? placement <= 3 : myTeam ? game.win : players.find(player => player.win != null)?.win;
      const arenaTeam = arena ? arenaTeams.get(team) : undefined;
      const label = arenaTeam?.[0] ?? (team === 'BLUE' ? '블루' : team === 'RED' ? '레드' : team || '-');
      const kills = players.reduce((total, player) => total + player.kills, 0);
      return <table key={team} className="match-row-detail-table" data-win={win ?? undefined} role="table">
        <thead role="rowgroup"><tr role="row">
          {columns.filter(([key]) => !arena || !arenaHidden.has(key)).map(([key, title]) => <th key={key} className={`match-row-detail-${key}`} scope="col" role="columnheader">
            {key === 'player' ? <div className="match-row-detail-team">
              <strong>{placement != null ? `#${placement}` : win == null ? (game.remake ? '다시하기' : '-') : win ? '승리' : '패배'}</strong>
              {arenaTeam && <img src={arenaTeamIcon(arenaTeam[1])} alt="" />}
              <span>({label}팀)</span>
            </div> : title}
          </th>)}
        </tr></thead>
        <tbody role="rowgroup">
          {[...players].sort((a, b) => positionRank(a) - positionRank(b)).map((player, index) => <DetailPlayer key={player.puuid || index} player={player} data={data}
            onSearch={onSearch} maxDamage={maxDamage} maxTaken={maxTaken} teamKills={kills} lengthSeconds={game.lengthSeconds} arena={arena} me={!!game.me.puuid && player.puuid === game.me.puuid} />)}
        </tbody>
      </table>;
    })}
  </div>;
}

function DetailPlayer({ player, data, onSearch, maxDamage, maxTaken, teamKills, lengthSeconds, me, arena }: PlayerNameProps & { maxDamage: number; maxTaken: number; teamKills: number; lengthSeconds: number; me: boolean; arena: boolean }) {
  const damage = player.totalDamageDealtToChampions;
  const taken = player.totalDamageTaken;
  const damageShare = maxDamage > 0 ? (damage ?? 0) / maxDamage : 0;
  return <tr data-me={me || undefined} role="row">
    <td className="match-row-detail-player" role="cell">
      <div className="match-row-detail-identity">
        <span className="match-row-portrait">
          <MatchChampion id={player.championId} data={data} label />
          <small aria-label={player.level == null ? '레벨 미상' : `레벨 ${player.level}`}>{player.level ?? '-'}</small>
        </span>
        {arena ? <ArenaAugments ids={player.augments} detail /> : <div className="match-row-detail-loadout">
          {[0, 1].map(i => <MatchAsset key={i} kind="spells" id={player.spells[i]} data={data} />)}
          {[player.runeKeystone ?? player.runePrimary, player.runeSecondary].map((id, i) => <MatchAsset key={i} kind="runes" id={id ?? undefined} data={data} />)}
        </div>}
        <div className="match-row-detail-name">
          <MatchPlayerName player={player} data={data} onSearch={onSearch} />
          {player.tier && <span className="match-row-tier match-row-detail-tier">
            <img src={tierCrest(player.tier)} alt="" />
            {/* 마스터 이상은 단계가 없다 */}
            {rankName(player.tier, /^(MASTER|GRANDMASTER|CHALLENGER)$/i.test(player.tier) ? null : player.tierDivision ?? null)}
          </span>}
        </div>
      </div>
    </td>
    {!arena && <td className="match-row-detail-rank" role="cell">
      <span className="match-row-detail-label">순위</span>
      {player.opScoreRank === 1 ? <span className="match-row-detail-pill" data-mvp="true">MVP</span>
        : player.opScoreRank != null && player.opScoreRank > 0 ? <span className="match-row-detail-pill">{player.opScoreRank}등</span> : '-'}
    </td>}
    <td className="match-row-detail-kda" role="cell">
      <span className="match-row-detail-label">KDA</span>
      <strong>{player.kills}/{player.deaths}/{player.assists}
        <span aria-label="킬관여율"> ({teamKills > 0 ? Math.round((player.kills + player.assists) / teamKills * 100) : 0}%)</span></strong>
      <small data-tier={player.deaths === 0 && player.kills + player.assists > 0 ? 5 : Math.min(5, Math.max(2, Math.floor((player.kills + player.assists) / player.deaths)))}>{player.deaths === 0 && player.kills + player.assists > 0 ? '퍼펙트' : `${((player.kills + player.assists) / Math.max(1, player.deaths)).toFixed(2)}`}</small>
    </td>
    <td className="match-row-detail-damage" role="cell">
      <span className="match-row-detail-label">피해량</span>
      {stat(damage)}
      {damage != null && <span className="match-row-detail-bar" aria-hidden="true">
        <span style={{ width: `${damageShare * 100}%` }} />
      </span>}
    </td>
    <td className="match-row-detail-taken" role="cell">
      {stat(taken)}
      {taken != null && <span className="match-row-detail-bar" aria-hidden="true">
        <span style={{ width: `${maxTaken > 0 ? taken / maxTaken * 100 : 0}%` }} />
      </span>}
    </td>
    <td className="match-row-detail-gold" role="cell"><span className="match-row-detail-label">골드</span>{stat(player.goldEarned)}</td>
    {!arena && <>
      <td className="match-row-detail-cs" role="cell">
        <span className="match-row-detail-label">CS</span>
        {stat(player.csAvailable === false ? null : player.cs)}
        {player.csAvailable !== false && player.cs != null && lengthSeconds > 0 && <small>분당 {(60 * player.cs / lengthSeconds).toFixed(1)}</small>}
      </td>
      <td className="match-row-detail-wards" role="cell">
        <AugmentTooltip anchorClassName="match-row-ward" text={() => <>
          <span className="counter-tooltip-stat match-row-ward-stat"><span>제어 와드</span><strong>{count(player.visionWardsBoughtInGame)}</strong></span>
          <span className="counter-tooltip-stat match-row-ward-stat"><span>와드 설치</span><strong>{count(player.wardPlace)}</strong></span>
          <span className="counter-tooltip-stat match-row-ward-stat"><span>와드 제거</span><strong>{count(player.wardKill)}</strong></span>
        </>}>
          <small>제어 {stat(player.visionWardsBoughtInGame)}</small>
          {stat(player.wardPlace)}/{stat(player.wardKill)}
        </AugmentTooltip>
      </td>
    </>}
    <td className="match-row-detail-items" role="cell">
      <div className="match-row-items">
        {Array.from({ length: 7 }, (_, index) => <MatchAsset key={index} id={player.items[index]} data={data} />)}
      </div>
    </td>
  </tr>;
}
