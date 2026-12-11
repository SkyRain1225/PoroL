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

export function TierSkeleton({ columns, augment = false }: { columns: readonly string[]; augment?: boolean }) {
  return <table className={`tier-results-table skeleton-table${augment ? ' augment-tier-table' : ''}`} aria-hidden="true">
    <thead><tr>
      {columns.map((column, index) => <th key={index} className={column}>
        <Skeleton width={column.startsWith('wide-column rank ') || column === 'wide-column rank' ? '0.75rem' : '3rem'} />
      </th>)}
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
            ) : <Skeleton width={column === 'rate' ? '2.5rem' : '1.25rem'} />}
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
