import { useCallback, useEffect, useMemo, useState, type CSSProperties, type ReactNode } from 'react';
import type { GameData, ModeBuild, ModeChampion, ModeQuery, OpggMode, Skill, TierApi } from './api/tierApi';
import { BuildAsset, catalogSpellIds, useGameData } from './itemTooltip';
import { portraitUrl, recoverPortrait } from './portrait';
import { ArenaAugmentGroups, ArenaTierBadge, AugmentTooltip, TierSortHeader, arenaPercent, arenaPlacement, winRateClassName } from './Arena';
import { invalidateTierData, tierCacheKey, useCachedTierQuery } from './api/tierCache';
import { SkillOrderGrid, SkillOrderLine } from './SkillOrderGrid';
import { Chevron, RuneSelector } from './ChampionBuild';
import { ChampionDetailScreen, Section } from './ChampionDetailScreen';
import { DetailBuildSkeleton, DetailSkeletonBox } from './Skeleton';
import { BuildSections, displayedSkillOrder, RiftHeaderBuild } from './BuildSections';
import { modeItemSet, useItemSetApplication, type ItemSetApplication } from './itemSet';
import { SpellApplication, type SpellApplyOptions } from './spellApply';
import { opggItemIcons, opggSections, readBuildRows, readStat, statHeader, winRateHeader,
  type BuildCell, type BuildStat, type BuildTable } from './opggSections';

const itemBuildTitles = new Set(['소환사 주문', '시작 아이템', '신발', '핵심 빌드']);

function SkillPriority({ skills }: { skills: NonNullable<BuildCell['skill_priority']> }) {
  return <ol className="build-icons build-skill-priority" aria-label="스킬 우선순위">
    {skills.map((skill, index) => <li key={index}>
      {index > 0 && <svg className="build-separator" viewBox="0 0 16 16" width="14" height="14" aria-hidden="true" focusable="false">
        <path d="M6 3.5 10.5 8 6 12.5" />
      </svg>}
      <span className="build-skill-badge">{skill}</span>
    </li>)}
  </ol>;
}

function ModeBuildTable({ table, items }: { table: BuildTable; items?: GameData['items'] }) {
  const [sort, setSort] = useState<{ column: number; direction: 'ascending' | 'descending' }>();
  const columns = table.headers.map(header => ({ header, isStat: statHeader.test(header), isWinRate: winRateHeader.test(header) }));
  const rows = table.rows.map((row, index) => ({ row, index }));
  if (sort) {
    const { column, direction } = sort;
    rows.sort((a, b) => {
      const left = a.row.length === columns.length ? readStat(a.row[column]) : null;
      const right = b.row.length === columns.length ? readStat(b.row[column]) : null;
      if (left === null || right === null) return Number(left === null) - Number(right === null);
      return direction === 'ascending' ? left - right : right - left;
    });
  }

  return <div className="arena-skill-scroll"><table className="opgg-build-table" aria-label={table.title}>
    <thead><tr>{columns.map(({ header, isStat }, column) => {
      if (isStat && table.rows.some(row => row.length === columns.length && readStat(row[column]) !== null)) {
        return <TierSortHeader key={column} className="rate" label={header}
          direction={sort?.column === column ? sort.direction : undefined}
          onSort={() => setSort(previous => ({ column,
            direction: previous?.column === column && previous.direction === 'descending' ? 'ascending' : 'descending',
          }))} />;
      }
      return <th scope="col" key={column} className={isStat ? 'rate' : 'champion-head'}>{header}</th>;
    })}</tr></thead>
    <tbody>{rows.map(({ row, index }) => <tr key={index}>{row.map((cell, column) => {
      const info = row.length === columns.length ? columns[column] : undefined;
      const rate = info?.isWinRate ? readStat(cell) : null;
      return <td key={column}
        className={rate !== null ? winRateClassName(rate / 100) : info?.isStat ? 'rate' : undefined}
        colSpan={row.length === 1 && columns.length > 1 ? columns.length : undefined}>
        {!!cell.skill_priority?.length && <SkillPriority skills={cell.skill_priority} />}
        {!!cell.skill_order?.length && <SkillOrderGrid order={cell.skill_order} />}
        {!cell.skill_priority?.length && !cell.skill_order?.length && <>
          {cell.images.map((img, index) => <BuildAsset key={index} asset={img} items={items} compact />)}
          {cell.text[0]}
          {cell.text.length > 1 && <span className="build-muted"> {cell.text.slice(1).join(' ')}</span>}
        </>}
      </td>;
    })}</tr>)}</tbody>
  </table></div>;
}

