import type { RiftBuild, GameData, Lane, MayhemAugment, Skill, TierApi } from './tierApi';

type MockRow = [
  championId: number,
  name: string,
  tier: number,
  winRate: number,
  pickRate: number,
  banRate: number,
];

type RankedLane = Exclude<Lane, 'aram'>;

const synergyLanes: Record<RankedLane, RankedLane[]> = {
  top: ['jungle'], jungle: ['mid', 'support'], mid: ['jungle'], bottom: ['support'], support: ['bottom', 'jungle'],
};

const rowsByLane: Record<RankedLane, MockRow[]> = {
  top: [
    [266, '아트록스', 1, 0.528, 0.123, 0.186],
    [122, '다리우스', 1, 0.519, 0.089, 0.224],
    [897, '크산테', 2, 0.507, 0.079, 0.072],
    [164, '카밀', 2, 0.516, 0.062, 0.054],
    [114, '피오라', 2, 0.508, 0.058, 0.103],
    [58, '레넥톤', 3, 0.499, 0.071, 0.039],
    [24, '잭스', 3, 0.503, 0.067, 0.086],
    [39, '이렐리아', 2, 0.512, 0.052, 0.084],
    [516, '오른', 4, 0.496, 0.043, 0.021],
  ],
  jungle: [
    [64, '리 신', 1, 0.523, 0.152, 0.104],
    [234, '비에고', 1, 0.518, 0.111, 0.148],
    [121, '카직스', 2, 0.513, 0.084, 0.096],
    [76, '니달리', 2, 0.509, 0.075, 0.113],
    [104, '그레이브즈', 2, 0.504, 0.081, 0.065],
    [254, '바이', 3, 0.501, 0.077, 0.058],
    [59, '자르반 4세', 3, 0.498, 0.064, 0.041],
    [120, '헤카림', 4, 0.489, 0.042, 0.031],
  ],
  mid: [
    [103, '아리', 1, 0.527, 0.129, 0.083],
    [238, '제드', 1, 0.515, 0.086, 0.267],
    [61, '오리아나', 2, 0.512, 0.072, 0.039],
    [134, '신드라', 2, 0.509, 0.065, 0.052],
    [7, '르블랑', 2, 0.506, 0.059, 0.141],
    [157, '야스오', 3, 0.502, 0.078, 0.119],
    [13, '라이즈', 3, 0.498, 0.046, 0.034],
    [4, '트위스티드 페이트', 4, 0.491, 0.037, 0.025],
  ],
  bottom: [
    [145, '카이사', 1, 0.524, 0.184, 0.115],
    [202, '진', 1, 0.521, 0.154, 0.076],
    [222, '징크스', 2, 0.516, 0.122, 0.043],
    [81, '이즈리얼', 2, 0.507, 0.139, 0.066],
    [51, '케이틀린', 2, 0.505, 0.117, 0.132],
    [22, '애쉬', 3, 0.502, 0.083, 0.049],
    [498, '자야', 3, 0.498, 0.059, 0.028],
    [236, '루시안', 4, 0.491, 0.045, 0.021],
  ],
  support: [
    [412, '쓰레쉬', 1, 0.524, 0.146, 0.091],
    [89, '레오나', 1, 0.519, 0.108, 0.082],
    [111, '노틸러스', 2, 0.511, 0.104, 0.136],
    [117, '룰루', 2, 0.509, 0.087, 0.121],
    [267, '나미', 2, 0.506, 0.074, 0.054],
    [16, '소라카', 3, 0.504, 0.063, 0.042],
    [497, '라칸', 3, 0.5, 0.058, 0.031],
    [201, '브라움', 4, 0.494, 0.045, 0.019],
  ],
};

const cdn = 'https://ddragon.leagueoflegends.com/cdn';
const imageRoot = `${cdn}/14.24.1/img`;

