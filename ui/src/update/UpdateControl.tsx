import { useLayoutEffect, useRef, useState } from 'react';
import type { Updater } from './updater';

type UpdateState =
  | { status: 'idle' }
  | { status: 'checking'; silent: boolean }
  | { status: 'latest' }
  | { status: 'available'; version: string }
  | { status: 'installing' }
  | { status: 'error'; retry: 'check' | 'install' };

function statusMessage(state: UpdateState): string {
  switch (state.status) {
    case 'idle':
      return '';
    case 'checking':
      return state.silent ? '' : '확인하는 중…';
    case 'latest':
      return '최신 버전입니다';
    case 'available':
      return `새 버전 v${state.version}이 있습니다`;
    case 'installing':
      return '내려받고 다시 시작합니다…';
    case 'error':
      return '업데이트 서버에 연결하지 못했습니다. 네트워크를 확인하고 다시 시도하세요.';
  }
}

export function UpdateControl({ updater, onInstallStart, autoInstalling }: {
  updater: Updater;
  onInstallStart?: () => boolean | void;
  autoInstalling?: boolean;
}) {
  const [manualState, setState] = useState<UpdateState>({ status: 'idle' });
  const state: UpdateState = autoInstalling ? { status: 'installing' } : manualState;
  const [version, setVersion] = useState<string>();
  const actions = useRef<{ check(): void; install(): void } | null>(null);

  useLayoutEffect(() => {
    let active = true;
    let current: UpdateState = { status: 'idle' };
    setState(current);
    setVersion(undefined);

    function transition(next: UpdateState) {
      if (!active) return;
      current = next;
      setState(next);
    }

    function checkIsSilent() {
      return current.status === 'checking' && current.silent;
    }

    async function check(silent: boolean) {
      if (!active) return;
      if (current.status === 'checking') {
        if (!silent && current.silent) transition({ status: 'checking', silent: false });
        return;
      }
      if (current.status !== 'idle' && !(current.status === 'error' && current.retry === 'check')) return;

      transition({ status: 'checking', silent });
      let update: Awaited<ReturnType<Updater['check']>>;
      try {
        update = await updater.check();
      } catch (error) {
        console.error('Update check failed', error);
        transition(checkIsSilent() ? { status: 'idle' } : { status: 'error', retry: 'check' });
        return;
      }

      transition(update
        ? { status: 'available', version: update.version }
        : { status: checkIsSilent() ? 'idle' : 'latest' });
    }

    async function install() {
      if (!active) return;
      if (current.status !== 'available' && !(current.status === 'error' && current.retry === 'install')) return;
      if (onInstallStart?.() === false) return;

      transition({ status: 'installing' });
      try {
        await updater.install();
      } catch (error) {
        if (error === 'update-install-in-progress') return;
        console.error('Update install failed', error);
        transition({ status: 'error', retry: 'install' });
      }
    }

    async function loadVersion() {
      try {
        const installedVersion = await updater.currentVersion();
        if (active) setVersion(installedVersion);
      } catch (error) {
        console.error('App version lookup failed', error);
      }
    }

    actions.current = { check: () => void check(false), install: () => void install() };

    // StrictMode cleans up its first effect before this microtask runs.
    queueMicrotask(() => {
      if (!active) return;
      void check(true);
      void loadVersion();
    });

    return () => {
      active = false;
      actions.current = null;
    };
  }, [updater, onInstallStart]);

  const checking = state.status === 'checking' && !state.silent;
  const idle = state.status === 'idle' || (state.status === 'checking' && state.silent);
  const message = statusMessage(state);

  return (
    <div className="settings-row update-control" data-status={state.status}>
      <div className="settings-text">
        <span className="settings-label">앱 버전</span>
        {version && <small className="settings-desc update-version">v{version}</small>}
        <span
          aria-live="polite"
          aria-atomic="true"
          className={message && !checking ? 'update-message' : 'update-announcement'}
        >
          {message}
        </span>
      </div>
      {(idle || checking) && (
        <button type="button" disabled={checking} onClick={() => actions.current?.check()}>
          <svg
            className="update-icon"
            viewBox="0 0 24 24"
            fill="none"
            stroke="currentColor"
            strokeWidth="1.75"
            strokeLinecap="round"
            strokeLinejoin="round"
            aria-hidden="true"
          >
            <path d="M20 4v5h-5M20 9a8 8 0 1 0-.5 7" />
          </svg>
          {checking ? '확인하는 중…' : '업데이트 확인'}
        </button>
      )}
      {state.status === 'available' && (
        <button type="button" onClick={() => actions.current?.install()}>지금 업데이트</button>
      )}
      {state.status === 'error' && (
        <button type="button" onClick={() => actions.current?.[state.retry]()}>다시 시도</button>
      )}
    </div>
  );
}
