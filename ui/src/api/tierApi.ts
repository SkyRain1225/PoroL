import type { TeamTier } from '../teamShuffle';

export type Lane = 'top' | 'jungle' | 'mid' | 'bottom' | 'support' | 'aram';

export interface PatchVersion {
  id: number;
  label: string;
}

export interface TierEntry {
  rank: number;
  /** Previous patch rank minus current rank (positive means moved up). */
  rankChange?: number | null;
  championId: number;
  name: string;
  winRate: number;
  pickRate: number;
  banRate: number;
  tier: number;
  isHoney?: boolean;
  isOp?: boolean;
}

export interface ChampionMatchup {
  championId: number;
  winRate: number;
}

export interface ChampionCounters {
  easy: ChampionMatchup[];
  hard: ChampionMatchup[];
}

export type TierId = number;

export type Skill = 'Q' | 'W' | 'E' | 'R';

export interface RunePageData {
  primaryStyle: number;
  subStyle: number;
  primary: number[];
  secondary: number[];
  shards: number[];
}

export interface RiftRow {
  ids: number[];
  winRate: number | null;
  pickRate: number | null;
  games: number | null;
}
export interface SkillBuildOption {
  priority: Skill[];
  order: Skill[];
  winRate: number | null;
  pickRate: number | null;
  games: number | null;
}
export interface RuneStat {
  winRate: number;
  pickRate: number;
  games: number;
}
export type RunePageStat = Omit<RunePageData, 'shards'> & RuneStat;
export type ShardOption = Pick<RunePageData, 'shards'> & RuneStat;

export interface RiftBuild {
  tier: number | null;
  lanes: { lane: Lane; ratio: number }[];
  coreItems: RiftRow[];
  core4Items?: RiftRow[];
  core5Items?: RiftRow[];
  starterItems: RiftRow[];
  spells: RiftRow[];
  lastItems: number[];
  boots: number[];
  skillOrder: Skill[];
  skillPriority: Skill[];
  /** Up to two lol.ps skill builds, most picked first. */
  skillBuilds?: SkillBuildOption[];
  runes: (RunePageData & Pick<RiftRow, 'winRate' | 'pickRate'>)[];
  runePages?: RunePageStat[];
  shardOptions?: ShardOption[];
  runeStats?: Record<number, RuneStat>;
  weak: RiftOpponent[];
  strong: RiftOpponent[];
}
export type RiftOpponent = { championId: number; winRate: number; games: number | null };
export type RiftSynergyGroup = {
  lane: Exclude<Lane, 'aram'>;
  rows: (RiftOpponent & { games: number; synergy: number })[];
};

export interface GameAsset {
  name: string;
  icon: string;
}

export interface GameData {
  items: Record<string, GameAsset & { gold?: number; description?: string }>;
  spells: Record<string, GameAsset & { description?: string; cooldown?: string }>;
  runes: Record<string, GameAsset & { description?: string }>;
  runeTrees: { id: number; slots: number[][] }[];
  champions: Record<string, { name: string }>;
}

export type ChampionQuery = { lane: Lane; tier: TierId; version: number | null };
type RiftQuery = { lane: Lane; tier: TierId; version?: number };


export type OpggMode = 'arena' | 'aram';
export type ModeQuery = { region: 'kr' | 'global'; patch?: string; tier?: string };
export interface ModeChampion {
  id: number; key: string; name: string; image_url: string;
  tier: number | null; rank: number | null; win_rate: number | null; pick_rate: number | null;
  avg_place?: number | null;
  rank_change?: number | null;
}
export interface ModeList { entries: ModeChampion[]; versions: string[]; patch: string }
export interface ModeBuild {
  champion: ModeChampion;
  patch: string;
  stats: { avg_place: number; first_place: number; ban_rate: number } | null;
  teammates: {
    champion_name: string; champion_image_url: string; avg_place: number;
    play?: number; pick_rate?: number; first_place_rate?: number;
    champion_id?: number; champion_key?: string;
  }[];
  failed_tables: string[];
  tables: { title: string; headers: string[]; rows: {
    text: string[]; skill_order?: Skill[]; skill_priority?: Skill[]; images: { name: string; image_url: string }[];
  }[][] }[];
  runes: { primary_rune_ids: number[]; secondary_rune_ids: number[]; stat_mod_ids: number[];
    win_rate: number; play: number; pick_rate: number }[];
}