function assets(entries: Record<number, string>, icon: (file: string, id: string) => string) {
  return Object.fromEntries(Object.entries(entries).map(([id, value]) => {
    const [name = '', file = '', description, gold] = value.split('|');
    return [id, { name, icon: icon(file, id), ...(gold === undefined ? {} : { gold: Number(gold) }), ...(description === undefined ? {} : { description }) }];
  }));
}

const gameData: GameData = {
  items: assets({
    1001: '장화||<stats>이동 속도 25</stats>|300',
    1028: '루비 수정',
    1036: '롱소드',
    1052: '증폭의 고서',
    1055: '도란의 검',
    1056: '도란의 반지',
    1054: '도란의 방패',
    2003: '체력 물약||<active>사용 시</active> 체력을 <healing>회복</healing>합니다.|50',
    1101: '새끼 화염발톱',
    3865: '세계 지도',
    3047: '판금 장화',
    3111: '헤르메스의 발걸음||<stats>마법 저항력 20<br>이동 속도 45<br>강인함 30%</stats>|1250',
    3020: '마법사의 신발',
    3006: '광전사의 군화||<stats>공격 속도 25%<br>이동 속도 45</stats>|1100',
    3158: '명석함의 아이오니아 장화||<stats>스킬 가속 10<br>이동 속도 45</stats>|900',
    6610: '갈라진 하늘',
    3071: '칠흑의 양날 도끼',
    3053: '스테락의 도전',
    6333: '죽음의 무도',
    3074: '굶주린 히드라',
    3078: '삼위일체',
    3026: '수호 천사',
    6655: '루덴의 동반자',
    3157: '존야의 모래시계',
    4645: '그림자불꽃',
    3089: '라바돈의 죽음모자',
    3137: '무덤꽃',
    3031: '무한의 대검',
    3085: '루난의 허리케인||<stats>공격 속도 40%<br>치명타 확률 25%</stats>|2650',
    3032: '윤 탈 야생화살',
    3094: '고속 연사포',
    3036: '도미닉 경의 인사',
    3190: '강철의 솔라리 펜던트',
    3109: '기사의 맹세',
    3107: '구원',
    3075: '가시 갑옷||<stats>체력 150<br>방어력 75</stats><br><passive>가시</passive><br>기본 공격에 맞으면 <magicDamage>마법 피해</magicDamage>를 입힙니다.|2450',
    3110: '얼어붙은 심장',
  }, (_, id) => `${imageRoot}/item/${id}.png`),
  spells: {
    4: {
      name: '점멸',
      icon: `${imageRoot}/spell/SummonerFlash.png`,
      description: '커서 방향으로 짧은 거리를 순간이동합니다.',
      cooldown: '300',
    },
    7: {
      name: '회복',
      icon: `${imageRoot}/spell/SummonerHeal.png`,
      description: '자신과 아군 챔피언 한 명의 체력을 <healing>회복</healing>하고 이동 속도를 잠시 높입니다.',
      cooldown: '240',
    },
    ...assets({
      11: '강타|SummonerSmite',
      12: '순간이동|SummonerTeleport',
      14: '점화|SummonerDot',
      21: '방어막|SummonerBarrier',
    }, (file) => `${imageRoot}/spell/${file}.png`),
  },
  runes: assets({
    8000: '정밀|Styles/7201_Precision.png',
    8100: '지배|Styles/7200_Domination.png',
    8200: '마법|Styles/7202_Sorcery.png',
    8400: '결의|Styles/7204_Resolve.png',
    8300: '영감|Styles/7203_Whimsy.png',
    8005: '집중 공격|Styles/Precision/PressTheAttack/PressTheAttack.png|같은 적 챔피언을 연속으로 공격하면 추가 피해를 입히고, 전투 중 가하는 피해가 증가합니다.',
    8008: '치명적 속도|Styles/Precision/LethalTempo/LethalTempoTemp.png|적 챔피언을 기본 공격할 때마다 공격 속도가 증가합니다.',
    8021: '기민한 발놀림|Styles/Precision/FleetFootwork/FleetFootwork.png|이동하거나 공격하면 충전됩니다. 완전히 충전된 공격은 체력을 회복시키고 이동 속도를 높입니다.',
    8313: '삼중 물약|Styles/Inspiration/TripleTonic/TripleTonic.png',
    8316: '다재다능|Styles/Inspiration/JackOfAllTrades/JackofAllTrades2.png',
    8347: '우주적 통찰력|Styles/Inspiration/CosmicInsight/CosmicInsight.png',
    8010: '정복자|Styles/Precision/Conqueror/Conqueror.png|적 챔피언에게 피해를 입히면 적응형 능력치가 중첩됩니다.\n최대 중첩에서는 챔피언에게 입힌 피해의 일부만큼 체력을 회복합니다.',
    9101: '생명 흡수|Styles/Precision/AbsorbLife/AbsorbLife.png|대상을 처치하면 체력을 회복합니다.',
    9111: '승전보|Styles/Precision/Triumph.png|챔피언 처치에 관여하면 잃은 체력의 일부를 회복하고 추가 골드를 얻습니다.',
    8009: '침착|Styles/Precision/PresenceOfMind/PresenceOfMind.png|적 챔피언에게 피해를 입히면 마나나 기력을 회복합니다.',
    9105: '전설: 가속|Styles/Precision/LegendHaste/LegendHaste.png|전설 중첩을 쌓아 기본 스킬 가속을 얻습니다.',
    9103: '전설: 핏빛 길|Styles/Precision/LegendBloodline/LegendBloodline.png|전설 중첩을 쌓아 생명력 흡수를 얻습니다.',
    9104: '전설: 민첩함|Styles/Precision/LegendAlacrity/LegendAlacrity.png|전설 중첩을 쌓아 공격 속도를 얻습니다.',
    8014: '최후의 일격|Styles/Precision/CoupDeGrace/CoupDeGrace.png|체력이 낮은 적 챔피언에게 추가 피해를 입힙니다.',
    8017: '체력차 극복|Styles/Precision/CutDown/CutDown.png|체력이 높은 적 챔피언에게 추가 피해를 입힙니다.',
    8299: '최후의 저항|Styles/Sorcery/LastStand/LastStand.png|자신의 체력이 낮을 때 적 챔피언에게 추가 피해를 입힙니다.',
    8214: '콩콩이 소환|Styles/Sorcery/SummonAery/SummonAery.png|콩콩이는 적에게 피해를 입히거나 아군에게 보호막을 씌웁니다.',
    8229: '신비로운 유성|Styles/Sorcery/ArcaneComet/ArcaneComet.png|스킬로 적 챔피언에게 피해를 입히면 대상 위치에 유성을 떨어뜨립니다.',
    8230: '난입|Styles/Sorcery/PhaseRush/PhaseRush.png|적 챔피언에게 연속으로 공격이나 스킬을 적중시키면 이동 속도와 둔화 저항을 얻습니다.',
    8224: '무효화 구체|Styles/Sorcery/NullifyingOrb/Pokeshield.png|마법 피해를 받아 체력이 낮아지면 마법 피해를 흡수하는 보호막을 얻습니다.',
    8226: '마나순환 팔찌|Styles/Sorcery/ManaflowBand/ManaflowBand.png|스킬을 적 챔피언에게 적중시키면 최대 마나가 증가합니다.',
    8275: '빛의 망토|Styles/Sorcery/NimbusCloak/6361.png|소환사 주문을 사용한 뒤 잠시 이동 속도가 증가합니다.',
    8210: '깨달음|Styles/Sorcery/Transcendence/Transcendence.png|레벨에 따라 스킬 가속을 얻습니다.',
    8234: '기민함|Styles/Sorcery/Celerity/CelerityTemp.png|이동 속도 증가 효과가 강화되고 추가 이동 속도를 얻습니다.',
    8233: '절대 집중|Styles/Sorcery/AbsoluteFocus/AbsoluteFocus.png|체력이 높을 때 추가 적응형 능력치를 얻습니다.',
    8237: '주문 작열|Styles/Sorcery/Scorch/Scorch.png|스킬을 적 챔피언에게 적중시키면 잠시 후 추가 마법 피해를 입힙니다.',
    8232: '물 위를 걷는 자|Styles/Sorcery/Waterwalking/Waterwalking.png|강에 있을 때 이동 속도와 적응형 능력치를 얻습니다.',
    8236: '폭풍의 결집|Styles/Sorcery/GatheringStorm/GatheringStorm.png|게임 시간이 지날수록 적응형 능력치가 증가합니다.',
    8446: '철거|Styles/Resolve/Demolish/Demolish.png|포탑 근처에서 강력한 일격을 충전합니다.',
    8463: '생명의 샘|Styles/Resolve/FontOfLife/FontOfLife.png|적 챔피언을 둔화시키거나 이동 불가로 만들면 자신과 가까운 아군의 체력을 회복합니다.',
    8401: '보호막 강타|Styles/Resolve/MirrorShell/MirrorShell.png|보호막을 얻으면 다음 챔피언 대상 기본 공격이 추가 피해를 입힙니다.',
    8429: '사전 준비|Styles/Resolve/Conditioning/Conditioning.png|일정 시간이 지나면 방어력과 마법 저항력을 얻습니다.',
    8444: '재생의 바람|Styles/Resolve/SecondWind/SecondWind.png|적 챔피언에게 피해를 받은 뒤 일정 시간 동안 체력을 회복합니다.',
    8473: '뼈 방패|Styles/Resolve/BonePlating/BonePlating.png|적 챔피언에게 피해를 받은 뒤 해당 적의 후속 공격과 스킬 피해가 감소합니다.',
    8451: '과잉성장|Styles/Resolve/Overgrowth/Overgrowth.png|근처에서 미니언이나 몬스터가 죽을 때마다 최대 체력이 증가합니다.',
    8453: '소생|Styles/Resolve/Revitalize/Revitalize.png|회복과 보호막 효과가 강화되며, 체력이 낮은 대상에게는 효과가 더 커집니다.',
    8242: '불굴의 의지|Styles/Sorcery/Unflinching/Unflinching.png|군중 제어 효과를 받으면 잠시 방어력과 마법 저항력이 증가합니다.',
  }, (file) => `${cdn}/img/perk-images/${file}`),
  runeTrees: [
    { id: 8100, slots: [[8112, 8124, 8128, 9923], [8126, 8139, 8143], [8136, 8120, 8138], [8135, 8105, 8106]] },
    { id: 8300, slots: [[8351, 8360, 8369], [8306, 8304, 8321], [8313, 8352, 8345], [8347, 8410, 8316]] },
    { id: 8000, slots: [[8005, 8008, 8021, 8010], [9101, 9111, 8009], [9104, 9105, 9103], [8014, 8017, 8299]] },
    { id: 8400, slots: [[8437, 8439, 8465], [8446, 8463, 8401], [8429, 8444, 8473], [8451, 8453, 8242]] },
    { id: 8200, slots: [[8214, 8229, 8230], [8224, 8226, 8275], [8210, 8234, 8233], [8237, 8232, 8236]] },
  ],
  champions: {
    ...Object.fromEntries(Object.values(rowsByLane).flat().map(([id, name]) => [id, { name }])),
    86: { name: '가렌' },
  },
};

