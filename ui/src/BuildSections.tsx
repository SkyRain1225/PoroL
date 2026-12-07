import { type CSSProperties, type ReactNode } from 'react';
import type { GameData, MayhemBuild, MayhemBuildRow, SkillBuildOption } from './api/tierApi';
import { BuildAsset } from './itemTooltip';
import { SkillOrderLine } from './SkillOrderGrid';
import { Section } from './ChampionDetailScreen';
import { winRateClassName } from './Arena';

export function Chevron() {
  return (
    <svg className="build-separator" viewBox="0 0 16 16" width="14" height="14" aria-hidden="true" focusable="false">
      <path d="M6 3.5 10.5 8 6 12.5" />
    </svg>
  );
}

const buildPercent = new Intl.NumberFormat('ko-KR', {
  style: 'percent', minimumFractionDigits: 2, maximumFractionDigits: 2,
});

// labelled=false: 열 제목이 위에 한 번 있으므로 라벨은 화면에서 숨긴다.
function BuildStats({ winRate, pickRate, games, labelled = true, showEmpty = false, neutral = false }: MayhemBuildRow & { labelled?: boolean; showEmpty?: boolean; neutral?: boolean }) {
  if (!showEmpty && (winRate == null || pickRate == null || games == null)) return null;

  const hidden = labelled ? undefined : 'build-sr-only';
  const percent = buildPercent;

  return <div className={labelled ? 'mayhem-build-stats build-muted' : 'mayhem-build-stats build-muted mayhem-value-stats'}>
    <span><span className={hidden}>승률 </span><span className={neutral || winRate == null ? undefined : winRateClassName(winRate)}>{winRate == null ? "—" : percent.format(winRate)}</span></span>
    <span><span className={hidden}>픽률 </span><span className="mayhem-pick-rate">{pickRate == null ? "—" : percent.format(pickRate)}</span></span>
    <span>{games?.toLocaleString('ko-KR') ?? '—'}<span className={hidden}> 게임</span></span>
  </div>;
}

function AssetGroups({ groups, label, items, spells }: { items?: GameData['items']; spells?: GameData['spells']; groups: MayhemBuildRow[]; label: string }) {
  return <div className="mayhem-build-groups">
    {groups.slice(0, 1).map((row, index) => <div key={index} className="mayhem-build-group" role="group" aria-label={`${label} ${index + 1}`}>
      <ul className="build-icons">
        {row.assets.map((asset, position) => <li key={position}>
          <BuildAsset asset={asset} items={items} spells={spells} />
        </li>)}
      </ul>
    </div>)}
  </div>;
}

function LeadSection({ title, children }: { title: string; children: ReactNode }) {
  return <section className="build-section mayhem-lead-section">
    <div className="mayhem-lead-head">
      <h2>{title}</h2>
    </div>
    {children}
  </section>;
}

export function displayedSkillOrder(data: Pick<Sections, 'skillOrder' | 'skillBuilds'>) {
  return data.skillBuilds?.[0]?.order ?? data.skillOrder;
}

function SkillBuild(data: Pick<Sections, 'skillPriority' | 'skillOrder' | 'skillBuilds'>) {
  // Only the most picked build is shown; skillBuilds is sorted by pick rate.
  const skillPriority = data.skillBuilds?.[0]?.priority ?? data.skillPriority;
  const skillOrder = displayedSkillOrder(data);
  return <section className="build-section mayhem-skill-build">
    <div className="build-skill-head">
      <h2>스킬 빌드</h2>
      {skillPriority.length > 0 && (
        <ol className="build-icons build-skill-priority" aria-label="스킬 우선순위">
          {skillPriority.map((skill, index) => (
            <li key={index}>
              {index > 0 && (
                <svg className="build-separator" viewBox="0 0 16 16" width="14" height="14" aria-hidden="true" focusable="false">
                  <path d="M6 3.5 10.5 8 6 12.5" />
                </svg>
              )}
              <span className="build-skill-badge">{skill}</span>
            </li>
          ))}
        </ol>
      )}
      {skillOrder.length > 0 && <SkillOrderLine order={skillOrder} />}
    </div>
    {!skillPriority.length && !skillOrder.length && <p className="build-muted">스킬 데이터가 없습니다.</p>}
  </section>;
}

