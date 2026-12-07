import { useCallback, useRef } from 'react';
import { ArenaTierBadge, AugmentEmpty, AugmentTierBadge, ChampionAugmentState, useAugmentFilter } from './Arena';
import { tierCacheKey, useCachedTierQuery } from './api/tierCache';
import { MayhemAugment, mayhemAugmentRarity } from './Mayhem';
import { useGameData } from './itemTooltip';
import type { MayhemChampionRow, TierApi } from './api/tierApi';
import { ChampionDetailScreen } from './ChampionDetailScreen';
import { BuildSections, RiftHeaderBuild } from './BuildSections';
import { DetailBuildSkeleton, DetailSkeletonBox } from './Skeleton';

const augmentTierLabels = ['OP', 'S', 'A', 'B', 'C', 'D', '기타'];

function AugmentGroups({ api, championKey, patch }: { api: TierApi; championKey: string; patch?: string }) {
  const load = useCallback(() => api.mayhemChampionAugments(championKey, patch), [api, championKey, patch]);
  const query = useCachedTierQuery(tierCacheKey(api, 'opgg', 'mayhem', 'champion-augments', championKey, patch), load);
  const panelRef = useRef<HTMLDivElement>(null);
  const filter = useAugmentFilter(panelRef, { resetAppScroll: false });
  const rows = (query.data ?? [])
    .filter(row => filter.matches({ ...row, rarity: mayhemAugmentRarity(row.rarity) }));
  const otherTier = augmentTierLabels.length - 1;
  const tierOf = (tier: number) => (augmentTierLabels[tier] === undefined ? otherTier : tier);
  // 티어 순서(OP, S, A, …, 기타)로 한 줄 목록에 늘어놓는다. 같은 티어는 원래 순서 유지.
  const ordered = rows
    .map((augment, index) => ({ augment, index, tier: tierOf(augment.tier) }))
    .sort((a, b) => a.tier - b.tier || a.index - b.index);

  return <ChampionAugmentState {...query} empty={!query.data?.length} controls={filter.controls}
    placeholder={<DetailSkeletonBox className="mayhem-augment-panel" step={2} />}>
    {rows.length ? (
      <div className="tier-panel arena-panel mayhem-augment-panel mayhem-augment-groups" ref={panelRef} data-read-only
        role="region" aria-label="챔피언 증강 결과" tabIndex={0}>
        <ul className="mayhem-augment-grid" role="list">
          {ordered.map(({ augment, tier }) => <li key={augment.augmentId}>
            <MayhemAugment augment={augment} showRarity={false}
              badge={tier === 0 ? <ArenaTierBadge tier={0} /> : <AugmentTierBadge tier={tier} overlay />} />
          </li>)}
        </ul>
      </div>
    ) : <AugmentEmpty />}
  </ChampionAugmentState>;
}

export function MayhemChampion({ api, selection, onBack }: {
  api: TierApi;
  selection: MayhemChampionRow;
  onBack: () => void;
}) {
  const gameData = useGameData(api).result?.data;
  const { championId, key, name, tier, patch } = selection;
  const load = useCallback(() => api.mayhemChampionBuild(key, patch), [api, key, patch]);
  const { data, loading, failed, retry } = useCachedTierQuery(tierCacheKey(api, 'opgg', 'mayhem', 'build', key, patch), load);

  return (
    <ChampionDetailScreen
      championId={championId}
      name={data?.champion.name ?? name}
      headingId="mayhem-champion-heading"
      modeLabel="아수라장"
      layout="rift"
      tier={data?.champion.tier ?? tier}
      loading={loading && !data}
      failed={failed}
      empty={data === null}
      retry={retry}
      onBack={onBack}
      aside={
        <div className="mayhem-augment-column">
          <section className="build-section" aria-label="증강체"><AugmentGroups api={api} championKey={key} patch={patch ?? data?.patch} /></section>
        </div>
      }
    >
      {data ? <>
        <RiftHeaderBuild data={data} gameData={gameData} />
        <div className="rift-build-box">
          <BuildSections data={data} gameData={gameData} leads={false} hideEmptyCorePicks />
        </div>
      </> : loading && <DetailBuildSkeleton />}
    </ChampionDetailScreen>
  );
}