const buildsByLane: Record<RankedLane, { spell: number; start: number[]; boots: number; core: number[] }> = {
  top: { spell: 12, start: [1054, 2003], boots: 3047, core: [6610, 3071, 3053, 6333, 3074] },
  jungle: { spell: 11, start: [1101, 2003], boots: 3111, core: [6610, 3078, 3053, 6333, 3026] },
  mid: { spell: 14, start: [1056, 2003, 2003], boots: 3020, core: [6655, 4645, 3157, 3089, 3137] },
  bottom: { spell: 21, start: [1055, 2003], boots: 3006, core: [3032, 3085, 3031, 3094, 3036] },
  support: { spell: 7, start: [3865, 2003, 2003], boots: 3158, core: [3190, 3109, 3107, 3075, 3110] },
};

function simulateBuild(lane: RankedLane, alternate: boolean) {
  const { spell, start, boots, core } = buildsByLane[lane];
  const spellCaster = lane === 'mid' || lane === 'support';
  const priority: [Skill, Skill, Skill] = alternate ? ['Q', 'W', 'E'] : ['Q', 'E', 'W'];
  const [q, secondSkill, thirdSkill] = priority;
  const keystone = spellCaster ? (alternate ? 8214 : 8229) : (alternate ? 8008 : 8010);
  const coreItems = alternate ? [...core.slice(1), ...core.slice(0, 1)] : core;

  return {
    winRate: alternate ? 0.557 : 0.528,
    pickRate: alternate ? 0.21 : 0.64,
    spells: [4, spell],
    skillPriority: priority,
    skillOrder: [q, secondSkill, thirdSkill, q, q, 'R', q, secondSkill, q, secondSkill, 'R', secondSkill,
      secondSkill, thirdSkill, thirdSkill, 'R', thirdSkill, thirdSkill] as Skill[],
    runes: {
      primaryStyle: spellCaster ? 8200 : 8000,
      subStyle: 8400,
      primary: spellCaster ? [keystone, 8226, 8210, 8237] : [keystone, 9111, 9104, 8299],
      secondary: [8473, 8453],
      shards: [spellCaster ? 5008 : 5005, 5008, 5001],
    },
    startItems: start,
    boots,
    coreItems,
  };
}

