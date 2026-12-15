import { invoke } from '@tauri-apps/api/core';
import type { ModeBuild, ModeList, RiftBuild, RiftSynergyGroup, ChampionCounters, GameData, PatchVersion, TierApi, TierEntry } from './tierApi';
import type { ArenaChampionAugment, MayhemAugment, MayhemBuild, MayhemBuildRow, MayhemChampionRow, MayhemList } from './tierApi';
import type { PatchChange, PatchNotes, TeamLobby } from './tierApi';

export function openOfficialPatchNotes(url: string) {
  return invoke<void>('open_official_patch_notes', { url });
}

type MayhemBuildResponseRow = MayhemBuildRow | MayhemBuildRow['assets'];
type OptionalMayhemBuildField = 'starterItems' | 'boots' | 'lastItems' | 'skillPriority' | 'skillOrder';
type MayhemBuildResponse = Omit<MayhemBuild, 'coreItems' | 'spells' | OptionalMayhemBuildField>
  & Partial<Pick<MayhemBuild, OptionalMayhemBuildField>>
  & { coreItems: MayhemBuildResponseRow[]; spells: MayhemBuildResponseRow[] };

function mayhemBuildRow(row: MayhemBuildResponseRow): MayhemBuildRow {
  return Array.isArray(row) ? { assets: row } : row;
}

function riftBuildDefaults(build: RiftBuild): RiftBuild {
  return { ...build, core4Items: build.core4Items ?? [], core5Items: build.core5Items ?? [] };
}

const dummyTiers = ['challenger', 'diamond', 'emerald', 'platinum', 'gold', 'silver', 'bronze', 'iron', 'master', 'unranked'] as const;
const dummyTeamLobby: TeamLobby = {
  status: 'ready',
  participants: dummyTiers.map((tier, index) => ({
    id: `dummy-${index + 1}`,
    teamId: index < 5 ? 100 : 200,
    gameName: `테스트 ${index + 1}`,
    tagLine: 'KR1',
    profileIconId: null,
    tier,
  })),
};

export const tauriTierApi: TierApi = {
  teamLobby() {
    return invoke<TeamLobby>('team_lobby');
  },
  modeList(mode, query) {
    return invoke<ModeList>(mode + '_champions', { query });
  },
  modeBuild(mode, key, query) {
    return invoke<ModeBuild>(mode + '_champion', { key, query });
  },
  arenaAugments(championId) {
    return invoke<ArenaChampionAugment[]>('arena_augments', { championId });
  },
  mayhemChampionAugments(key, patch) {
    return invoke<MayhemAugment[] | null>('mayhem_champion_augments', { key, patch });
  },
  mayhemChampions(patch) {
    return invoke<MayhemList<MayhemChampionRow>>('mayhem_champions', { patch });
  },
  mayhemAugments(patch) {
    return invoke<MayhemList<MayhemAugment>>('mayhem_augments', { patch });
  },
  async mayhemChampionBuild(key, patch) {
    const build = await invoke<MayhemBuildResponse | null>('mayhem_champion_build', { key, patch });
    if (!build) return null;
    return {
      ...build,
      coreItems: build.coreItems.map(mayhemBuildRow),
      starterItems: build.starterItems ?? [],
      boots: build.boots ?? [],
      lastItems: build.lastItems ?? [],
      spells: build.spells.map(mayhemBuildRow),
      skillPriority: build.skillPriority ?? [],
      skillOrder: build.skillOrder ?? [],
    };
  },
  versions() {
    return invoke<PatchVersion[]>('tier_versions');
  },
  tierList(lane, { tier, version }) {
    return invoke<TierEntry[]>('tier_list', { lane, tier, version });
  },
  patchHistory(championId) {
    return invoke<PatchChange[]>('champion_patch_history', { championId });
  },
  latestPatchNotes() {
    return invoke<PatchNotes>('latest_patch_notes');
  },
  counters(championId, { lane, tier, version }) {
    return invoke<ChampionCounters>('champion_counters', { championId, lane, tier, version });
  },
  async riftBuild(championId, options) {
    return riftBuildDefaults(await invoke<RiftBuild>('rift_build', { championId, ...options }));
  },
  riftSynergy(championId, options) {
    return invoke<RiftSynergyGroup[]>('rift_synergy', { championId, ...options });
  },
  async savedRiftBuild(championId, options) {
    const build = await invoke<RiftBuild | null>('saved_rift_build', { championId, ...options });
    return build && riftBuildDefaults(build);
  },
  gameData() {
    return invoke<GameData>('game_data');
  },
};
