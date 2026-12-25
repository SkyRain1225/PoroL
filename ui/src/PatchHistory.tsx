import { useEffect, useRef, useState } from 'react';
import type { PatchChange, TierApi } from './api/tierApi';
import errorEmote from './assets/patch/error-poro.png';
import { revealPortrait, showCachedPortrait } from './portrait';

const labels: Record<string, string> = {
  buff: '버프', nerf: '너프', adjust: '조정', mixed: '복합', removed: '삭제', new: '신규',
};
/** 실행 중에 한 번 받은 내역은 다시 요청하지 않는다. 실패는 담지 않는다. */
const cache = new Map<number, PatchChange[]>();

/** '2026-06-24' → '5개월 전' */
function timeAgo(date: string) {
  const days = Math.floor((Date.now() - new Date(date).getTime()) / 86_400_000);
  if (Number.isNaN(days)) return date;
  if (days < 1) return '오늘';
  if (days < 30) return `${days}일 전`;
  if (days < 365) return `${Math.floor(days / 30.4) || 1}개월 전`;
  return `${Math.floor(days / 365)}년 전`;
}

/** 전·후의 구성이 같으면 달라진 숫자만 색으로 표시한다. 구성이 다르면 그대로 둔다. */
export function markChanged(before: string, after: string) {
  const split = (text: string) => text.match(/\d+(?:\.\d+)?%?|\D+/g) ?? [];
  const old = split(before);
  const next = split(after);
  if (old.length !== next.length) return after;
  return next.map((part, index) => (/^\d/.test(part) && part !== old[index]
    ? <em key={index}>{part}</em>
    : part));
}

/** "Q - 역류" 같은 제목에서 스킬 아이콘 키를 찾는다. 스킬이 아니면(기본 능력치 등) 없음. */
export function skillKey(title: string) {
  if (/^(기본 지속 효과|패시브|P(?![a-z]))/.test(title)) return 'p';
  return /^([QWER])(?![a-z])/.exec(title)?.[1]?.toLowerCase();
}

type Props = { api: TierApi; championId: number; name: string; onClose: () => void };