const modeChampions = [
  { id: 86, key: 'garen', name: '가렌', tier: 1, rank: 1, rank_change: 3, win_rate: 0.54, pick_rate: 0.12, image_url: '' },
  { id: 103, key: 'ahri', name: '아리', tier: 2, rank: 2, rank_change: -1, win_rate: 0.52, pick_rate: 0.10, image_url: '' },
];
const arenaChampions = modeChampions.map(champion => ({
  ...champion, avg_place: champion.key === 'garen' ? 3.42 : 3.68,
}));

const latestMayhemPatch = '16.23';
const mayhemVersions = [latestMayhemPatch, '16.22'];

function mayhemPatch(patch = latestMayhemPatch) {
  if (!mayhemVersions.includes(patch)) throw new Error('Unknown Mayhem patch');
  return patch;
}
const mayhemAshe = {
  championId: 22, key: 'ashe', name: '애쉬', tier: 4, rank: 1,
  imageUrl: 'https://opgg-static.akamaized.net/meta/images/lol/16.23.1/champion/Ashe.png',
};
const mayhemNeedles = {
  augmentId: 2135, name: '바늘꽂이', rarity: 'prismatic', tier: 2,
  description: '기본 공격이 대상에게 대못을 박습니다.', icon: null, topChampions: [],
} satisfies MayhemAugment;

