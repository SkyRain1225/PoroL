import type { CSSProperties } from 'react';

export function Skeleton({ shape = 'bar', width, height, className }: {
  shape?: 'bar' | 'circle' | 'block';
  width?: CSSProperties['width'];
  height?: CSSProperties['height'];
  className?: string;
}) {
  return <span className={`skeleton skeleton-${shape}${className ? ` ${className}` : ''}`}
    style={{ width, height }} aria-hidden="true" />;
}

// labels: columns와 같은 순서의 머리글 글자. 있으면 막대 대신 실제 글자를 보여 표 크기를 그대로 유지한다.
// 임시: 스켈레톤 모양을 확인하려고 항상 띄운다. 확인이 끝나면 false로 돌린다.
export const FORCE_SKELETON = false;

export function TierSkeleton({ columns, labels, augment = false }: {
  columns: readonly string[]; labels?: readonly (string | undefined)[]; augment?: boolean;
}) {
  return <table className={`tier-results-table skeleton-table${augment ? ' augment-tier-table' : ''}`} aria-hidden="true">
    <thead><tr>
      {columns.map((column, index) => {
        // 실제 표는 순위 머리글 하나가 순위·변동 두 칸을 차지한다. 같은 구조로 열 너비를 맞춘다.
        if (column === 'wide-column rank-change-column') return null;
        const wideRank = column === 'wide-column rank' && columns[index + 1] === 'wide-column rank-change-column';
        const label = labels?.[index];
        return <th key={index} className={column} colSpan={wideRank ? 2 : undefined}>
          {label ? <span className="tier-sort-button">{label}</span>
            : <Skeleton width={column.startsWith('wide-column rank') ? '0.75rem' : '3rem'} />}
        </th>;
      })}
    </tr></thead>
    <tbody>
      {Array.from({ length: 12 }, (_, row) => <tr key={row}>
        {columns.map((column, index) => {
          if (column === 'champion-head') return <th key={index} className="champion">
            <span className="champion-info">
              <span className={augment ? 'portrait-wrap arena-augment-icon' : 'portrait-wrap'}>
                <Skeleton shape={augment ? 'block' : 'circle'} width="100%" height="100%" />
              </span>
              <Skeleton width={row % 3 === 0 ? '6rem' : '4.5rem'} />
            </span>
          </th>;
          return <td key={index} className={column}>
            {column === 'counter-column' || column.includes('mayhem-matches') ? (
              <div className={column === 'counter-column' ? 'counter-portraits' : 'build-icons mayhem-portraits'}>
                {Array.from({ length: column === 'counter-column' ? 3 : 4 }, (_, slot) => (
                  <Skeleton key={slot} shape="circle" className="counter-placeholder" />
                ))}
              </div>
            ) : column === 'wide-column rank-change-column' ? null
              : <Skeleton width={column === 'rate' ? '2.5rem' : '1.25rem'} />}
          </td>;
        })}
      </tr>)}
    </tbody>
  </table>;
}

export function DetailSkeletonBox({ className, step = 0 }: { className: string; step?: 0 | 1 | 2 | 3 }) {
  return <div className={`detail-skeleton-box ${className}`} data-step={step} aria-hidden="true" />;
}

export function DetailBuildHeaderSkeleton({ arena = false, step = 0 }: { arena?: boolean; step?: 0 | 1 }) {
  return <DetailSkeletonBox className={`build-header-leads rift-header-build${arena ? ' rift-header-no-leads' : ''}`} step={step} />;
}

export function DetailBuildSkeleton({ arena = false }: { arena?: boolean }) {
  return <>
    <DetailBuildHeaderSkeleton arena={arena} step={arena ? 1 : 0} />
    <DetailSkeletonBox className={`rift-build-box${arena ? ' arena-rift-build-box' : ''}`} step={arena ? 2 : 1} />
  </>;
}

// 전적검색: 실제 배치(.match-profile·.match-most-played·.match-row-overview)의 클래스를 그대로 써서 자리를 맞춘다.
export function MatchProfileSkeleton({ name, tag }: { name?: string; tag?: string } = {}) {
  return <header className="match-profile" aria-hidden="true">
    <div className="match-identity">
      <Skeleton shape="block" width="5rem" height="5rem" />
      <div className="match-skeleton-lines">
        {name ? <h1>{name}{tag && <small> #{tag}</small>}</h1> : <Skeleton width="10rem" height="1.25rem" />}
        <Skeleton shape="block" width="12rem" height="2rem" />
        <Skeleton width="7rem" />
      </div>
    </div>
    <div className="match-ranked">
      <div className="match-skeleton-lines">
        <Skeleton width="3.5rem" />
        <Skeleton shape="block" width="13rem" height="3.5rem" />
      </div>
    </div>
  </header>;
}

export function MostPlayedRowsSkeleton() {
  return <ul aria-hidden="true">
    {Array.from({ length: 7 }, (_, row) => <li key={row}>
      <span className="match-most-champion">
        <Skeleton shape="circle" width="2rem" height="2rem" />
        <span className="match-most-name match-skeleton-lines"><Skeleton width="3.75rem" /><Skeleton width="3.5rem" /></span>
      </span>
      <span className="match-most-rating match-skeleton-lines"><Skeleton width="3.5rem" /><Skeleton width="4rem" /></span>
      <span className="match-most-record match-skeleton-lines"><Skeleton width="2rem" /><Skeleton width="2.5rem" /></span>
    </li>)}
  </ul>;
}

export function MostPlayedSkeleton() {
  return <section className="match-most-played" aria-hidden="true">
    <Skeleton width="6rem" />
    <span className="match-most-queue">
      <Skeleton shape="block" width="6rem" height="2rem" />
    </span>
    <div className="match-most-box">
      <MostPlayedRowsSkeleton />
    </div>
  </section>;
}

export function MatchRowsSkeleton() {
  return <ol className="match-results" aria-hidden="true">
    {Array.from({ length: 6 }, (_, row) => <li key={row} className="match-row-game">
      <div className="match-row-overview">
        <div className="match-skeleton-lines">
          <Skeleton width="4rem" /><Skeleton width="3rem" /><Skeleton width="2.5rem" /><Skeleton width="3.5rem" />
        </div>
        <div className="match-skeleton-lines">
          <span className="match-skeleton-line">
            <Skeleton shape="circle" width="3.125rem" height="3.125rem" />
            <Skeleton shape="block" width="3rem" height="3rem" />
            <Skeleton width="6rem" height="1.125rem" />
          </span>
          <Skeleton shape="block" width="13rem" height="1.625rem" />
        </div>
        <div className="match-row-teams">
          {[0, 1].map(team => <ul key={team}>
            {Array.from({ length: 5 }, (_, slot) => <li key={slot}><Skeleton width={slot % 2 ? '5rem' : '6.5rem'} /></li>)}
          </ul>)}
        </div>
      </div>
    </li>)}
  </ol>;
}
