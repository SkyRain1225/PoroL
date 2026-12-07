import { useEffect } from 'react';
import { invoke } from '@tauri-apps/api/core';
import type { MayhemBuildRow, RiftBuild } from './api/tierApi';
import type { Sections } from './BuildSections';
import type { LcuPick } from './useLcuChampSelect';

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

function recommendedTitle({ pickRate, winRate }: Pick<MayhemBuildRow, 'pickRate' | 'winRate'>) {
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

function itemSet(championName: string, blocks: ReturnType<typeof block>[]) {
  const populated = blocks.filter(({ items }) => items.length > 0);
  return populated.length ? { name: titles.set(championName), blocks: populated } : undefined;
}

export function riftItemSet(build: RiftBuild, championName: string) {
  return itemSet(championName, [
    block(titles.starter, build.starterItems[0]?.ids ?? [], true),
    block(titles.boots, build.boots.slice(0, 4)),
    ...build.coreItems.slice(0, 6).map(row => block(recommendedTitle(row), row.ids)),    block(titles.core, build.lastItems.slice(0, 9)),
  ]);
}

type ItemAsset = MayhemBuildRow['assets'][number];

function itemIds(assets: readonly ItemAsset[]) {
  // OP.GG's item path carries the ID, including Arena's mode-specific items.
  return assets.flatMap(({ image_url }) => {
    const id = Number(image_url.split(/[?#]/, 1)[0]?.match(/\/item\/(\d+)\.(?:png|webp)$/i)?.[1]);
    return Number.isInteger(id) && id > 0 && id <= 0xffffffff ? [id] : [];
  });
}

// Riot 정책상 아레나 아이템 승률은 표시하지 않으므로 아레나는 showWinRate=false.
export function modeItemSet(build: Sections, championName: string, showWinRate: boolean, prismItems: ItemAsset[] = []) {
  const rankedIds = (rows: MayhemBuildRow[], limit: number) =>
    [...new Set(itemIds(rows.flatMap(row => row.assets)))].slice(0, limit);
  const starters = build.starterItems.map(row => itemIds(row.assets)).find(ids => ids.length);
  const core = build.coreItems.map(row => ({ ...row, ids: itemIds(row.assets) })).filter(row => row.ids.length).slice(0, 6);
  return itemSet(championName, [
    block(titles.starter, starters ?? [], true),
    block(titles.boots, rankedIds(build.boots, 4)),
    ...core.map(({ ids, pickRate, winRate }) => block(recommendedTitle(
      { pickRate, winRate: showWinRate ? winRate : undefined }), ids, true)),
    block('4코어 추천', rankedIds(build.core4Items ?? [], 5)),
    block('5코어 추천', rankedIds(build.core5Items ?? [], 5)),
    block(titles.core, rankedIds(build.lastItems, 9)),
    block('프리즘 아이템', itemIds(prismItems)),
  ]);
}

type ItemSet = NonNullable<ReturnType<typeof itemSet>>;
export type ItemSetRequest = { championId: number; itemSet: ItemSet };
export type ItemSetApplication = (request: ItemSetRequest) => void;

// 웹뷰를 새로 불러와도 Rust 쪽 최댓값보다 커야 한다.
let itemSetApplySeq = Date.now();
let itemSetCancellation = Promise.resolve();

export function cancelItemSetApply() {
  itemSetCancellation = invoke<void>('cancel_item_set_apply', { seq: ++itemSetApplySeq }).catch(() => {});
}

export function applyItemSetRequest(request: ItemSetRequest, mode: LcuPick['mode']) {
  const seq = ++itemSetApplySeq;
  void itemSetCancellation.then(() => {
    if (seq === itemSetApplySeq) return invoke('apply_item_set', { ...request, mode, seq });
  }).catch(() => {});
}

export function useItemSetApplication(championId: number, set: ItemSet | undefined, apply?: ItemSetApplication) {
  useEffect(() => {
    if (set && apply) apply({ championId, itemSet: set });
  }, [championId, set, apply]);
}
