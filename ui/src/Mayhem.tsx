import { memo, useCallback, useEffect, useMemo, useState } from 'react';
import type { ComponentProps, CSSProperties, ReactNode, RefObject } from 'react';
import { patchLabel } from './patchLabel';
import tagIcon from './assets/marks/tag.svg';
import {
  ArenaAugmentInfo, ArenaTierBadge, AugmentEmpty, AugmentTierBadge, AugmentTooltip, ListKindSelect, SearchBox, TierSortHeader,
  nameMatches, searchableName, useAugmentFilter,
} from './Arena';
import type { MayhemAugment as Augment, MayhemChampionRow, MayhemList, TierApi } from './api/tierApi';
import { tierCacheKey, useCachedTierQuery } from './api/tierCache';
import { portraitUrl, recoverPortrait, revealPortrait, showCachedPortrait } from './portrait';
import { FORCE_SKELETON, TierSkeleton } from './Skeleton';

type SortDirection = 'ascending' | 'descending';
type OpenChampion = (champion: MayhemChampionRow, button: HTMLButtonElement) => void;

const rarity = { silver: 0, gold: 1, prismatic: 2 } as const;

function mergePatchVersions(previous: string[], current: string[]) {
  return [...new Set([...previous, ...current])].sort((a, b) => b.localeCompare(a, undefined, { numeric: true }));
}

export function mayhemAugmentRarity(value: Augment['rarity']) {
  return rarity[value];
}

export function MayhemAugment({ augment, showRarity = true, ...props }: {
  augment: Augment;
} & Omit<ComponentProps<typeof ArenaAugmentInfo>, 'augment'>) {
  return <ArenaAugmentInfo tier={augment.tier} {...props} showRarity={showRarity} augment={{
    ...augment,
    rarity: mayhemAugmentRarity(augment.rarity),
  }} />;
}

const MayhemAugmentRow = memo(function MayhemAugmentRow({ row, rank, tierStart, championsById, championPatch, onOpen }: {
  row: Augment;
  rank: number;
  tierStart: boolean;
  championsById: ReadonlyMap<number, MayhemChampionRow>;
  championPatch?: string;
  onOpen: OpenChampion;
}) {
  return (
    <tr data-tier={row.tier} className={tierStart ? 'tier-start' : undefined}>
      <td className="wide-column rank rank-solo">{rank}</td>
      <th scope="row" className="champion">
        <MayhemAugment augment={row} rank={rank} badge={<AugmentTierBadge tier={row.tier} overlay />} />
      </th>
      <td className="rate mayhem-matches">
        {row.topChampions.length ? <ul className="build-icons mayhem-portraits">
          {row.topChampions.map(({ id, name }) => {
            const champion = championsById.get(id);
            return <li key={id}>
              <AugmentTooltip anchorClassName="tooltip-icon-anchor portrait-wrap counter-portrait"
                text={<strong className="counter-tooltip-heading">{name}</strong>}
                button={champion && championPatch !== undefined ? {
                  championId: id,
                  onClick: button => onOpen({ ...champion, patch: championPatch }, button),
                } : undefined}>
                <img className="champion-portrait tier-fade" src={portraitUrl(id)} alt={name}
                  ref={showCachedPortrait} onLoad={revealPortrait}
                  width={36} height={36} loading="lazy" decoding="async" onError={recoverPortrait} />
                {champion && <ArenaTierBadge tier={champion.tier} />}
              </AugmentTooltip>
            </li>;
          })}
        </ul> : '—'}
      </td>
    </tr>
  );
});