function BuildStats({ stats }: { stats: BuildStat[] }) {
  if (!stats.length) return null;
  return <div className="mayhem-build-stats build-muted arena-build-stats">
    {stats.map(({ text, winRate }, index) => <span key={index}>
      {winRate === undefined ? text : <>승률 <span className={winRateClassName(winRate)}>{text}</span></>}
    </span>)}
  </div>;
}

function ModeBuildSection({ table, items, skillClassName = 'build-section', hideSkillStats = false }: {
  table: BuildTable; items?: GameData['items']; skillClassName?: string; hideSkillStats?: boolean;
}) {
  const isSkillBuild = table.title === '스킬 빌드';
  const rows = isSkillBuild || itemBuildTitles.has(table.title) ? readBuildRows(table, isSkillBuild) : null;
  if (!rows) return <Section title={table.title}><ModeBuildTable table={table} items={items} /></Section>;

  if (isSkillBuild) return <section className={skillClassName}>
    {rows.slice(0, 1).map(({ content, stats }, index) => <div className="arena-skill-build" key={index}>
      <div className="build-skill-head">
        {index === 0 && <h2>{table.title}</h2>}
        {!!content.skill_priority?.length && <SkillPriority skills={content.skill_priority} />}
        {!!content.skill_order?.length && <SkillOrderLine order={content.skill_order} />}
      </div>
      {!hideSkillStats && <BuildStats stats={stats} />}
    </div>)}
  </section>;

  const lead = table.title === '소환사 주문' || table.title === '시작 아이템';
  return <Section title={table.title}>
    <div className="mayhem-item-builds">
      {(table.title === '핵심 빌드' ? rows.slice(0, 6) : lead ? rows.slice(0, 1) : rows).map(({ content, stats }, index) => <div className="mayhem-item-build" key={index}
        role="group" aria-label={`${table.title} ${index + 1}`}>
        <ol className="build-icons">
          {content.images.map((image, position) => <li key={position}>
            {position > 0 && <span className="build-muted" aria-hidden="true">›</span>}
            <BuildAsset asset={image} items={items} />
          </li>)}
        </ol>
        {table.title !== '신발' && !lead && <>
          {!!content.text.length && <div className="build-muted arena-build-stats">{content.text.join(' ')}</div>}
          <BuildStats stats={stats} />
        </>}
      </div>)}
    </div>
  </Section>;
}

const arenaStatColumns = [
  { order: 0, label: '승률' },
  { order: 1, label: '픽률' },
  { order: 4, label: '게임' },
];

