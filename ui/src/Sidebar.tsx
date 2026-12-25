import { createContext, useContext } from 'react';
import homeIcon from './assets/modes/home.png';
import riftIcon from './assets/modes/rift.png';
import aramIcon from './assets/modes/aram.png';
import arenaIcon from './assets/modes/arena.png';
import teamIcon from './assets/team/team.png';

export type TierMode = 'rift' | 'aram' | 'arena';

const modes = [
  { id: 'rift', label: '소환사의 협곡', icon: riftIcon },
  { id: 'aram', label: '칼바람 나락', icon: aramIcon },
  { id: 'arena', label: '아레나', icon: arenaIcon },
] as const;

export const aramIconUrl = aramIcon;

/** active는 챔프 선택·게임에서 넘어온 픽이 있음. current는 이미 내 픽 빌드를 보는 중. */
export const PickReturnContext = createContext<{ go: () => void; current: boolean; active: boolean } | null>(null);

export function Sidebar({ mode, aramDisabled, onModeChange, home = false, onHome, team = false, onTeam,
  settings = false, onSettings, appNotes = false, appNotesUnread = false, appNotesVersion = '', onAppNotes, ingame = false, ownGameLoaded, onInGame }: {
  mode: TierMode;
  aramDisabled: boolean;
  onModeChange: (mode: TierMode) => void;
  home?: boolean;
  onHome: () => void;
  team?: boolean;
  onTeam: () => void;
  settings?: boolean;
  onSettings: () => void;
  appNotes?: boolean;
  appNotesUnread?: boolean;
  appNotesVersion?: string;
  onAppNotes?: () => void;
  ingame?: boolean;
  ownGameLoaded: boolean;
  onInGame: () => void;
}) {
  const live = useContext(PickReturnContext);
  return (
    <div className="tier-sidebar" role="group" aria-label="게임 모드 선택">
      <button type="button" aria-label="홈" aria-pressed={home} onClick={onHome}>
        <img src={homeIcon} alt="" width={28} height={28} draggable={false} />
        <span className="tier-sidebar-tip" aria-hidden="true">홈</span>
      </button>
      <hr />
      {modes.map(({ id, label, icon }) => (
        <button
          key={id}
          type="button"
          aria-label={label}
          aria-pressed={!live?.current && !home && !team && !settings && !appNotes && !ingame && mode === id}
          disabled={id === 'aram' && aramDisabled}
          onClick={() => onModeChange(id)}
        >
          <img src={icon} alt="" width={28} height={28} draggable={false} />
          <span className="tier-sidebar-tip" aria-hidden="true">{label}</span>
        </button>
      ))}
      <button type="button" aria-label="팀 나누기" aria-pressed={team} onClick={onTeam}>
        <img src={teamIcon} alt="" width={28} height={28} draggable={false} />
        <span className="tier-sidebar-tip" aria-hidden="true">팀 나누기</span>
      </button>
      <button type="button" className="tier-sidebar-ingame" aria-label="인게임 정보" aria-pressed={ingame} onClick={onInGame}>
        <svg viewBox="0 0 24 24" width="28" height="28" aria-hidden="true" fill="none" stroke="currentColor"
          strokeWidth="1.5" strokeLinecap="round" strokeLinejoin="round">
          <rect x="3" y="5" width="18" height="12" rx="2" />
          <path className={ownGameLoaded ? 'is-active' : undefined} d="M12 8v6M7 9h2m-2 4h2m6-4h2m-2 4h2" />
          <path d="M9 20h6" />
          {(ownGameLoaded) && <circle className="tier-sidebar-onair" cx="20" cy="4.5" r="3" />}
        </svg>
        <span className="tier-sidebar-tip" aria-hidden="true">인게임 정보</span>
      </button>
      {live && (
        <button type="button" className="tier-sidebar-live" aria-label="실시간 픽" aria-pressed={!ingame && live.current} onClick={live.go}>
          <svg viewBox="2 2 20 20" width="28" height="28" aria-hidden="true" fill="none" stroke="currentColor"
            strokeWidth="1.5" strokeLinecap="round">
            <path d="M8.5 8.5a5 5 0 0 0 0 7m7-7a5 5 0 0 1 0 7M5.6 5.6a9 9 0 0 0 0 12.8m12.8-12.8a9 9 0 0 1 0 12.8" />
            <circle cx="12" cy="12" r="2.25" className={live.active ? 'is-active' : undefined} />
          </svg>
          <span className="tier-sidebar-tip" aria-hidden="true">실시간 픽</span>
        </button>
      )}
      {onAppNotes && <hr className="tier-sidebar-notes-rule" />}
      {onAppNotes && (
        <button type="button" className="tier-sidebar-notes" aria-label={appNotesUnread ? '패치노트 (새 소식 있음)' : '패치노트'} aria-pressed={appNotes} onClick={onAppNotes}>
          <svg viewBox="0 0 24 24" width="28" height="28" aria-hidden="true" fill="none" stroke="currentColor"
            strokeWidth="1.75" strokeLinecap="round" strokeLinejoin="round"><rect x="2.5" y="3.5" width="19" height="17" rx="3.5" /><path d="M7 10h10M7 14.5h10" />{appNotesUnread && <circle className="tier-sidebar-alert" cx="19.5" cy="4.5" r="3.25" />}</svg>
          <span className="tier-sidebar-tip" data-pinned={appNotesUnread || undefined} aria-hidden="true">{appNotesUnread ? '새 패치 소식 왔어요' : `PoroL 패치노트${appNotesVersion && ` v${appNotesVersion}`}`}</span>
        </button>
      )}
      <button type="button" className="tier-sidebar-settings" aria-label="설정" aria-pressed={!team && settings} onClick={onSettings}>
        <svg viewBox="0 0 24 24" width="24" height="24" aria-hidden="true" fill="none" stroke="currentColor"
          strokeWidth="1.75" strokeLinecap="round" strokeLinejoin="round">
          <circle cx="12" cy="12" r="3" />
          <path d="M19.4 15a1.65 1.65 0 0 0 .33 1.82l.06.06a2 2 0 1 1-2.83 2.83l-.06-.06a1.65 1.65 0 0 0-1.82-.33 1.65 1.65 0 0 0-1 1.51V21a2 2 0 1 1-4 0v-.09A1.65 1.65 0 0 0 9 19.4a1.65 1.65 0 0 0-1.82.33l-.06.06a2 2 0 1 1-2.83-2.83l.06-.06A1.65 1.65 0 0 0 4.68 15a1.65 1.65 0 0 0-1.51-1H3a2 2 0 1 1 0-4h.09A1.65 1.65 0 0 0 4.6 9a1.65 1.65 0 0 0-.33-1.82l-.06-.06a2 2 0 1 1 2.83-2.83l.06.06A1.65 1.65 0 0 0 9 4.68a1.65 1.65 0 0 0 1-1.51V3a2 2 0 1 1 4 0v.09a1.65 1.65 0 0 0 1 1.51 1.65 1.65 0 0 0 1.82-.33l.06-.06a2 2 0 1 1 2.83 2.83l-.06.06A1.65 1.65 0 0 0 19.4 9a1.65 1.65 0 0 0 1.51 1H21a2 2 0 1 1 0 4h-.09a1.65 1.65 0 0 0-1.51 1z" />
        </svg>
        <span className="tier-sidebar-tip" aria-hidden="true">설정</span>
      </button>
    </div>
  );
}
