import { AugmentTooltip } from './Arena';
import { ArenaAugments } from './ArenaAugments';
import { arenaTeamIcon, arenaTeams } from './arenaTeams';
import type { OpggGame, OpggPlayer } from './api/matchSearchApi';
import type { GameData } from './api/tierApi';
import { championName, MatchAsset, MatchChampion } from './MatchSearchAssets';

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
  ['player', '플레이어'], ['rank', 'OP 순위'], ['kda', 'KDA'], ['damage', '챔피언 딜량'],
  ['taken', '받은 피해'], ['gold', '골드'], ['cs', 'CS'], ['wards', '와드 설치/제거'], ['items', '아이템'],
] as const;
// 아레나에서는 의미 없는 열
const arenaHidden = new Set<string>(['rank', 'cs', 'wards']);
// op.gg 포지션 값. 없거나 모르는 값(아레나·칼바람 등)은 받은 순서를 유지한다.
const positionOrder: Record<string, number> = { TOP: 0, JUNGLE: 1, MID: 2, ADC: 3, BOTTOM: 3, SUPPORT: 4 };
const positionRank = (player: OpggPlayer) => positionOrder[player.position ?? ''] ?? 5;
const numberFormat = new Intl.NumberFormat('ko-KR');
const stat = (value: number | null | undefined) => value == null ? '-' : numberFormat.format(value);

export function MatchSearchDetail({ game, data, onSearch }: { game: OpggGame; data?: GameData; onSearch?: PlayerSearch }) {
  const teams = new Map<string, OpggPlayer[]>([[game.me.teamKey, []]]);
  let maxDamage = 0;
  for (const player of game.players) {
    const team = teams.get(player.teamKey);
    if (team) team.push(player);
    else teams.set(player.teamKey, [player]);
    maxDamage = Math.max(maxDamage, player.totalDamageDealtToChampions ?? 0);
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
      const gold = players.every(player => player.goldEarned != null)
        ? players.reduce((total, player) => total + (player.goldEarned ?? 0), 0) : null;
      return <table key={team} className="match-row-detail-table" data-win={win ?? undefined} role="table">
        <thead role="rowgroup"><tr role="row">
          {columns.filter(([key]) => !arena || !arenaHidden.has(key)).map(([key, title]) => <th key={key} className={`match-row-detail-${key}`} scope="col" role="columnheader">
            {key === 'player' ? <div className="match-row-detail-team">
              <strong>{placement != null ? `#${placement}` : win == null ? (game.remake ? '다시하기' : '-') : win ? '승리' : '패배'}</strong>
              {arenaTeam && <img src={arenaTeamIcon(arenaTeam[1])} alt="" />}
              <span>({label}팀)</span>
              {!arena && <span className="match-row-detail-totals">{stat(kills)}킬 · {stat(gold)} 골드</span>}
            </div> : title}
          </th>)}
        </tr></thead>
        <tbody role="rowgroup">
          {[...players].sort((a, b) => positionRank(a) - positionRank(b)).map((player, index) => <DetailPlayer key={player.puuid || index} player={player} data={data}
            onSearch={onSearch} maxDamage={maxDamage} arena={arena} me={!!game.me.puuid && player.puuid === game.me.puuid} />)}
        </tbody>
      </table>;
    })}
  </div>;
}

function DetailPlayer({ player, data, onSearch, maxDamage, me, arena }: PlayerNameProps & { maxDamage: number; me: boolean; arena: boolean }) {
  const damage = player.totalDamageDealtToChampions;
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
        </div>
      </div>
    </td>
    {!arena && <td className="match-row-detail-rank" role="cell">
      <span className="match-row-detail-label">OP 순위</span>
      {player.opScoreRank != null && player.opScoreRank > 0 ? `${player.opScoreRank}등` : '-'}
    </td>}
    <td className="match-row-detail-kda" role="cell">
      <span className="match-row-detail-label">KDA</span>
      <strong>{player.kills} / {player.deaths} / {player.assists}</strong>
      <small>{player.deaths === 0 ? '퍼펙트' : `${((player.kills + player.assists) / player.deaths).toFixed(2)}:1`}</small>
    </td>
    <td className="match-row-detail-damage" role="cell">
      <span className="match-row-detail-label">챔피언 딜량</span>
      {stat(damage)}
      {damage != null && <span className="match-row-detail-bar" aria-hidden="true">
        <span style={{ width: `${damageShare * 100}%` }} />
      </span>}
    </td>
    <td className="match-row-detail-taken" role="cell">{stat(player.totalDamageTaken)}</td>
    <td className="match-row-detail-gold" role="cell"><span className="match-row-detail-label">골드</span>{stat(player.goldEarned)}</td>
    {!arena && <>
      <td className="match-row-detail-cs" role="cell"><span className="match-row-detail-label">CS</span>{stat(player.csAvailable === false ? null : player.cs)}</td>
      <td className="match-row-detail-wards" role="cell">
        {stat(player.wardPlace)} / {stat(player.wardKill)}
        <small>제어 {stat(player.visionWardsBoughtInGame)}</small>
      </td>
    </>}
    <td className="match-row-detail-items" role="cell">
      <div className="match-row-items">
        {Array.from({ length: 7 }, (_, index) => <MatchAsset key={index} id={player.items[index]} data={data} />)}
      </div>
    </td>
  </tr>;
}
