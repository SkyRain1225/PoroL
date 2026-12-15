import { getVersion } from '@tauri-apps/api/app';
import { useCallback, useEffect, useState } from 'react';

const appNotesSeenKey = 'porol.app-notes-seen';

// 확인한 버전을 저장한다. 앱 버전이 오르면 패치노트를 누를 때까지 빨간 점이 남는다.
export function useAppNotes() {
  const [version, setVersion] = useState('');
  const [unread, setUnread] = useState(false);
  useEffect(() => {
    getVersion().then(value => {
      setVersion(value);
      try { setUnread(window.localStorage.getItem(appNotesSeenKey) !== value); }
      catch { setUnread(true); }
    }).catch(() => {});
  }, []);
  const markSeen = useCallback(() => {
    try { window.localStorage.setItem(appNotesSeenKey, version); }
    catch { /* 저장 실패 시 다음에 점이 다시 보인다. */ }
    setUnread(false);
  }, [version]);
  return { version, unread, markSeen };
}
