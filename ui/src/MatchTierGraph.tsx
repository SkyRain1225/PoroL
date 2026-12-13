import { useEffect, useLayoutEffect, useRef, useState } from 'react';
import { matchSearchApi, type LpHistoryKind, type LpPoint, type SummonerSearch } from './api/matchSearchApi';

const TIERS = ['IRON', 'BRONZE', 'SILVER', 'GOLD', 'PLATINUM', 'EMERALD', 'DIAMOND', 'MASTER', 'GRANDMASTER', 'CHALLENGER'];
const SHORT: Record<string, string> = { MASTER: 'M', GRANDMASTER: 'GM', CHALLENGER: 'C' };
const KINDS: { kind: LpHistoryKind; label: string }[] = [
  { kind: 'DAY', label: '일별' },
  { kind: 'WEEK', label: '주별' },
  { kind: 'MONTH', label: '월별' },
];

function score({ tier, division, lp }: LpPoint) {
  const index = TIERS.indexOf(tier.toUpperCase());
  if (index < 0) return null;
  return index >= 7 ? 28 + lp / 100 : index * 4 + (4 - (division ?? 4)) + lp / 100;
}

function tierText({ tier, division }: LpPoint) {
  const upper = tier.toUpperCase();
  return `${SHORT[upper] ?? upper.charAt(0)}${division && !SHORT[upper] ? ` ${division}` : ''}`;
}

function dateText(iso: string) {
  const date = new Date(iso);
  return `${String(date.getMonth() + 1).padStart(2, '0')}. ${String(date.getDate()).padStart(2, '0')}`;
}

export function TierGraph({ summoner }: { summoner: SummonerSearch }) {
  const { gameName, tagLine } = summoner.profile;
  const [kind, setKind] = useState<LpHistoryKind>('WEEK');
  const [cache, setCache] = useState<Partial<Record<LpHistoryKind, LpPoint[] | 'error'>>>({});
  const data = cache[kind];

  useEffect(() => {
    setCache({});
  }, [gameName, tagLine]);

  useEffect(() => {
    if (cache[kind]) return;
    let active = true;
    matchSearchApi.lpHistory({ name: gameName, tag: tagLine }, kind)
      .then(points => active && setCache(prev => ({ ...prev, [kind]: points })))
      .catch(() => active && setCache(prev => ({ ...prev, [kind]: 'error' })));
    return () => { active = false; };
  }, [kind, gameName, tagLine, cache]);

  return <figure className="match-tier-graph">
    <figcaption className="match-tier-graph-head">
      <strong>티어 그래프</strong>
      <div className="match-tier-graph-kinds" role="group" aria-label="기간 단위">
        {KINDS.map(item => <button key={item.kind} type="button" aria-pressed={kind === item.kind}
          onClick={() => setKind(item.kind)}>{item.label}</button>)}
      </div>
    </figcaption>
    <GraphBody kind={kind} data={data} />
  </figure>;
}

function GraphBody({ kind, data }: { kind: LpHistoryKind; data: LpPoint[] | 'error' | undefined }) {
  const ref = useRef<HTMLDivElement>(null);
  const [boxWidth, setBoxWidth] = useState(560);
  // 처음 열 때는 전환 효과를 빼서 펼침 동작과 겹치지 않게 한다.
  const firstKind = useRef(kind);
  const switched = useRef(false);
  if (kind !== firstKind.current) switched.current = true;
  useLayoutEffect(() => {
    const el = ref.current;
    if (!el) return;
    const update = () => setBoxWidth(Math.max(320, Math.round(el.clientWidth)));
    update();
    const observer = new ResizeObserver(update);
    observer.observe(el);
    return () => observer.disconnect();
  }, []);
  return <div ref={ref} className="match-tier-graph-body"><div key={kind} className={switched.current ? 'match-tier-graph-swap' : undefined}>{renderGraph(data, boxWidth)}</div></div>;
}

function renderGraph(data: LpPoint[] | 'error' | undefined, width: number) {
  if (!data) return <div className="match-tier-graph-loading skeleton" aria-busy="true" />;
  if (data === 'error') return <p className="match-tier-graph-empty match-muted">티어 기록을 불러오지 못했습니다.</p>;
  const points = data.flatMap(point => {
    const value = score(point);
    return value == null ? [] : [{ point, value }];
  });
  if (points.length < 1) return <p className="match-tier-graph-empty match-muted">티어 기록이 없습니다.</p>;

  const height = 150, padX = 48, padTop = 34, padBottom = 14;
  const values = points.map(item => item.value);
  const min = Math.min(...values), max = Math.max(...values), span = Math.max(max - min, 0.5);
  const x = (i: number) => points.length === 1 ? width / 2 : padX + (i * (width - padX * 2)) / (points.length - 1);
  const y = (value: number) => max === min ? (padTop + height - padBottom) / 2 + 34 : padTop + ((max - value) * (height - padTop - padBottom)) / span;
  const line = points.map((item, i) => `${i ? 'L' : 'M'}${x(i).toFixed(1)} ${y(item.value).toFixed(1)}`).join(' ');
  return <svg viewBox={`0 0 ${width} ${height + 18}`} height={height + 18} role="img" aria-label="티어 변화 그래프">
    <path d={line} fill="none" stroke="var(--accent)" strokeWidth="2" strokeLinejoin="round" />
    {points.map(({ point, value }, i) => <g key={`${point.createdAt}-${i}`}>
      <circle cx={x(i)} cy={y(value)} r="3.5" fill="var(--accent)" />
      <text x={x(i)} y={y(value) - 20} textAnchor="middle" className="match-tier-graph-tier">{tierText(point)}</text>
      <text x={x(i)} y={y(value) - 9} textAnchor="middle" className="match-tier-graph-lp">{point.lp}LP</text>
      <text x={x(i)} y={height + 12} textAnchor="middle" className="match-tier-graph-season">{dateText(point.createdAt)}</text>
    </g>)}
  </svg>;
}
