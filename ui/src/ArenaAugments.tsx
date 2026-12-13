import { augmentName, AugmentTooltip } from './Arena';
import { useIcons } from './augmentIcons';

// detail: 펼친 상세의 3×2 원형 칸(빈 칸 포함). 기본은 경기 행의 2열 배치.
export function ArenaAugments({ ids, detail = false }: { ids: number[]; detail?: boolean }) {
  const icons = useIcons('cherry-augments', ids.length > 0);
  return <div className={detail ? 'match-row-detail-augments' : 'match-row-arena-augments'} data-six-slots={(!detail && ids.length > 4) || undefined}>
    {ids.slice(0, 6).map((id, index) => {
      const icon = icons?.get(id);
      const name = augmentName(icon?.name ?? null, id);
      return <AugmentTooltip key={`${id}-${index}`} anchorClassName="match-row-arena-augment"
        text={<strong className="counter-tooltip-heading">{name}</strong>}>
        {icon ? <img src={icon.src} alt={name} /> : <span aria-label={name}>?</span>}
      </AugmentTooltip>;
    })}
    {detail && Array.from({ length: Math.max(0, 6 - ids.length) }, (_, index) => <span key={`empty-${index}`} className="match-row-arena-augment" aria-hidden="true" />)}
  </div>;
}