/** 오른쪽에서 나오는 챔피언 패치 내역. 닫힘 애니메이션이 끝난 뒤 onClose를 부른다. */
export function PatchHistoryDrawer({ api, championId, name, onClose }: Props) {
  const dialogRef = useRef<HTMLDialogElement>(null);
  const [closing, setClosing] = useState(false);
  const [attempt, setAttempt] = useState(0);
  const [result, setResult] = useState<{ championId: number; changes?: PatchChange[] }>();
  const cached = cache.get(championId);
  const current = cached ? { championId, changes: cached }
    : result?.championId === championId ? result : undefined;

  useEffect(() => {
    const dialog = dialogRef.current;
    if (!dialog || dialog.open) return;
    // 왼쪽 끝을 룬 영역에 맞춘다. 룬 영역이 아직 없으면 CSS 기본 폭.
    const runes = document.querySelector('.rift-screen .build-detail-aside');
    if (runes) dialog.style.width = `${window.innerWidth - runes.getBoundingClientRect().left}px`;
    dialog.showModal();
    dialog.focus(); // 열자마자 닫기 버튼에 파란 테두리가 생기지 않게
  }, []);

  useEffect(() => {
    // 마우스 뒤로가기(4번째) 버튼은 빌드 화면이 아니라 이 서랍만 닫는다.
    function onMouseUp(event: MouseEvent) {
      if (event.button !== 3) return;
      event.preventDefault();
      event.stopImmediatePropagation();
      setClosing(true);
    }
    window.addEventListener('mouseup', onMouseUp, true);
    return () => window.removeEventListener('mouseup', onMouseUp, true);
  }, []);

  useEffect(() => {
    if (cache.has(championId)) return;
    let active = true;
    setResult(undefined);
    void api.patchHistory(championId).then(
      (changes) => {
        cache.set(championId, changes);
        if (active) setResult({ championId, changes });
      },
      () => { if (active) setResult({ championId }); },
    );
    return () => { active = false; };
  }, [api, championId, attempt]);

  const groups: { patch: string; date: string | null; changes: PatchChange[] }[] = [];
  for (const change of current?.changes ?? []) {
    const last = groups[groups.length - 1];
    if (last?.patch === change.patch) last.changes.push(change);
    else groups.push({ patch: change.patch, date: change.date, changes: [change] });
  }

  return (
    <dialog ref={dialogRef} tabIndex={-1} className="patch-drawer"data-closing={closing || undefined}
      aria-labelledby="patch-drawer-title" onClose={onClose}
      onCancel={(event) => { event.preventDefault(); setClosing(true); }}
      onKeyDown={(event) => {
        if (event.key !== 'Escape') return;
        // 상세 화면의 Esc(뒤로 가기)까지 가지 않게 여기서 끝낸다.
        event.preventDefault();
        event.stopPropagation();
        setClosing(true);
      }}
      onClick={(event) => { if (event.target === event.currentTarget) setClosing(true); }}
      onAnimationEnd={(event) => {
        if (closing && event.target === event.currentTarget) dialogRef.current?.close();
      }}>
      <div className="patch-drawer-panel">
        <header className="patch-drawer-header">
          <h2 id="patch-drawer-title">{name} 패치 히스토리</h2>
          <button type="button" aria-label="닫기" onClick={() => setClosing(true)}>✕</button>
        </header>
        <div className="patch-drawer-body">
          {!current && (
            <div className="patch-skeleton" role="status" aria-label="불러오는 중">
              {[2, 1, 2].map((rows, group) => (
                <div className="patch-skeleton-group" aria-hidden="true" key={group}>
                  <div className="patch-skeleton-head"><i /><i /></div>
                  {Array.from({ length: rows }, (_, row) => (
                    <div className="patch-skeleton-card" key={row}>
                      <i />
                      <div><i /><i /><i /></div>
                    </div>
                  ))}
                </div>
              ))}
            </div>
          )}
          {current && !current.changes && (
            <div className="patch-error">
              <img src={errorEmote} alt="" width={120} height={120} decoding="async"
                onError={({ currentTarget }) => { currentTarget.hidden = true; }} />
              <strong role="alert">패치 히스토리를 불러오지 못했어요</strong>
              <p>인터넷 연결을 확인하고 다시 시도해 주세요.</p>
              <button className="retry-button" type="button"
                onClick={() => setAttempt((value) => value + 1)}>
                <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2.5"
                  strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
                  <path d="M21 12a9 9 0 1 1-2.64-6.36" />
                  <path d="M21 3v6h-6" />
                </svg>
                다시 시도
              </button>
            </div>
          )}
          {current?.changes?.length === 0 && <p className="patch-drawer-status">패치 히스토리가 없습니다.</p>}
          {groups.map(({ patch, date, changes }) => (
            <section className="patch-group" key={patch}>
              <h3>
                {patch}
                {date && <time dateTime={date}>{timeAgo(date)}</time>}
                <span className="patch-counts">
                  {Object.entries(labels).map(([key, text]) => {
                    const count = changes.filter((change) => change.label === key).length;
                    return count > 0 && (
                      <span className="patch-label" data-label={key} key={key}>{text} {count}</span>
                    );
                  })}
                </span>
              </h3>
              <div className="patch-changes">
              {changes.map((change, index) => {
                const lines = change.content.split('\n');
                const title = lines.length > 1 ? lines.shift() : undefined;
                const label = change.label ? labels[change.label] : undefined;
                const skill = title ? skillKey(title.trim()) : undefined;
                return (
                  <article className="patch-change" data-label={change.label ?? undefined} data-skill={skill} key={index}>
                    {skill && (
                      <img
                        className="patch-skill tier-fade"
                        ref={showCachedPortrait}
                        onLoad={revealPortrait}
                        src={`https://cdn.communitydragon.org/latest/champion/${championId}/ability-icon/${skill}`}
                        alt=""
                        onError={(event) => { event.currentTarget.style.visibility = 'hidden'; }}
                      />
                    )}
                    {(title || label) && (
                      <h4>
                        {title}
                        {label && <span className="patch-label" data-label={change.label}>{label}</span>}
                      </h4>
                    )}
                    {lines.map((line) => line.trim()).filter(Boolean).map((line, row) => {
                      const [left = '', ...right] = line.split('⇒');
                      if (right.length === 0) return <p key={row}>{line}</p>;
                      // "피해량: 70% ⇒ 80%" → 항목 이름 / 전 / 후
                      const colon = left.indexOf(': ');
                      const item = colon < 0 ? '' : left.slice(0, colon).trim();
                      const before = left.slice(colon < 0 ? 0 : colon + 2).trim();
                      return (
                        <div className="patch-diff" key={row}>
                          {item && <h5>{item}</h5>}
                          <dl>
                            <dt>전</dt>
                            <dd>{before}</dd>
                            <dt>후</dt>
                            <dd className="patch-after">{markChanged(before, right.join('⇒').trim())}</dd>
                          </dl>
                        </div>
                      );
                    })}
                  </article>
                );
              })}
              </div>
            </section>
          ))}
        </div>
      </div>
    </dialog>
  );
}
