import { useEffect, useRef, useState } from 'react';
import { arenaPercent, ArenaTierBadge, AugmentTooltip } from './Arena';
import type { GameData, MayhemChampionRow, ModeChampion } from './api/tierApi';
import { portraitUrl, recoverPortrait } from './portrait';
import type { LcuBench } from './useLcuChampSelect';

const slotCount = 10;
// 숨김 선택은 다음 챔피언 선택에도 유지한다.
const hiddenKey = 'porol.bench-hidden';

// 알약 테두리 빛의 --bench-angle 키프레임. 한 바퀴 동안 3시·9시에서 느리고 윗변·아랫변에서 빠르다.
function orbitKeyframes(width: number, height: number): Keyframe[] {
  const radius = height / 2;
  const straight = Math.max(width - height, 0);
  const arc = (Math.PI * radius) / 2;
  const half = straight + 2 * arc;
  const steps = 60;
  return Array.from({ length: 2 * steps + 1 }, (_, index) => {
    const turn = Math.min(Math.floor(index / steps), 1);
    const time = index / steps - turn;
    // 상단바의 cubic-bezier(0.37, 0, 0.63, 1)과 같은 가감속(sine)이다.
    const distance = half * (1 - Math.cos(Math.PI * time)) / 2;
    let x: number;
    let y: number;
    if (distance < arc || distance > arc + straight) {
      const phi = distance < arc ? distance / radius : Math.PI / 2 + (distance - arc - straight) / radius;
      x = (distance < arc ? straight / 2 : -straight / 2) + radius * Math.cos(phi);
      y = radius * Math.sin(phi);
    } else {
      x = straight / 2 - (distance - arc);
      y = radius;
    }
    const head = ((Math.atan2(x, -y) * 180) / Math.PI + 360) % 360 + turn * 180;
    // 빛의 밝은 끝이 그라데이션 96%(345.6deg)에 있다.
    return { '--bench-angle': `${head + 14.4}deg`, offset: index / (2 * steps) };
  });
}

export function BenchStrip({ bench, aramChampions, mayhemChampions, gameData, swapping, failed, onSwap }: {
  bench: LcuBench;
  aramChampions?: ModeChampion[];
  mayhemChampions?: MayhemChampionRow[];
  gameData?: GameData;
  swapping: boolean;
  failed: boolean;
  onSwap: (championId: number) => void;
}) {
  const [hidden, setHidden] = useState(() => localStorage.getItem(hiddenKey) === '1');
  const slots = useRef<HTMLFieldSetElement>(null);
  // 상단바 빛이 한 번 지나가는 동안 반 바퀴 돈다. 두 애니메이션의 시작 시각을 0으로 맞춘다.
  useEffect(() => {
    const element = slots.current;
    if (!element) return;
    let orbit: Animation | undefined;
    const observer = new ResizeObserver(() => {
      orbit?.cancel();
      orbit = element.animate(orbitKeyframes(element.offsetWidth, element.offsetHeight),
        { pseudoElement: '::after', duration: 6600, iterations: Infinity });
      orbit.startTime = 0;
      for (const animation of document.getAnimations()) {
        if ((animation as CSSAnimation).animationName === 'champ-select-sweep') animation.startTime = 0;
      }
    });
    observer.observe(element, { box: 'border-box' });
    return () => {
      observer.disconnect();
      orbit?.cancel();
    };
  }, []);
  // 대기 중 초상화의 어둠은 클라이언트 타이머에 맞춰 시계 방향으로 걷힌다.
  const endsAt = bench.wait?.endsAt;
  const totalMs = bench.wait?.totalMs;
  useEffect(() => {
    if (endsAt == null || totalMs == null) return;
    const sweep = slots.current?.animate([{ '--bench-wait': '0deg' }, { '--bench-wait': '360deg' }],
      { duration: totalMs, fill: 'forwards' });
    if (sweep) sweep.currentTime = Math.min(Math.max(totalMs - (endsAt - Date.now()), 0), totalMs);
    return () => sweep?.cancel();
  }, [endsAt, totalMs]);
  const toggle = () => {
    localStorage.setItem(hiddenKey, hidden ? '0' : '1');
    setHidden(!hidden);
  };
  return (
    <section className="bench-bar" aria-label="대기석">
      <button type="button" className="bench-toggle" aria-expanded={!hidden}
        aria-label={hidden ? undefined : '대기석 숨기기'} onClick={toggle}>
        <svg viewBox="0 0 16 16" width="16" height="16" aria-hidden="true">
          <path d={hidden ? 'M3.5 6 8 10.5 12.5 6' : 'M3.5 10 8 5.5l4.5 4.5'} fill="none" stroke="currentColor" strokeWidth="1.8" strokeLinecap="round" strokeLinejoin="round" />
        </svg>
        {hidden && '대기석 열기'}
      </button>
      <fieldset ref={slots} className="bench-slots" aria-label="교체 가능한 챔피언" disabled={swapping} data-hidden={hidden || undefined}
        data-waiting={!bench.swappable || undefined}>
        {Array.from({ length: slotCount }, (_, index) => {
          const champion = bench.champions[index];
          if (!champion) return <span key={`empty-${index}`} className="bench-empty" aria-hidden="true" />;

          const { championId } = champion;
          const aram = bench.mode === 'aram' ? aramChampions?.find(row => row.id === championId) : undefined;
          const mayhem = bench.mode === 'mayhem' ? mayhemChampions?.find(row => row.championId === championId) : undefined;
          const name = (aram ?? mayhem)?.name || gameData?.champions[championId]?.name || `챔피언 ${championId}`;
          const tier = (aram ?? mayhem)?.tier;
          const winRate = aram?.win_rate;
          return (
            <AugmentTooltip key={championId} text={name} anchorClassName="bench-slot" tooltipClassName="arena-tooltip bench-tooltip"
              button={{
                championId,
                ariaLabel: bench.swappable ? `${name}(으)로 교체` : `${name}, 팀이 모두 고르면 교체 가능`,
                // disabled로 막으면 툴팁도 사라져서 클릭만 무시한다.
                onClick: () => { if (bench.swappable) onSwap(championId); },
              }}>
              <span className="bench-portrait" data-tier={tier}>
                <img className="champion-portrait" src={portraitUrl(championId)} alt="" width={44} height={44}
                  onError={recoverPortrait} />
                {tier != null && <ArenaTierBadge tier={tier} />}
              </span>
              {winRate != null && <span className="bench-win-rate">{arenaPercent.format(winRate)}</span>}
            </AugmentTooltip>
          );
        })}
      </fieldset>
      {failed && <span className="bench-error" role="alert">챔피언을 교체하지 못했습니다.</span>}
    </section>
  );
}
