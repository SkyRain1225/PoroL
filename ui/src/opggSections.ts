import type { MayhemBuildRow, ModeBuild } from './api/tierApi';
import type { Sections } from './BuildSections';

export const winRateHeader = /승률|^win\s*rate$/i;
const pickRateHeader = /픽률|^pick\s*rate$/i;
const placementHeader = /평균\s*(?:등수|순위)|^average\s+placement$/i;
const gamesHeader = /^(?:(?:게임|경기)\s*수|games|matches)$/i;
export const statHeader = /[률율]|평균|^\s*(?:(?:게임|경기)\s*수|win\s*rate|pick\s*rate|games|matches|average\s+placement)\s*$/i;

export type BuildTable = ModeBuild['tables'][number];
export type BuildCell = BuildTable['rows'][number][number];

export function readStat(cell: BuildCell | undefined) {
  const value = cell?.text[0]?.match(/^\s*(\d+(?:,\d{3})*(?:\.\d+)?)(?=\s|%|등|게임|경기|$)/)?.[1];
  return value === undefined ? null : Number(value.replaceAll(',', ''));
}

export type BuildStat = { text: string; order: number; value?: string; winRate?: number };

function readBuildStats(header: string, cell: BuildCell): BuildStat[] | null {
  if (cell.images.length || cell.skill_priority?.length || cell.skill_order?.length) return null;
  const text = cell.text.join(' ').trim();
  if (!text) return [];

  const value = readStat(cell);
  if (value === null || !Number.isFinite(value)) return null;
  const format = text.match(/^(\d[\d,]*(?:\.\d+)?)\s*(%|등|게임|경기|games|matches)?(?:\s*\(?\s*(\d[\d,]*)\s*(?:게임|경기|games|matches)\s*\)?)?$/i);
  const number = format?.[1];
  if (!format || !number) return null;
  const [, , unit = '', games] = format;
  const rate = `${number}%`;
  let stat: BuildStat;
  if (winRateHeader.test(header) && (!unit || unit === '%')) {
    stat = { text: rate, order: 0, value: rate, winRate: value / 100 };
  } else if (pickRateHeader.test(header) && (!unit || unit === '%')) {
    stat = { text: `픽률 ${rate}`, order: 1, value: rate };
  } else if (placementHeader.test(header) && (!unit || unit === '등')) {
    stat = { text: `평균 ${number}등`, order: 2 };
  } else if (gamesHeader.test(header) && /^\d[\d,]*$/.test(number) && (!unit || /^(?:게임|경기|games|matches)$/i.test(unit))) {
    stat = { text: `${number} 게임`, order: 4, value: number };
  } else if (!unit || unit === '%') {
    stat = { text: `${header} ${number}${unit}`, order: 3 };
  } else {
    return null;
  }
  return games ? [stat, { text: `${games} 게임`, order: 4, value: games }] : [stat];
}

export function readBuildRows(table: BuildTable, isSkillBuild: boolean, requireStats = true) {
  const columns = table.headers.map(header => ({ header: header.trim(), isStat: statHeader.test(header) }));
  const contentColumns = columns.filter(column => !column.isStat);
  if (contentColumns.length !== 1 || (requireStats && !isSkillBuild && columns.length === 1) || !table.rows.length) return null;
  const contentColumn = columns.findIndex(column => !column.isStat);

  const rows: { content: BuildCell; stats: BuildStat[] }[] = [];
  for (const row of table.rows) {
    const content = row[contentColumn];
    if (!content || row.length !== table.headers.length) return null;
    const hasSkills = Boolean(content.skill_priority?.length || content.skill_order?.length);
    if (isSkillBuild ? !hasSkills : hasSkills || !content.images.length) return null;

    const stats: BuildStat[] = [];
    for (const [index, { header, isStat }] of columns.entries()) {
      if (!isStat) continue;
      const cell = row[index];
      if (!cell) return null;
      const values = readBuildStats(header, cell);
      if (values === null) return null;
      stats.push(...values);
    }
    if (requireStats && !stats.length && columns.length > 1) return null;
    rows.push({ content, stats: stats.sort((left, right) => left.order - right.order) });
  }
  return rows;
}

export function opggItemIcons(table: BuildTable | undefined, limit: number): BuildCell['images'] {
  if (!table) return [];

  const pickColumn = table.headers.findIndex(header => pickRateHeader.test(header.trim()));
  const ranked = new Map<string, { asset: BuildCell['images'][number]; picks: number }>();
  for (const row of table.rows) {
    const picks = readStat(row[pickColumn]) ?? 0;
    // Each item gets the combination's pick rate once. Missing rates keep source order on ties.
    const assets = new Map(row.flatMap(cell => cell.images)
      .map(asset => [asset.image_url.replace(/[?#].*$/, ''), asset]));
    for (const [url, asset] of assets) {
      const item = ranked.get(url);
      if (item) item.picks += picks;
      else ranked.set(url, { asset, picks });
    }
  }

  return [...ranked.values()].sort((a, b) => b.picks - a.picks).slice(0, limit).map(({ asset }) => asset);
}

function itemRows(tables: readonly BuildTable[], title: string): MayhemBuildRow[] {
  return tables.filter(table => table.title === title).flatMap(({ headers, rows }) => rows.flatMap(row => {
    const assets = row.flatMap(cell => cell.images);
    if (!assets.length) return [];

    // Older tables may have icon-only rows or omit an individual statistic.
    const stats = row.length === headers.length ? headers.flatMap((header, index) => {
      const cell = row[index];
      return cell && statHeader.test(header) ? readBuildStats(header.trim(), cell) ?? [] : [];
    }) : [];
    const pickRate = stats.find(stat => stat.order === 1)?.value;
    const games = stats.find(stat => stat.order === 4)?.value;
    return [{
      assets,
      winRate: stats.find(stat => stat.winRate !== undefined)?.winRate,
      pickRate: pickRate === undefined ? undefined : Number(pickRate.replace(/[,%]/g, '')) / 100,
      games: games === undefined ? undefined : Number(games.replaceAll(',', '')),
    }];
  }));
}

export function opggSections(tables: readonly BuildTable[]): Sections {
  const core = tables.find(table => table.title === '핵심 빌드');
  const skills = tables.filter(table => table.title === '스킬 빌드')
    .flatMap(table => table.rows)
    .find(row => row.some(cell => cell.skill_priority?.length || cell.skill_order?.length));
  return {
    spells: itemRows(tables, '소환사 주문'),
    starterItems: itemRows(tables, '시작 아이템'),
    boots: itemRows(tables, '신발'),
    coreItems: itemRows(tables, '핵심 빌드'),
    lastItems: opggItemIcons(core, 9).map(asset => ({ assets: [asset] })),
    core4Items: [],
    core5Items: [],
    skillPriority: skills?.flatMap(cell => cell.skill_priority ?? []) ?? [],
    skillOrder: skills?.flatMap(cell => cell.skill_order ?? []) ?? [],
  };
}
