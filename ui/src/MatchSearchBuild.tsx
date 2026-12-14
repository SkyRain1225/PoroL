import { useState } from 'react';
import type { OpggBuild, Rune } from './api/matchSearchApi';
import type { GameData } from './api/tierApi';
import { MatchAsset } from './MatchSearchAssets';
import { Skeleton } from './Skeleton';

export type MatchBuildState =
  | { status: 'idle' | 'loading' | 'failed' }
  | { status: 'ready'; value: OpggBuild | null };

const basicSkillKeys = ['Q', 'W', 'E'];
const skillKeys = [...basicSkillKeys, 'R'];

function minuteLabel(minute: string) {
  const match = /^(\d+)(?::\d{2})?$/.exec(minute.trim());
  return match ? `${Number(match[1])}분` : minute;
}

function skillPriority(order: string[]) {
  return basicSkillKeys.map(key => {
    let count = 0;
    let lastLevel = -1;
    order.forEach((skill, level) => {
      if (skill === key) {
        count++;
        lastLevel = level;
      }
    });
    return { key, count, lastLevel };
  }).filter(({ count }) => count > 0)
    .sort((a, b) => b.count - a.count || a.lastLevel - b.lastLevel);
}

function SkillIcon({ skill, url }: { skill: string; url?: string }) {
  const [failed, setFailed] = useState(false);
  return <span className="match-build-skill-icon">
    {url && !failed && <img src={url} alt="" width={40} height={40} decoding="async" onError={() => setFailed(true)} />}
    <strong>{skill}</strong>
  </span>;
}

