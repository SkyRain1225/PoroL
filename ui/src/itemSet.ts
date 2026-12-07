import type { RiftBuild, RiftRow } from './api/tierApi';

const titles = {
  set: (championName: string) => `PoroL ${championName}`,
  starter: '시작 아이템',
  boots: '신발',
  recommended: '추천 아이템',
  pickRate: '픽률',
  winRate: '승률',
  core: '코어 아이템',
};

// Match the percentage formatting in BuildSections.
const percent = new Intl.NumberFormat('ko-KR', {
  style: 'percent', minimumFractionDigits: 2, maximumFractionDigits: 2,
});

function recommendedTitle({ pickRate, winRate }: RiftRow) {
  const parts = [titles.recommended];
  if (pickRate != null) parts.push(`${titles.pickRate}: ${percent.format(pickRate)}`);
  if (winRate != null) parts.push(`${titles.winRate}: ${percent.format(winRate)}`);
  return parts.join(' | ');
}

function block(name: string, ids: readonly number[], combine = false) {
  if (!combine) return { name, items: ids.map(item_id => ({ item_id, count: 1 })) };

  const counts = new Map<number, number>();
  for (const id of ids) counts.set(id, (counts.get(id) ?? 0) + 1);
  return { name, items: Array.from(counts, ([item_id, count]) => ({ item_id, count })) };
}

export function riftItemSet(build: RiftBuild, championName: string) {
  const blocks = [
    block(titles.starter, build.starterItems[0]?.ids ?? [], true),
    block(titles.boots, build.boots.slice(0, 4)),
    ...build.coreItems.slice(0, 6).map(row => block(recommendedTitle(row), row.ids)),
    block(titles.core, build.lastItems.slice(0, 9)),
  ].filter(({ items }) => items.length > 0);
  return blocks.length ? { name: titles.set(championName), blocks } : undefined;
}

export type RiftItemSet = NonNullable<ReturnType<typeof riftItemSet>>;
