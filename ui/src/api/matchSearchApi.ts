import { invoke } from '@tauri-apps/api/core';

type RankLabel = string | number | null;
export type RiotId = { name: string; tag: string };

export function parseRiotId(value: string): RiotId | undefined {
  const parts = value.split('#').map(part => part.trim());
  const [name, tag] = parts;
  if (parts.length !== 2 || !name || !tag || [...name].length > 64 || [...tag].length > 16
    || /[\u0000-\u001f\u007f-\u009f]/u.test(name + tag)) return undefined;
  return { name, tag: tag.toUpperCase() };
}

type SeasonRank = { tier: string; rank: string; lp: number | null };
export type SeasonTier = SeasonRank & { season: string; highRank: SeasonRank | null };

export type OpggPlayer = {
  gameName: string;
  tagLine: string;
  puuid: string;
  profileIconId: number;
  summonerLevel: number | null;
  championId: number;
  level: number | null;
  teamKey: string;
  placement: number | null;
  augments: number[];
  position: string | null;
  items: number[];
  spells: number[];
  runeKeystone: number | null;
  runePrimary: number | null;
  runeSecondary: number | null;
  kills: number;
  deaths: number;
  assists: number;
  cs: number;
  csAvailable?: boolean;
  win?: boolean | null;
  laneScore?: number | null;
  totalDamageDealtToChampions?: number | null;
  totalDamageTaken?: number | null;
  goldEarned?: number | null;
  wardPlace?: number | null;
  wardKill?: number | null;
  visionWardsBoughtInGame?: number | null;
  opScore: number | null;
  opScoreRank: number | null;
  largestMultiKill?: number | null;
  isOpscoreMaxInTeam?: boolean | null;
  keyword?: string | null;
  lpChange: number | null;
  tier: string | null;
  tierDivision?: number | null;
};

export type OpggGame = {
  gameId: string;
  version: string;
  createdAt: number;
  createdAtRaw: string;
  lengthSeconds: number;
  queueId: number | null;
  win: boolean | null;
  remake: boolean;
  averageTier?: string | null;
  averageTierDivision?: number | null;
  me: OpggPlayer;
  players: OpggPlayer[];
};

export type Rune = { id: number; imageUrl: string; active: boolean };

export type OpggBuild = {
  items: { minute: string; events: { itemId: number; amount: number; sold: boolean }[] }[];
  skillOrder: string[];
  skills: { key: string; imageUrl: string }[];
  runes: { primaryStyleId: number; subStyleId: number; main: Rune[][]; sub: Rune[][]; shards: Rune[][] };
};

export type FowLpGame = {
  startedAt: number;
  endedAt: number;
  championId: number;
  queueId: number;
  kills: number;
  deaths: number;
  assists: number;
  lpChange: number;
};

export type OpggPage = { games: OpggGame[]; nextCursor: string | null };

export type SummonerSuggestion = {
  gameName: string;
  tagLine: string;
  tier: string;
  rank: string;
  profileIconId: number | null;
  lp: number | null;
};

export type SummonerSearch = {
  pastSeasons: SeasonTier[];
  profile: {
    gameName: string;
    tagLine: string;
    puuid: string;
    profileIconId: number;
    summonerLevel: number;
    tier: RankLabel;
    rank: RankLabel;
    leaguePoints: number | null;
    wins: number | null;
    losses: number | null;
    updatedAt: string | null;
  };
  mostPlayed: MostPlayedChampion[];
};

export type MostPlayedChampion = {
  championId: number;
  kills: number;
  deaths: number;
  assists: number;
  counts: number;
  wins: number;
  losses: number;
  cs: number;
  gameLengthSecond: number;
};

export type MostPlayedQueue = 'RANKED' | 'SOLORANKED' | 'FLEXRANKED';

export type LpPoint = { createdAt: string; tier: string; division: number | null; lp: number };
export type FlexRank = { tier: string | null; rank: string | null; leaguePoints: number | null; wins: number; losses: number };
export type LpHistoryKind = 'DAY' | 'WEEK' | 'MONTH';

export const matchSearchApi = {
  flexRank: (riotId: RiotId) => invoke<FlexRank | null>('search_flex_rank', { ...riotId }),
  mostChampions: (riotId: RiotId, gameType: MostPlayedQueue) =>
    invoke<MostPlayedChampion[]>('search_most_champions', { ...riotId, gameType }),
  fowLp: (riotId: RiotId) => invoke<FowLpGame[]>('search_fow_lp', { ...riotId }),
  lpHistory: (riotId: RiotId, kind: LpHistoryKind) => invoke<LpPoint[]>('search_lp_history', { ...riotId, kind }),
  suggest: (query: string) => invoke<SummonerSuggestion[]>('search_summoner_suggest', { query }),
  opggGames: (riotId: RiotId, cursor: string | null = null, gameType = 'total') =>
    invoke<OpggPage>('search_opgg_games', { ...riotId, cursor, gameType }),
  opggBuild: async (riotId: RiotId, args: { gameId: string; version: string; createdAt: string; puuid: string }) =>
    '__TAURI_INTERNALS__' in window ? invoke<OpggBuild | null>('search_opgg_build', { ...riotId, ...args }) : null,
  summoner: (riotId: RiotId, refresh = false) => invoke<SummonerSearch>('search_summoner', { ...riotId, refresh }),
};

export function matchSearchError(error: unknown) {
  switch (error) {
    case 'notFound': return '소환사를 찾을 수 없습니다. 이름과 태그를 확인해 주세요.';
    case 'invalidInput': return '검색 정보가 올바르지 않습니다.';
    case 'parse': return 'op.gg 응답을 읽을 수 없습니다.';
    default: return 'op.gg에 연결하지 못했습니다.';
  }
}