function RuneGroup({ label, styleId, rows, rowCount, data }: {
  label: string; styleId?: number; rows: Rune[][]; rowCount: number; data?: GameData;
}) {
  return <section className="match-build-rune-group" aria-label={label} data-shards={styleId == null || undefined}>
    {rowCount === 3 && <div aria-hidden="true" />}
    {Array.from({ length: rowCount }, (_, index) => {
      const row = rows[index];
      return <ul key={index} className="match-build-rune-row" aria-label={`${index + 1}행`}>
        {row?.length ? row.map(rune => <li key={rune.id} data-active={rune.active}>
          {data?.runes[rune.id] ? <MatchAsset kind="runes" id={rune.id} data={data} />
            : rune.imageUrl ? <img className="match-build-rune-image" src={rune.imageUrl} alt={`룬 #${rune.id}`}
                width={36} height={36} loading="lazy" decoding="async" /> : <span>#{rune.id}</span>}
          <span className="build-sr-only">{rune.active ? '선택됨' : '선택 안 됨'}</span>
        </li>) : <li className="match-build-empty">–</li>}
      </ul>;
    })}
  </section>;
}

function BuildSkeleton() {
  return <div className="match-build-content" aria-hidden="true">
    <section className="match-build-section">
      <h4>아이템 빌드</h4>
      <div className="match-build-body">
        <ol className="match-build-timeline">
          {Array.from({ length: 6 }, (_, index) => <li key={index}>
            {index > 0 && <span className="match-build-chevron" />}
            <ul className="match-build-events"><li><Skeleton shape="block" width="2.5rem" height="2.5rem" /></li></ul>
            <span className="match-build-minute"><Skeleton width="1.75rem" /></span>
          </li>)}
        </ol>
      </div>
    </section>
    <section className="match-build-section">
      <h4>스킬 빌드</h4>
      <div className="match-build-body match-build-skills">
        <ol className="match-build-skill-priority">
          {[0, 1, 2].map(index => <li key={index}>
            {index > 0 && <span className="match-build-chevron" />}
            <Skeleton shape="block" width="2.5rem" height="2.5rem" />
          </li>)}
        </ol>
        <ol className="match-build-skill-order">
          {Array.from({ length: 18 }, (_, index) => <li key={index} className="skeleton" />)}
        </ol>
      </div>
    </section>
    <section className="match-build-section">
      <h4>룬</h4>
      <div className="match-build-body">
        <div className="match-build-runes">
          {[[4, 3, 3, 3], [3, 3, 3], [3, 3, 3]].map((rows, group) => <section key={group} className="match-build-rune-group">
            {group > 0 && <div />}
            {rows.map((count, row) => <ul key={row} className="match-build-rune-row">
              {Array.from({ length: count }, (_, index) => <li key={index}>
                <Skeleton shape="circle" width={group === 2 ? '1.5rem' : 'var(--rune-size)'} height={group === 2 ? '1.5rem' : 'var(--rune-size)'} />
              </li>)}
            </ul>)}
          </section>)}
        </div>
      </div>
    </section>
  </div>;
}

export function MatchSearchBuild({ state, data, onRetry }: {
  state: MatchBuildState; data?: GameData; onRetry: () => void;
}) {
  if (state.status === 'failed') {
    return <div className="match-build-status">
      <p role="status">빌드 정보를 불러오지 못했습니다</p>
      <button type="button" onClick={onRetry}>다시 시도</button>
    </div>;
  }
  if (state.status !== 'ready') {
    return <>
      <p className="build-sr-only" role="status">빌드 정보를 불러오는 중입니다.</p>
      <BuildSkeleton />
    </>;
  }
  if (!state.value) return <div className="match-build-status"><p role="status">빌드 정보가 없습니다.</p></div>;

  const { items, skillOrder, skills, runes } = state.value;
  const order = skillOrder.map(key => key.toUpperCase());
  const priority = skillPriority(order);
  const skillImages = new Map(skills.map(({ key, imageUrl }) => [key.toUpperCase(), imageUrl]));
  return <div className="match-build-content">
    <section className="match-build-section">
      <h4>아이템 빌드</h4>
      <div className="match-build-body">
        {items.length ? <ol className="match-build-timeline" aria-label="시간대별 아이템">
          {items.map(({ minute, events }, index) => <li key={index}>
            {index > 0 && <span className="match-build-chevron" aria-hidden="true" />}
            <ul className="match-build-events">
              {events.map(({ itemId, amount, sold }, eventIndex) => <li key={eventIndex} data-sold={sold || undefined}>
                <MatchAsset kind="items" id={itemId} data={data} />
                {(amount >= 2 || sold) && <span className="match-build-item-mark">
                  {sold && <><span aria-hidden="true">−</span><span className="build-sr-only">판매 </span></>}
                  {amount >= 2 && amount}
                </span>}
              </li>)}
            </ul>
            <span className="match-build-minute">{minuteLabel(minute)}</span>
          </li>)}
        </ol> : <p className="match-build-empty">아이템 기록이 없습니다.</p>}
      </div>
    </section>
    <section className="match-build-section">
      <h4>스킬 빌드</h4>
      <div className="match-build-body match-build-skills">
        {priority.length > 0 && <ol className="match-build-skill-priority" aria-label="선마 순서">
          {priority.map(({ key }, index) => {
            const url = skillImages.get(key);
            return <li key={key}>
              {index > 0 && <span className="match-build-chevron" aria-hidden="true" />}
              <SkillIcon key={url} skill={key} url={url} />
            </li>;
          })}
        </ol>}
        {order.length > 0 ? <ol className="match-build-skill-order" aria-label="레벨별 스킬 순서">
          {order.slice(0, 18).map((skill, index) => <li key={index} data-skill={skill}
            aria-label={`${index + 1}레벨 ${skill || '기록 없음'}`}>
            <strong>{skillKeys.includes(skill) ? skill : '–'}</strong>
          </li>)}
        </ol> : <p className="match-build-empty">스킬 순서 기록이 없습니다.</p>}
      </div>
    </section>
    <section className="match-build-section">
      <h4>룬</h4>
      <div className="match-build-body">
        <div className="match-build-runes">
          <RuneGroup label="주 특성" styleId={runes.primaryStyleId} rows={runes.main} rowCount={4} data={data} />
          <RuneGroup label="보조 특성" styleId={runes.subStyleId} rows={runes.sub} rowCount={3} data={data} />
          <RuneGroup label="능력치 파편" rows={runes.shards} rowCount={3} data={data} />
        </div>
      </div>
    </section>
  </div>;
}