export const mockTierApi: TierApi = {
  async teamLobby() {
    return { status: 'offline' };
  },
  async modeList(mode, query) {
    return { entries: mode === 'arena' ? arenaChampions : modeChampions, patch: query.patch ?? '16.23', versions: ['16.23', '16.22'] };
  },
  async modeBuild(_mode, key, query) {
    const champion = modeChampions.find((c) => c.key === key);
    if (!champion) throw new Error('unknown champion');
    return { champion, patch: query.patch ?? '16.23', stats: null, failed_tables: [], tables: [], teammates: [], runes: [] };
  },
  async arenaAugments() {
    return [
      { augmentId: 97, name: '사악한 정신', rarity: 0, icon: null,
        description: '주문력이 ? 증가합니다.', tier: 2, pickRate: 0.0911 },
      { augmentId: 346, name: '샌드위치 빵', rarity: 2, icon: null,
        description: '스킬 가속이 증가합니다.', tier: 1, pickRate: 0.015 },
      { augmentId: 39, name: '서리 망령', rarity: 0, icon: null,
        description: '주변 적을 동결시킵니다.', tier: 1, pickRate: 0.018 },
      { augmentId: 1_001, name: '적응형 능력치', rarity: 1, icon: null,
        description: '적응형 능력치를 얻습니다.', tier: 3, pickRate: 0.052 },
    ];
  },
  async mayhemChampionAugments(key, patch) {
    mayhemPatch(patch);
    if (key !== mayhemAshe.key) return null;
    return [
      mayhemNeedles,
      { augmentId: 1238, name: '전환: 프리즘', rarity: 'gold', tier: 3, description: null, icon: null, topChampions: [] },
      { augmentId: 1205, name: '적응형 능력치', rarity: 'silver', tier: 5, description: null, icon: null, topChampions: [] },
    ];
  },
  async mayhemChampions(patch) {
    return { patch: mayhemPatch(patch), versions: mayhemVersions, entries: [mayhemAshe] };
  },
  async mayhemAugments(patch) {
    return { patch: mayhemPatch(patch), versions: mayhemVersions, entries: [{
      ...mayhemNeedles,
      topChampions: [{ id: mayhemAshe.championId, name: mayhemAshe.name, imageUrl: mayhemAshe.imageUrl }],
    }] };
  },
  async mayhemChampionBuild(key, patch) {
    const selectedPatch = mayhemPatch(patch);
    if (key !== mayhemAshe.key) return null;
    const item = (id: number, name: string) => ({
      name, image_url: `https://opgg-static.akamaized.net/meta/images/lol/16.23.1/item/${id}.png`,
    });
    const potion = item(2003, '체력 물약');
    const hurricane = item(3085, '루난의 허리케인');
    const blade = item(3153, '몰락한 왕의 검');
    return {
      patch: selectedPatch, champion: mayhemAshe,
      skillPriority: ['W', 'Q', 'E'],
      skillOrder: ['W', 'Q', 'E', 'W', 'W', 'R', 'W', 'Q', 'W', 'Q', 'R', 'Q', 'Q', 'E', 'E'],
      coreItems: [{
        assets: [hurricane, blade],
        winRate: 52 / 97, pickRate: 0.1603, games: 97,
      }],
      starterItems: [
        { assets: [item(6670, '절정의 화살'), potion], winRate: 221 / 426, pickRate: 0.36, games: 426 },
        { assets: [item(1053, '흡혈의 낫'), potion, potion], winRate: 153 / 302, pickRate: 0.25, games: 302 },
      ],
      boots: [
        { assets: [item(3006, '광전사의 군화')], winRate: 412 / 795, pickRate: 0.68, games: 795 },
        { assets: [item(3111, '헤르메스의 발걸음')], winRate: 107 / 212, pickRate: 0.18, games: 212 },
        { assets: [item(3158, '명석함의 아이오니아 장화')], winRate: 55 / 112, pickRate: 0.10, games: 112 },
      ],
      lastItems: [
        { assets: [hurricane], winRate: 305 / 562, pickRate: 0.47, games: 562 },
        { assets: [blade], winRate: 256 / 488, pickRate: 0.41, games: 488 },
        { assets: [item(3031, '무한의 대검')], winRate: 127 / 233, pickRate: 0.20, games: 233 },
      ],
      spells: [{
        assets: [
          { name: '점멸', image_url: 'https://opgg-static.akamaized.net/meta/images/lol/16.23.1/spell/SummonerFlash.png' },
          { name: '표식', image_url: 'https://opgg-static.akamaized.net/meta/images/lol/16.23.1/spell/SummonerSnowball.png' },
        ],
        winRate: 604 / 1234, pickRate: 0.74, games: 1234,
      }],
    };
  },
  async versions() {
    return [
      { id: 160, label: '26.23' },
      { id: 159, label: '26.22' },
    ];
  },
  async tierList(lane, _options) {
    await new Promise<void>((resolve) => setTimeout(resolve, 300));

    const rows = lane === 'aram' ? [] : rowsByLane[lane];
    return rows.map(([championId, name, tier, winRate, pickRate, banRate], index) => ({
      rank: index + 1,
      rankChange: [3, -2, 0, null][index % 4],
      championId,
      name,
      winRate,
      pickRate,
      banRate,
      tier,
      isHoney: index === 1 || index === 4,
      isOp: index === 0 || index === 2,
    }));
  },
  async patchHistory() {
    return [
      { patch: '26.12', date: '2026-06-10', label: 'buff', content: 'E - 반격\n피해량: 4% ⇒ 4.5%' },
      { patch: '26.10', date: null, label: null, content: '버그 수정: 예시 문구' },
    ];
  },
  async latestPatchNotes() {
    return {
      patchVersion: '16.23',
      officialUrl: '',
      champions: [
        { title: '애쉬', type: 'buff', summary: '기본 공격 피해량이 증가합니다.', playerNote: '', details: [] },
        {
          title: '리 신', type: 'nerf', summary: '스킬 피해량이 감소합니다.', playerNote: '',
          details: [
            { text: 'Q - 음파 · 피해량 : 55/80/105/130/155 (+추가 공격력의 115%) ⇒ 50/75/100/125/150 (+추가 공격력의 115%)', gameMode: null, targetKey: 'Q', type: 'nerf' },
          ],
        },
        {
          title: '아크샨', type: 'buff', summary: '영웅의 비상 피해량이 증가합니다.', playerNote: '',
          details: [
            { text: 'E - 영웅의 비상 · 피해량 : 8/16/24/32/40 (+공격력의 25%) ⇒ 12/21/30/39/48 (+공격력의 25%)', gameMode: null, targetKey: 'E', type: 'buff' },
          ],
        },
      ],
      items: [],
      runesSystems: [],
      arenaAram: [
        {
          title: '새 증강', type: 'added', summary: '칼바람 나락에 새 증강이 추가됩니다.', playerNote: '',
          details: [{ text: '칼바람 나락에서 선택할 수 있습니다.', gameMode: 'ARAM', targetKey: null, type: null }],
        },
      ],
    };
  },
  async counters(championId, { lane, version }) {
    const rows = lane === 'aram' ? [] : rowsByLane[lane];
    const index = rows.findIndex(([id]) => id === championId);
    if (version === null || index < 0) return { easy: [], hard: [] };

    const opponents = [...rows.slice(index + 1), ...rows.slice(0, index)];
    return {
      easy: opponents.slice(0, 3).map(([id], rank) => ({ championId: id, winRate: 0.566 - rank * 0.013 })),
      hard: opponents.slice(3, 6).map(([id], rank) => ({ championId: id, winRate: 0.436 + rank * 0.012 })),
    };
  },
  async savedRiftBuild() {
    return null;
  },
  async riftSynergy(championId, { lane }) {
    if (lane === 'aram') return [];
    const scores = [111.03, -12.34, 88.84, 317.62];
    return synergyLanes[lane].map(partnerLane => ({
      lane: partnerLane,
      rows: rowsByLane[partnerLane].filter(([id]) => id !== championId).slice(0, scores.length)
        .map(([id, , , winRate], index) => ({
          championId: id, games: 9601 - index * 1100, winRate, synergy: scores[index] ?? 0,
        })),
    }));
  },
  async riftBuild(championId, { lane }) {
    const empty: RiftBuild = {
      lanes: [], tier: null, coreItems: [], core4Items: [], core5Items: [], starterItems: [], spells: [], boots: [],
      lastItems: [], skillOrder: [], skillPriority: [], runes: [], weak: [], strong: [],
    };
    const laneIds = Object.keys(rowsByLane) as RankedLane[];
    const mainLane = laneIds.find((id) => rowsByLane[id].some(([id]) => id === championId));
    if (!mainLane) return empty;

    const others = laneIds.filter((id) => id !== mainLane);
    const ratios = [0.924, 0.051, 0.017, 0.008, 0];
    const lanes = [mainLane, ...others].map((id, index) => ({ lane: id, ratio: ratios[index] ?? 0 }));
    const share = lanes.find(({ lane: id }) => id === lane)?.ratio ?? 0;
    if (lane === 'aram' || share === 0) return { ...empty, lanes };

    const builds = [simulateBuild(lane, false)];
    if (lane === mainLane) builds.push(simulateBuild(lane, true));
    const first = builds[0]!;
    const row = (ids: number[]) => ({ ids, games: null, winRate: null, pickRate: null });
    const lateCore = (ids: number[], winRate: number, pickRate: number, games: number) => ({
      ids, winRate, pickRate, games,
    });
    const candidates = [...rowsByLane[lane], ...laneIds.filter((id) => id !== lane).flatMap((id) => rowsByLane[id])]
      .filter(([id]) => id !== championId);
    return {
      lanes, tier: 2,
      coreItems: builds.map(b => row(b.coreItems.slice(0, 3))),
      core4Items: [
        lateCore(first.coreItems.slice(3, 4), 0.6297, 0.1902, 2144),
        lateCore(first.coreItems.slice(4, 5), 0.6072, 0.1438, 1621),
        lateCore(first.coreItems.slice(2, 3), 0.5784, 0.1031, 1162),
      ],
      core5Items: [
        lateCore(first.coreItems.slice(4, 5), 0.6422, 0.1147, 531),
        lateCore(first.coreItems.slice(3, 4), 0.6198, 0.0811, 375),
        lateCore(first.coreItems.slice(2, 3), 0.5924, 0.0583, 270),
      ],
      starterItems: [row(first.startItems)], spells: [row(first.spells)], boots: [first.boots],
      lastItems: first.coreItems, skillOrder: first.skillOrder, skillPriority: first.skillPriority,
      runes: builds.map(b => ({ ...b.runes, winRate: b.winRate, pickRate: b.pickRate })),
      ...(championId === 39 && lane === 'top' && {
        runePages: [
          { subStyle: 8300, secondary: [8313, 8316], winRate: 0.5165, pickRate: 0.7145, games: 27544 },
          { subStyle: 8300, secondary: [8313, 8347], winRate: 0.4977, pickRate: 0.1149, games: 4430 },
          { subStyle: 8400, secondary: [8242, 8473], winRate: 0.4803, pickRate: 0.1091, games: 4206 },
        ].map(page => ({ ...page, primaryStyle: 8000, primary: [8010, 9111, 9104, 8299] })),
        shardOptions: [
          { shards: [5005, 5008, 5011], winRate: 0.5126, pickRate: 0.8399, games: 34335 },
          { shards: [5005, 5008, 5001], winRate: 0.4913, pickRate: 0.1494, games: 6106 },
        ],
        runeStats: { 9104: { winRate: 0.5091, pickRate: 1, games: 40786 } },
      }),
      weak: candidates.slice(0, 8).map(([id], index) => ({
          championId: id, games: 350 + (id % 20) * 14, winRate: 0.428 + index * 0.009,
        })),
      strong: candidates.slice(8, 16).map(([id], index) => ({
          championId: id, games: 340 + (id % 20) * 13, winRate: 0.581 - index * 0.009,
        })),
    };
  },
  async gameData() {
    return gameData;
  },
};