export function Mayhem({ api, modeTabs, panelRef, onOpen, onAugmentsChange }: {
  api: TierApi;
  modeTabs?: ReactNode;
  onAugmentsChange?: (augments: boolean) => void;
  panelRef: RefObject<HTMLElement>;
  onOpen: OpenChampion;
}) {
  const [tab, setTab] = useState<'champion' | 'augment'>('champion');
  const [patch, setPatch] = useState<string>();
  const [confirmedPatches, setConfirmedPatches] = useState<{ api: TierApi; patch: string; versions: string[] }>();
  const [rankDirection, setRankDirection] = useState<Record<typeof tab, SortDirection>>({
    champion: 'ascending', augment: 'ascending',
  });
  const augmentFilter = useAugmentFilter(panelRef);
  const [championQuery, setChampionQuery] = useState('');
  const championNeedle = searchableName(championQuery);
  const isChampion = tab === 'champion';
  useEffect(() => onAugmentsChange?.(!isChampion), [isChampion, onAugmentsChange]);
  const label = isChampion ? '챔피언' : '증강';
  const load = useCallback((): Promise<MayhemList<MayhemChampionRow | Augment>> => (
    tab === 'champion' ? api.mayhemChampions(patch) : api.mayhemAugments(patch)
  ), [api, tab, patch]);
  const { data, loading, failed, retry } = useCachedTierQuery(tierCacheKey(api, 'opgg', 'mayhem', tab, patch), load);
  const loadChampions = useCallback(() => api.mayhemChampions(patch), [api, patch]);
  const { data: championList } = useCachedTierQuery(
    tierCacheKey(api, 'opgg', 'mayhem', 'champion', patch), loadChampions, tab === 'augment',
  );
  const championsById = useMemo(() => new Map(championList?.entries.map(row => [row.championId, row])), [championList]);
  useEffect(() => {
    if (!data) return;
    setConfirmedPatches(previous => ({
      api,
      patch: data.patch,
      versions: mergePatchVersions(previous?.api === api ? previous.versions : [], data.versions ?? [data.patch]),
    }));
  }, [api, data]);
  const confirmed = confirmedPatches?.api === api ? confirmedPatches : undefined;
  const versions = data
    ? mergePatchVersions(confirmed?.versions ?? [], data.versions ?? [data.patch])
    : confirmed?.versions ?? [];
  const entries = data?.entries;
  const direction = rankDirection[tab];
  const { matches } = augmentFilter;
  const rows = useMemo(() => {
    const ranked = entries?.map((row, index) => ({ row, rank: 'championId' in row ? row.rank : index + 1 })) ?? [];
    const filtered = isChampion
      ? ranked.filter(({ row }) => 'championId' in row && nameMatches(searchableName(row.name), championNeedle))
      : ranked.filter(({ row }) => 'augmentId' in row && matches({
        augmentId: row.augmentId, name: row.name, rarity: mayhemAugmentRarity(row.rarity),
      }));
    if (direction === 'descending') filtered.reverse();
    return filtered;
  }, [entries, isChampion, championNeedle, matches, direction]);
  // 검색·필터에 걸리는 항목이 없어도 머리줄은 남긴다
  const noMatch = !rows.length && (isChampion ? !!championNeedle : augmentFilter.active);

  function selectTab(next: typeof tab) {
    if (next === tab) return;
    augmentFilter.resetScroll();
    setTab(next);
  }

  function changeRankSort() {
    setRankDirection(previous => ({
      ...previous, [tab]: previous[tab] === 'ascending' ? 'descending' : 'ascending',
    }));
  }

  return (
    <>
      <div className="tier-toolbar">
        {modeTabs}
        <ListKindSelect label="아수라장 티어표 선택" augments={!isChampion}
          onChange={augments => selectTab(augments ? 'augment' : 'champion')} />
        {versions.length > 0 && <div className="tier-filters">
            <span className="select-box has-icon"><img className="select-icon" src={tagIcon} alt="" width={18} height={18} />
            <select aria-label="패치" value={patch ?? data?.patch ?? confirmed?.patch} onChange={event => {
              augmentFilter.resetScroll();
              setPatch(event.target.value);
            }}>
              {versions.map(version => (
                <option key={version} value={version} className="has-icon"
                  style={{ '--option-icon': `url("${tagIcon}")` } as CSSProperties}>{patchLabel(version)}</option>
              ))}
            </select></span>
        </div>}
        <div className="tier-filters aram-mode-tabs">
          {!isChampion && augmentFilter.rarityControls}
          {isChampion ? <SearchBox label="챔피언 검색" value={championQuery}
            onChange={value => { setChampionQuery(value); augmentFilter.resetScroll(); }} /> : augmentFilter.search}
        </div>
      </div>
      {loading && !data && <p className="build-sr-only" role="status">티어표를 불러오는 중입니다…</p>}
      <section className="tier-panel arena-panel" ref={panelRef} data-read-only={!isChampion || undefined}
        aria-label={'아수라장 ' + label + ' 티어표 결과'} aria-busy={loading || undefined}
        tabIndex={rows.length ? 0 : undefined}>
        {(FORCE_SKELETON || (loading && !data)) && <TierSkeleton augment={!isChampion} columns={[
          'wide-column rank rank-solo', 'champion-head', ...(isChampion ? [] : ['rate mayhem-matches']),
        ]} labels={['#', label, ...(isChampion ? [] : ['잘 맞는 챔피언'])]} />}
        {failed && <div className="status">
          <p role="alert">티어표를 불러오지 못했습니다.</p>
          <button className="retry-button" type="button" onClick={retry}>다시 시도</button>
        </div>}
        {!FORCE_SKELETON && data && (rows.length || noMatch ? (
          <table key={tab} className={isChampion ? 'tier-results-table' : 'tier-results-table augment-tier-table'}
            aria-label={'아수라장 ' + label + ' 티어표'}>
            <thead>
              <tr>
                <TierSortHeader label="#" className="wide-column rank rank-solo" direction={direction} onSort={changeRankSort} />
                <TierSortHeader label={label} className="champion-head" onSort={changeRankSort} />
                {!isChampion && <th scope="col" className="rate mayhem-matches">잘 맞는 챔피언</th>}
              </tr>
            </thead>
            <tbody>
              {rows.map(({ row, rank }, index) => {
                const tierStart = index > 0 && rows[index - 1]?.row.tier !== row.tier;
                if ('augmentId' in row) return (
                  <MayhemAugmentRow key={row.augmentId} row={row} rank={rank} tierStart={tierStart}
                    championsById={championsById} championPatch={championList?.patch} onOpen={onOpen} />
                );
                return (
                  <tr key={row.championId} data-tier={row.tier} className={tierStart ? 'tier-start' : undefined}
                    onClick={event => {
                      const button = event.currentTarget.querySelector('button');
                      if (button) onOpen({ ...row, patch: data.patch }, button);
                    }}>
                    <td className="wide-column rank rank-solo">{rank}</td>
                    <th scope="row" className="champion">
                      <button type="button" className="champion-info">
                        <span className="portrait-wrap">
                          {row.imageUrl && <img className="champion-portrait tier-fade" src={row.imageUrl} alt=""
                            ref={showCachedPortrait} onLoad={revealPortrait}
                            width={40} height={40} loading={index < 12 ? 'eager' : 'lazy'} decoding="async" />}
                          <ArenaTierBadge tier={row.tier} />
                        </span>
                        <span>{row.name}
                          <span className="compact-row-label">, {rank}위</span>
                        </span>
                      </button>
                    </th>
                  </tr>
                );
              })}
            </tbody>
          </table>
        ) : <p className="status" role="status">아수라장 통계가 아직 없습니다.</p>)}
        {data && noMatch && <AugmentEmpty className="search-empty" message={isChampion ? '검색 결과가 없습니다.' : undefined} />}
      </section>
    </>
  );
}