function ArenaItemSection({ table, rows, catalog }: {
  table: BuildTable; rows: ReturnType<typeof readBuildRows>; catalog?: GameData;
}) {
  const core = table.title === '핵심 빌드';
  const spells = table.title === '소환사 주문';
  const items = spells ? undefined : catalog?.items;
  return <section className={`build-section ${core ? 'mayhem-item-section' : 'mayhem-lead-section'}`}>
    <div className={core ? 'mayhem-item-head rift-build-card-head' : 'mayhem-lead-head'}>
      <h2>{core ? '추천 아이템 빌드' : table.title}</h2>
      {rows && <div className={`build-muted ${core ? 'mayhem-stat-head' : 'mayhem-lead-stats'}`} aria-hidden="true">
        {arenaStatColumns.map(({ order, label }, index) =>
          rows.some(row => row.stats.some(stat => stat.order === order && stat.value !== undefined)) &&
          <span key={order} style={{ gridColumn: index + 1 }}>{label}</span>)}
      </div>}
    </div>
    {rows ? <div className={core ? 'mayhem-item-builds' : 'mayhem-build-groups'}>
      {rows.map(({ content, stats }, index) => {
        const List = core ? 'ol' : 'ul';
        return <div className={core ? 'mayhem-item-build' : 'mayhem-build-group'} key={index}
          role="group" aria-label={`${table.title} ${index + 1}`}>
          <List className="build-icons">
            {content.images.map((asset, position) => <li key={position}>
              {core && position > 0 && <Chevron />}
              <BuildAsset asset={asset} items={items} spells={spells ? catalog?.spells : undefined} />
            </li>)}
          </List>
          <div className="mayhem-build-stats mayhem-value-stats build-muted">
            {arenaStatColumns.map(({ order, label }, column) => {
              const stat = stats.find(entry => entry.order === order && entry.value !== undefined);
              return stat && <span key={order} style={{ gridColumn: column + 1 }}>
                <span className="build-sr-only">{label} </span>
                <span className={stat.winRate !== undefined ? winRateClassName(stat.winRate) : order === 1 ? 'mayhem-pick-rate' : undefined}>
                  {stat.value}
                </span>
              </span>;
            })}
          </div>
        </div>;
      })}
    </div> : <ModeBuildTable table={table} items={items} />}
  </section>;
}

function ArenaItemIcons({ label, assets, items }: {
  label: string; assets: BuildCell['images']; items?: GameData['items'];
}) {
  return <Section title={label}>
    {assets.length ? <ul className="build-icons" aria-label={label}>
      {assets.map(asset => <li key={asset.image_url}><BuildAsset asset={asset} items={items} /></li>)}
    </ul> : <p className="build-muted">{label} 데이터가 없습니다.</p>}
  </Section>;
}

function ArenaPrismSection({ table, items }: { table: BuildTable; items?: GameData['items'] }) {
  const column = (name: string) => table.headers.findIndex(header => header.trim() === name);
  const [place, pick] = [column('평균 순위'), column('픽률')];
  const rows = table.rows.flatMap(row => {
    const asset = row[0]?.images[0];
    if (!asset) return [];
    const cell = (index: number) => (index >= 0 ? row[index]?.text : undefined) ?? [];
    return [{ asset, name: row[0]?.text[0] ?? asset.name, place: cell(place)[0] ?? '-', pick: cell(pick)[0] }];
  });
  return <section className="build-section rift-core-pick arena-prism-section">
    <div className="rift-build-card-head">
      <h2>프리즘</h2>
      {rows.length > 0 && <div className="mayhem-stat-head build-muted" aria-hidden="true"><span>픽률</span></div>}
    </div>
    {rows.length ? <ul className="rift-core-pick-list" role="list">
      {rows.map((row, index) => <li key={index} className="rift-core-pick-row">
        <BuildAsset asset={row.asset} items={items} />
        <span className="arena-prism-name build-sr-only">{row.name}</span>
        <div className="rift-core-pick-stats">
          <span><span className="build-sr-only">픽률 </span>{row.pick ?? '—'}</span>
        </div>
      </li>)}
    </ul> : <p className="build-muted">프리즘 아이템 데이터가 없습니다.</p>}
  </section>;
}