export interface MayhemList<T> {
  patch: string;
  versions?: string[];
  entries: T[];
}

export interface MayhemChampionRow {
  championId: number;
  patch?: string;
  key: string;
  name: string;
  imageUrl: string;
  tier: number;
  rank: number;
}

export interface MayhemAugment {
  augmentId: number;
  name: string;
  rarity: 'silver' | 'gold' | 'prismatic';
  description: string | null;
  icon: string | null;
  tier: number;
  topChampions: { id: number; name: string; imageUrl: string }[];
}

export interface MayhemBuildRow {
  assets: { name: string; image_url: string }[];
  winRate?: number | null;
  pickRate?: number | null;
  games?: number | null;
}

export interface MayhemBuild {
  patch: string;
  champion: MayhemChampionRow;
  coreItems: MayhemBuildRow[];
  core4Items?: MayhemBuildRow[];
  core5Items?: MayhemBuildRow[];
  starterItems: MayhemBuildRow[];
  boots: MayhemBuildRow[];
  lastItems: MayhemBuildRow[];
  spells: MayhemBuildRow[];
  skillPriority: Skill[];
  skillOrder: Skill[];
}

export interface ArenaChampionAugment {
  tier: number;
  augmentId: number;
  name: string | null;
  icon: string | null;
  description: string | null;
  rarity: number | null;
  pickRate: number;
}

export interface TeamParticipant {
  id: string;
  teamId: 100 | 200 | 300;
  gameName: string | null;
  tagLine: string | null;
  profileIconId: number | null;
  tier: TeamTier;
}

export type TeamLobby =
  | { status: 'offline' | 'noLobby' }
  | { status: 'ready'; participants: TeamParticipant[] };

export interface PatchChange {
  patch: string;
  date: string | null;
  label: string | null;
  content: string;
}

export interface PatchNoteChange {
  entityId?: number | null;
  title: string;
  type: string;
  summary: string;
  playerNote: string;
  details: { text: string | null; gameMode: string | null; targetKey: string | null; type: string | null }[];
}

export interface PatchNotes {
  patchVersion: string;
  officialUrl: string;
  champions: PatchNoteChange[];
  items: PatchNoteChange[];
  runesSystems: PatchNoteChange[];
  arenaAram: PatchNoteChange[];
}

export interface TierApi {
  patchHistory(championId: number): Promise<PatchChange[]>;
  latestPatchNotes(): Promise<PatchNotes>;
  teamLobby(): Promise<TeamLobby>;
  modeList(mode: OpggMode, query: ModeQuery): Promise<ModeList>;
  modeBuild(mode: OpggMode, key: string, query: ModeQuery): Promise<ModeBuild>;
  arenaAugments(championId: number): Promise<ArenaChampionAugment[]>;
  mayhemChampionAugments(key: string, patch?: string): Promise<MayhemAugment[] | null>;
  mayhemChampions(patch?: string): Promise<MayhemList<MayhemChampionRow>>;
  mayhemAugments(patch?: string): Promise<MayhemList<MayhemAugment>>;
  mayhemChampionBuild(key: string, patch?: string): Promise<MayhemBuild | null>;
  versions(): Promise<PatchVersion[]>;
  tierList(lane: Lane, options: { tier: TierId; version: number | null }): Promise<TierEntry[]>;
  counters(championId: number, options: ChampionQuery): Promise<ChampionCounters>;
  riftBuild(championId: number, options: RiftQuery): Promise<RiftBuild>;
  riftSynergy(championId: number, options: RiftQuery): Promise<RiftSynergyGroup[]>;
  savedRiftBuild(championId: number, options: RiftQuery): Promise<RiftBuild | null>;
  gameData(): Promise<GameData>;
}
