import { createContext, useContext } from 'react';
import { getCurrentWindow } from '@tauri-apps/api/window';
import { isTauri } from './update/updater';

type TitleBarProps = {
  onBack?: () => void;
  crumbs?: TitleBarCrumb[];
};

export type TitleBarCrumb = string | { label: string; onClick?: () => void };

/** 상단바 새로고침 동작(상세 화면 포함). 값이 없으면 버튼이 잠긴다. */
export const RefreshContext = createContext<(() => void) | undefined>(undefined);

export function TitleBar({ onBack, crumbs = [] }: TitleBarProps) {
  const nativeWindow = isTauri();
  const refresh = useContext(RefreshContext);

  return (
    <header className="title-bar">
      <button type="button" className="title-bar-action" aria-label="뒤로" title="뒤로" disabled={!onBack} onClick={onBack}>
        <svg viewBox="0 0 16 16" aria-hidden="true">
          <path d="M13 8H3m4.5-4.5L3 8l4.5 4.5" />
        </svg>
      </button>
      <button type="button" className="title-bar-action" aria-label="새로고침" title="새로고침" disabled={!refresh} onClick={refresh}>
        <svg viewBox="0 0 16 16" aria-hidden="true">
          <path d="M13.5 8a5.5 5.5 0 1 1-1.6-3.9L13.5 5.7" />
          <path d="M13.5 2.5v3.2h-3.2" />
        </svg>
      </button>
      <div className="title-bar-drag" data-tauri-drag-region>
        {crumbs.length > 0 && (
          <div className="title-bar-crumbs">
            {crumbs.map((crumb, index) => (
              <span className="title-bar-crumb" key={index}>
                {index > 0 && <span className="title-bar-crumb-separator" aria-hidden="true">{' › '}</span>}
                {typeof crumb === 'string' ? crumb : crumb.onClick ? (
                  <button type="button" className="title-bar-crumb-link" onClick={crumb.onClick}>{crumb.label}</button>
                ) : crumb.label}
              </span>
            ))}
          </div>
        )}
      </div>
      <button type="button" className="title-bar-window" aria-label="최소화" title="최소화"
        disabled={!nativeWindow} onClick={() => void getCurrentWindow().minimize()}>
        <svg viewBox="0 0 16 16" aria-hidden="true"><path d="M3 8h10" /></svg>
      </button>
      <button type="button" className="title-bar-window title-bar-close" aria-label="닫기" title="닫기"
        disabled={!nativeWindow} onClick={() => void getCurrentWindow().close()}>
        <svg viewBox="0 0 16 16" aria-hidden="true"><path d="m4 4 8 8m0-8-8 8" /></svg>
      </button>
    </header>
  );
}