function ArenaBuildLayout({ tables, catalog }: { tables: BuildTable[]; catalog?: GameData }) {
  const core = tables.find(table => table.title === '핵심 빌드');
  const coreTable = core && { ...core, rows: core.rows.slice(0, 6) };
  const coreRows = coreTable ? readBuildRows(coreTable, false, false) : null;
  const skill = tables.find(table => table.title === '스킬 빌드');
  const prism = tables.find(table => table.title === '프리즘 아이템');
  const extraTables = tables.filter(table => table !== skill && table !== prism && !itemBuildTitles.has(table.title));
  const hasLongBuild = coreRows?.some(row => row.content.images.length >= 4);

  return <>
    {(coreTable || prism) && <div className={`mayhem-build-top single rift-build-top${hasLongBuild ? ' has-long-build' : ''}`}>
      {coreTable && <ArenaItemSection table={coreTable} rows={coreRows} catalog={catalog} />}
      {prism && <ArenaPrismSection table={prism} items={catalog?.items} />}
    </div>}
    {extraTables.map((table, index) => <ModeBuildSection key={JSON.stringify([table.title, table.headers, index])}
      table={table} items={catalog?.items} />)}
  </>;
}

function aramRuneBuild(runes: ModeBuild['runes'], catalog: GameData) {
  const findStyle = (ids: number[]) => catalog.runeTrees.find(tree =>
    ids.length > 0 && ids.every(id => tree.slots.some(slot => slot.includes(id))))?.id;

  const runePages = runes.flatMap(rune => {
    const primaryStyle = findStyle(rune.primary_rune_ids);
    const subStyle = findStyle(rune.secondary_rune_ids);
    if (primaryStyle == null || subStyle == null) return [];
    return [{
      primaryStyle, subStyle,
      primary: rune.primary_rune_ids,
      secondary: rune.secondary_rune_ids,
      shards: rune.stat_mod_ids.length === 3 ? rune.stat_mod_ids : [],
      winRate: rune.win_rate,
      pickRate: rune.pick_rate,
      games: rune.play,
    }];
  });
  // OP.GG에는 파편 조합 표가 따로 없어 룬 페이지의 파편을 조합별로 합산한다(게임 수 가중 평균).
  const combos = new Map<string, { shards: number[]; games: number; wins: number; pick: number }>();
  for (const page of runePages) {
    if (page.shards.length !== 3) continue;
    const key = page.shards.join('-');
    const combo = combos.get(key) ?? { shards: page.shards, games: 0, wins: 0, pick: 0 };
    combo.games += page.games;
    combo.wins += page.winRate * page.games;
    combo.pick += page.pickRate;
    combos.set(key, combo);
  }
  const totalGames = [...combos.values()].reduce((sum, c) => sum + c.games, 0);
  const shardOptions = [...combos.values()].sort((a, b) => b.games - a.games).slice(0, 4)
    .map(c => ({ shards: c.shards, games: c.games, pickRate: totalGames ? c.games / totalGames : 0, winRate: c.games ? c.wins / c.games : 0 }));
  return { runes: runePages, runePages, shardOptions };
}

