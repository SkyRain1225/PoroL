import { useState } from 'react';
import { invoke } from '@tauri-apps/api/core';

interface Counts { foreign: number; backup: number }

/** 다른 프로그램의 아이템 파일을 백업 폴더로 옮기고 되돌리는 설정 항목. 삭제는 하지 않는다. */
export function ItemSetTidy() {
  const [counts, setCounts] = useState<Counts | null>(null);
  const [message, setMessage] = useState<string | null>(null);

  const check = async () => {
    setMessage(null);
    try {
      setCounts(await invoke<Counts>('foreign_item_sets'));
    } catch {
      setCounts(null);
      setMessage('롤 폴더를 찾지 못했습니다.');
    }
  };
  const run = async (restore: boolean) => {
    try {
      const moved = await invoke<number>('move_foreign_item_sets', { restore });
      setMessage(restore ? `${moved}개를 되돌렸습니다.` : `${moved}개를 백업 폴더로 옮겼습니다.`);
    } catch {
      setMessage('옮기지 못했습니다.');
    }
    setCounts(null);
  };

  const open = () => { void invoke('open_item_set_folder').catch(() => setMessage('롤 폴더를 찾지 못했습니다.')); };
  const note = counts
    ? (counts.foreign > 0
      ? `아이템 파일 ${counts.foreign}개를 정리할까요? 백업 폴더에 보관됩니다.`
      : '정리할 아이템 파일이 없습니다.') + (counts.backup > 0 ? ` 백업 ${counts.backup}개` : '')
    : message ?? '다른 프로그램의 아이템 파일을 치웁니다.';
  return (
    <div className="settings-row">
      <span className="settings-text">
        <span className="settings-label">아이템 파일 정리</span>
        <span className="settings-desc">{note}</span>
      </span>
      <span className="settings-actions">
        {counts ? (
          <>
            {counts.foreign > 0 && <button type="button" className="settings-action" onClick={() => void run(false)}>정리하기</button>}
            {counts.backup > 0 && <button type="button" className="settings-action" onClick={() => void run(true)}>되돌리기</button>}
            <button type="button" className="settings-action" onClick={() => setCounts(null)}>취소</button>
          </>
        ) : (
          <>
            <button type="button" className="settings-action" onClick={open}>폴더 열기</button>
            <button type="button" className="settings-action" onClick={() => void check()}>정리</button>
          </>
        )}
      </span>
    </div>
  );
}