export type Sections = Pick<MayhemBuild, 'coreItems' | 'core4Items' | 'core5Items' | 'starterItems' | 'spells' | 'lastItems' | 'boots' | 'skillPriority' | 'skillOrder'>
  & { skillBuilds?: SkillBuildOption[] };

export function BuildLeads({ data, gameData, showEmpty = false, className = 'mayhem-build-leads' }: {
  data: Pick<Sections, 'starterItems' | 'spells'> & { boots?: Sections['boots'] }; gameData?: GameData; showEmpty?: boolean; className?: string;
}) {
  const items = gameData?.items;
  const leadIcons = (rows: MayhemBuildRow[]) => Math.max(2, ...rows.map(row => row.assets.length));
  return <div className={className} style={{ '--lead-icons': leadIcons([...data.starterItems, ...data.spells]) } as CSSProperties}>
      <LeadSection title="소환사 주문">
        {data.spells.length > 0 ? <AssetGroups spells={gameData?.spells} groups={data.spells} label="소환사 주문 조합" />
          : <p className="build-muted">소환사 주문 데이터가 없습니다.</p>}
      </LeadSection>
      {(data.starterItems.length > 0 || showEmpty) && (
        <LeadSection title="시작 아이템">{data.starterItems.length ? <AssetGroups items={items} groups={data.starterItems} label="시작 아이템 조합" /> : <p className="build-muted">시작 아이템 데이터가 없습니다.</p>}</LeadSection>
      )}
      {data.boots && (data.boots.length > 0 || showEmpty) && (
        <LeadSection title="신발">
          {data.boots.length ? <ul className="build-icons" aria-label="신발">
            {data.boots.flatMap(row => row.assets).slice(0, 4).map((item, index) => (
              <li key={index}><BuildAsset asset={item} items={items} /></li>
            ))}
          </ul> : <p className="build-muted">신발 데이터가 없습니다.</p>}
        </LeadSection>
      )}
    </div>;
}

// 협곡 머리글 아래 2줄: [주문 | 스킬 빌드] / [시작 아이템 | 신발 | 코어 아이템]
export function RiftHeaderBuild({ data, gameData, hideLeads = false }: { data: Sections; gameData?: GameData; hideLeads?: boolean }) {
  const items = gameData?.items;
  const flat = (rows: MayhemBuildRow[], label: string, limit = Infinity) => rows.length ? <ul className="build-icons" aria-label={label}>
    {rows.flatMap(row => row.assets).slice(0, limit).map((item, index) => <li key={index}><BuildAsset asset={item} items={items} /></li>)}
  </ul> : <p className="build-muted">{label} 데이터가 없습니다.</p>;
  return <div className={`build-header-leads rift-header-build${hideLeads ? ' rift-header-no-leads' : ''}`}>
    {!hideLeads && <LeadSection title="소환사 주문">
      {data.spells.length > 0 ? <AssetGroups spells={gameData?.spells} groups={data.spells} label="소환사 주문 조합" />
        : <p className="build-muted">소환사 주문 데이터가 없습니다.</p>}
    </LeadSection>}
    <SkillBuild skillPriority={data.skillPriority} skillOrder={data.skillOrder} skillBuilds={data.skillBuilds} />
    {!hideLeads && <LeadSection title="시작 아이템">
      {data.starterItems.length > 0 ? <AssetGroups items={items} groups={data.starterItems} label="시작 아이템 조합" />
        : <p className="build-muted">시작 아이템 데이터가 없습니다.</p>}
    </LeadSection>}
    <LeadSection title="신발">{flat(data.boots, '신발', 4)}</LeadSection>
    <LeadSection title="코어 아이템">{flat(data.lastItems, '코어 아이템', 9)}</LeadSection>
  </div>;
}