export function ArenaChampion({ api, mode, selection, query, gameData, filters, onBack, onHome, onOpenChampion, champions, spellApply, itemApply, runeApply, onSkillOrder }: {
  api: TierApi; mode: OpggMode; selection: ModeChampion; query: ModeQuery;
  gameData?: GameData; filters: ReactNode; onBack: () => void; onHome?: () => void;
  onOpenChampion?: (champion: ModeChampion) => void;
  champions?: ModeChampion[];
  spellApply?: SpellApplyOptions;
  itemApply?: ItemSetApplication;
  runeApply?: boolean;
  onSkillOrder?: (order: Skill[]) => void;
}) {
  const catalog = useGameData(api, gameData).result?.data;
  const load = useCallback(() => api.modeBuild(mode, selection.key, query), [api, mode, selection.key, query]);
  const key = tierCacheKey(api, 'opgg', mode, 'build', selection.key,
    query.region, query.tier, query.patch);
  const result = useCachedTierQuery(key, load, !!query.patch);
  const [partial, setPartial] = useState<{ key: string; data: ModeBuild }>();
  const data = result.data ?? (partial?.key === key ? partial.data : undefined);
  const champ = data?.champion;
  const aramRunes = mode === 'aram' && catalog && !!data?.runes.length &&
    <RuneSelector key={key} build={aramRuneBuild(data.runes, catalog)} data={catalog} championId={selection.id}
      pageName={runeApply && data.champion.id === selection.id ? `PoroL ${data.champion.name}` : undefined} />;
  const runes = mode === 'arena' && !!data?.runes.length && <Section title="룬"><ul className="build-icons">{data.runes.map((r, index) =>
    <li key={index}><div className="champion-info">{[...r.primary_rune_ids, ...r.secondary_rune_ids, ...r.stat_mod_ids].map((id, i) => {
      const rune = catalog?.runes[id];
      return rune ? <AugmentTooltip key={i} anchorClassName="tooltip-icon-anchor" text={<>
        <strong className="counter-tooltip-heading">{rune.name}</strong>
        {rune.description && <span className="tooltip-body">{rune.description}</span>}
      </>}><img width={28} height={28} src={rune.icon} alt={rune.name} /></AugmentTooltip>
        : <span key={i}>#{id} </span>;
    })}</div><small>{r.play}게임 · 승률 {arenaPercent.format(r.win_rate)}</small></li>)}</ul></Section>;
  const teammates = !!data?.teammates.length && <Section title="잘 맞는 팀원"><ul className="build-icons arena-assets">
    {data.teammates.map(t => <li key={t.champion_name} className="champion-info">
      {t.champion_image_url && <img src={t.champion_image_url} width={40} height={40} alt="" />}
      <span>{t.champion_name}<small className="arena-muted">평균 {arenaPlacement.format(t.avg_place)}등</small></span>
    </li>)}
  </ul></Section>;
  const headerTeammateKeys = new Set<string>();
  const headerTeammates = mode === 'arena' && !!data?.teammates.length && <section className="arena-header-mates" aria-label="잘 맞는 팀원">
    <h2>잘 맞는 팀원</h2>
    <ul>{data.teammates.flatMap(teammate => {
      const id = teammate.champion_id ?? 0;
      const key = id > 0 ? String(id) : JSON.stringify([teammate.champion_name, teammate.champion_image_url]);
      if (headerTeammateKeys.has(key)) return [];
      headerTeammateKeys.add(key);
      return [{ teammate, id, key }];
    }).slice(0, 5).map(({ teammate: t, id, key }) => {
      const champKey = t.champion_key;
      const row = id > 0 ? champions?.find(c => c.id === id) : undefined;
      const face = <>
        {id > 0 ? <img className="champion-portrait" src={portraitUrl(id)} width={36} height={36} alt={t.champion_name} decoding="async"
          onError={recoverPortrait} />
          : <img className="champion-portrait" src={t.champion_image_url} width={36} height={36} alt={t.champion_name} />}
        {row?.tier != null && <ArenaTierBadge tier={row.tier} />}
      </>;
      const text = <span className="mate-tip">
        <span className="mate-tip-name">
          <strong>{t.champion_name}</strong>
          {!!t.play && <small>픽률 {arenaPercent.format(t.pick_rate ?? 0)} · {t.play.toLocaleString('ko-KR')} 게임</small>}
        </span>
        <span className="mate-tip-stat"><small>평균 순위</small><strong className="is-place">{arenaPlacement.format(t.avg_place)}</strong></span>
        {!!t.play && t.first_place_rate != null && <span className="mate-tip-stat"><small>1등 확률</small><strong>{arenaPercent.format(t.first_place_rate)}</strong></span>}
      </span>;
      return <li key={key}>
        {id > 0 && champKey && onOpenChampion ? <span className="tooltip-icon-anchor">
          <AugmentTooltip anchorClassName="portrait-wrap counter-portrait arena-mate-button" text={text} button={{
            ariaLabel: t.champion_name,
            onClick: () => onOpenChampion(row ?? {
              id, key: champKey, name: t.champion_name, image_url: t.champion_image_url,
              tier: null, rank: null, win_rate: null, pick_rate: null,
            }),
          }}>{face}</AugmentTooltip>
        </span> : <AugmentTooltip anchorClassName="tooltip-icon-anchor" text={text}>
          <span className="portrait-wrap counter-portrait">{face}</span>
        </AugmentTooltip>}
      </li>;
    })}</ul>
  </section>;
  const tableSections = useMemo(() => data && opggSections(data.tables), [data]);
  const skillOrder = champ?.id === selection.id && tableSections ? displayedSkillOrder(tableSections) : undefined;
  useEffect(() => {
    if (skillOrder) onSkillOrder?.(skillOrder);
  }, [skillOrder, onSkillOrder]);
  const sections = mode === 'aram' && data?.tables.length ? tableSections : undefined;
  const itemSet = useMemo(() => {
    if (!itemApply || !data || data.champion.id !== selection.id || !tableSections) return;
    const prism = data.tables.find(table => table.title === '프리즘 아이템');
    return modeItemSet(tableSections, data.champion.name, mode !== 'arena', opggItemIcons(prism, 9));
  }, [itemApply, data, selection.id, tableSections, mode]);
  useItemSetApplication(selection.id, itemSet, itemApply);
  const hasSidebar = !!aramRunes || !!teammates;
  const showSkeleton = result.loading && !data;
  const buildContent = data && <>
      {!!data.failed_tables.length && <Section title="빌드 데이터 오류">
        <p role="alert">{data.failed_tables.join(', ')} 구역을 읽지 못했습니다.</p>
        <button className="retry-button" type="button" disabled={result.loading} onClick={() => {
          setPartial({ key, data });
          invalidateTierData(key);
          result.retry();
        }}>다시 시도</button>
      </Section>}
      {mode === 'arena' ? <>
        <ArenaBuildLayout key={key} tables={data.tables} catalog={catalog} />
        {runes}
      </> : sections && <>
        <RiftHeaderBuild data={sections} gameData={catalog} />
        <div className="rift-build-box">
          <BuildSections data={sections} gameData={catalog} leads={false} hideEmptyCorePicks showEmpty />
        </div>
      </>}
  </>;
  return <ChampionDetailScreen championId={selection.id} name={selection.name} headingId="opgg-champion-heading"
    layout="rift"
    modeLabel={mode === 'arena' ? '아레나' : '칼바람 나락'} tier={champ?.tier ?? selection.tier ?? undefined}
    loading={result.loading} failed={result.failed && !data} retry={result.retry} empty={false} onBack={onBack} onHome={onHome}
    headerExtra={headerTeammates || (showSkeleton && mode === 'arena' ? (
      <DetailSkeletonBox className="arena-header-mates arena-mates-placeholder" />
    ) : undefined)}
    aside={mode === 'arena' ? <div className="mayhem-augment-column">
      <section className="build-section" aria-label="증강체">
        <ArenaAugmentGroups api={api} query={query} championKey={selection.key} />
      </section>
    </div> : hasSidebar || showSkeleton ? <>
      {showSkeleton ? <>
        <DetailSkeletonBox className="build-section rift-runes-placeholder" step={2} />
        <div className="rift-mode-sidebar">
          <DetailSkeletonBox className="build-section rift-teammates-placeholder" step={3} />
        </div>
      </> : <>
        {aramRunes}
        {teammates && <div className="rift-mode-sidebar">{teammates}</div>}
      </>}
    </> : undefined}>
    {filters}
    {spellApply && mode === 'aram' && champ?.id === selection.id &&
      <SpellApplication championId={selection.id} spellIds={catalogSpellIds(sections?.spells[0]?.assets, catalog?.spells)} options={spellApply} />}
    {mode === 'arena' && buildContent ? <>
      {tableSections && <RiftHeaderBuild data={tableSections} gameData={catalog} hideLeads />}
      <div className="rift-build-box arena-rift-build-box">{buildContent}</div>
    </> : buildContent || (showSkeleton && <DetailBuildSkeleton arena={mode === 'arena'} />)}
  </ChampionDetailScreen>;
}
