export type Timeline = (number | null)[];
type TeamSide = 'blue' | 'red';
type Tier = 'UNRANKED' | 'IRON' | 'BRONZE' | 'SILVER' | 'GOLD' | 'PLATINUM' | 'EMERALD'
  | 'DIAMOND' | 'MASTER' | 'GRANDMASTER' | 'CHALLENGER';

export type InGameParticipant = {
  teamId: number | null;
  laneId: number | null;
  championId: number | null;
  spell1Id: number | null;
  spell2Id: number | null;
  profileIconId: number | null;
  riotId: string;
  keystone: number | null;
  subStyle: number | null;
  puuid: string;
};

type WinStat = { winrate?: number | null; count?: number | null };
type ParticipantInfo = {
  tier: Tier;
  rank: 'I' | 'II' | 'III' | 'IV' | null;
  lp: number | null;
  psScore: number | null;
  mainLane: number | null;
  mainLanes: number[] | null;
  ganked: number | null;
  turrets: number | null;
  seasonStat: WinStat | null;
  championStat: (WinStat & { kda?: number | null }) | null;
  matchResults: { championId: number; win: boolean }[];
};

export type InGameSnapshot = {
  participants: InGameParticipant[];
  participantInfo: Record<string, ParticipantInfo>;
  bannedChampions: { teamId: number; championId: number }[];
  adApRatio: Record<TeamSide, { ap: number | null; ad: number | null; trueDamage: number | null }>;
  predictedWinrate: Record<TeamSide, number | null>;
  timelineWinrate: Record<TeamSide, Record<string, Timeline> & { total: Timeline }>;
  gameStartTime: number | null;
  gameQueueConfigId: number | null;
  mapId: number | null;
};

export type SnapshotResult = { selfPuuid: string | null; snapshot: InGameSnapshot };
export type InGameState =
  | { status: 'idle' | 'loading' | 'failed' }
  | { status: 'ready'; result: SnapshotResult; minutes: number | null };