function RiftCorePicks({ label, rows = [], items }: {
  label: string; rows?: MayhemBuildRow[]; items?: GameData['items'];
}) {
  const picks = rows.flatMap(({ assets: [item], winRate, pickRate }) => item ? [{ item, winRate, pickRate }] : []).slice(0, 6);
  return <section className="build-section rift-core-pick">
    <div className="rift-build-card-head">
      <h2>{label}</h2>
      {picks.length > 0 && <div className="mayhem-stat-head build-muted" aria-hidden="true"><span>승률</span><span>픽률</span></div>}
    </div>
    {picks.length ? <ul className="rift-core-pick-list">
      {picks.map(({ item, winRate, pickRate }) => (
        <li key={item.image_url || item.name} className="rift-core-pick-row">
          <BuildAsset asset={item} items={items} />
          <div className="rift-core-pick-stats">
            <span><span className="build-sr-only">승률 </span>{winRate == null ? '—' : buildPercent.format(winRate)}</span>
            <span><span className="build-sr-only">픽률 </span>{pickRate == null ? '—' : buildPercent.format(pickRate)}</span>
          </div>
        </li>
      ))}
    </ul> : <p className="build-muted">데이터가 없습니다.</p>}
  </section>;
}

export function BuildSections({ data, gameData, showEmpty = false, leads = true, hideEmptyCorePicks = false }: {
  data: Sections; gameData?: GameData; showEmpty?: boolean; leads?: boolean; hideEmptyCorePicks?: boolean;
}) {
  const items = gameData?.items;
  const buildRows = leads ? 5 : 6;
  return <>
    {leads && <BuildLeads data={{ spells: data.spells, starterItems: data.starterItems }} gameData={gameData} showEmpty={showEmpty} />}
    <div className={`mayhem-build-top single${leads ? '' : ' rift-build-top'}${data.coreItems.slice(0, buildRows).some(row => row.assets.length >= 4) ? ' has-long-build' : ''}`}>
      <section className="build-section mayhem-item-section">
        <div className={leads ? 'mayhem-item-head' : 'mayhem-item-head rift-build-card-head'}>
          <h2>추천 아이템 빌드</h2>
          {data.coreItems.length > 0 && <div className="mayhem-stat-head build-muted" aria-hidden="true">
            <span>승률</span><span>픽률</span><span>게임</span>
          </div>}
        </div>
        {data.coreItems.length > 0 ? (
          <div className="mayhem-item-builds">
            {data.coreItems.slice(0, buildRows).map((row, index) => (
              <div key={index} className="mayhem-item-build" role="group" aria-label={`추천 아이템 빌드 ${index + 1}`}>
                <ol className="build-icons">
                  {row.assets.map((item, position) => <li key={position}>
                    {position > 0 && <Chevron />}
                    <BuildAsset asset={item} items={items} />
                  </li>)}
                </ol>
                <BuildStats {...row} labelled={false} showEmpty={showEmpty} neutral={!leads} />
              </div>
            ))}
          </div>
        ) : <p className="build-muted">아이템 데이터가 없습니다.</p>}
      </section>
      {!leads && (!hideEmptyCorePicks || data.core4Items?.some(row => row.assets.length > 0)) &&
        <RiftCorePicks label="4코어 추천" rows={data.core4Items} items={items} />}
    </div>
    {leads && (data.lastItems.length > 0 || data.boots.length > 0 || showEmpty) && (
      <div className="mayhem-build-gear">
        {(data.lastItems.length > 0 || showEmpty) && (
          <Section title="코어 아이템">
            {!data.lastItems.length && <p className="build-muted">코어 아이템 데이터가 없습니다.</p>}
            <ul className="build-icons">
              {data.lastItems.flatMap(row => row.assets).map((item, index) => (
                <li key={index}><BuildAsset asset={item} items={items} /></li>
              ))}
            </ul>
          </Section>
        )}
        {leads && (data.boots.length > 0 || showEmpty) && (
          <Section title="신발">
            {!data.boots.length && <p className="build-muted">신발 데이터가 없습니다.</p>}
            <ul className="build-icons" aria-label="신발">
              {data.boots.flatMap(row => row.assets).slice(0, 4).map((item, index) => (
                <li key={index}><BuildAsset asset={item} items={items} /></li>
              ))}
            </ul>
          </Section>
        )}
      </div>
    )}
    {leads && <SkillBuild skillPriority={data.skillPriority} skillOrder={data.skillOrder} skillBuilds={data.skillBuilds} />}
  </>;
}
