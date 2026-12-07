import { useLayoutEffect, useRef } from 'react';
import type { ReactNode } from 'react';
import { ArenaTierBadge } from './Arena';
import { portraitUrl, recoverPortrait } from './portrait';
import { TitleBar } from './TitleBar';
import { useDetailBack } from './useDetailBack';

export function Section({ title, children }: { title: string; children: ReactNode }) {
  return <section className="build-section"><h2>{title}</h2>{children}</section>;
}

type DetailStatProps = { label: string; value: string };

export function DetailStat({ label, value }: DetailStatProps) {
  return <span>{label} <strong>{value}</strong></span>;
}

type ChampionDetailScreenProps = {
  championId: number;
  name: string;
  headingId: string;
  modeLabel: string;
  tier?: number;
  stat?: DetailStatProps;
  loading: boolean;
  failed: boolean;
  empty: boolean;
  retry: () => void;
  onBack: () => void;
  // 홈·모드 경로 버튼. 없으면 onBack과 같다.
  onHome?: () => void;
  children: ReactNode;
  aside?: ReactNode;
  headerExtra?: ReactNode;
  layout?: 'rift';
};

export function ChampionDetailScreen({
  championId, name, headingId, modeLabel, tier, stat, loading, failed, empty, retry, onBack, onHome = onBack, children, aside, headerExtra, layout,
}: ChampionDetailScreenProps) {
  useDetailBack(onBack);
  const heading = useRef<HTMLHeadingElement>(null);
  useLayoutEffect(() => { heading.current?.focus(); }, [championId]);

  const intro = (
    <>
      <header className="build-header">
        <span className="build-portrait champion-detail-portrait" data-tier={tier ?? undefined}>
          <img key={championId} className="champion-portrait" src={portraitUrl(championId)} alt="" width={80} height={80}
            onError={recoverPortrait} />
          {tier != null && <ArenaTierBadge tier={tier} />}
        </span>
        <div className="build-heading champion-detail-heading">
          <h1 id={headingId} ref={heading} tabIndex={-1}>
            {name}<small className="build-lane-label"> {modeLabel}</small>
          </h1>
          {stat && <DetailStat label={stat.label} value={stat.value} />}
        </div>
        {headerExtra}
      </header>
      {failed && <div className="status">
        <p role="alert">상세 정보를 불러오지 못했습니다.</p>
        <button className="retry-button" type="button" onClick={retry}>다시 시도</button>
      </div>}
      {empty && <p className="status" role="status">이 챔피언의 {modeLabel} 데이터가 없습니다.</p>}
    </>
  );

  return (
    <>
      <TitleBar onHome={onHome} onBack={onBack} crumbs={[{ label: modeLabel, onClick: onHome }, name]} />
      {loading && <p className="build-sr-only" role="status">상세 정보를 불러오는 중입니다…</p>}
      <main className={layout === 'rift' ? 'app build-screen rift-screen' : 'app build-screen'} aria-labelledby={headingId} aria-busy={loading || undefined}>
        {layout === 'rift' ? (
          <div className={`build-details rift-columns rift-mode-columns${aside ? ' build-details-with-aside' : ''}`}>
            <div className="build-detail-main">
              <div className="rift-first-view">
                {intro}
                {children}
              </div>
            </div>
            {aside && <aside className="build-detail-aside rift-build-aside">{aside}</aside>}
          </div>
        ) : aside ? (
          <div className="build-details build-details-with-aside">
            <div className="build-detail-main">
              {intro}
              {children}
            </div>
            <div className="build-detail-aside">{aside}</div>
          </div>
        ) : (
          <>
            {intro}
            {children && <div className="build-details">{children}</div>}
          </>
        )}
      </main>
    </>
  );
}
