import { createContext, useEffect, useState } from 'react';
import { listen } from '@tauri-apps/api/event';
import { getCurrentWindow } from '@tauri-apps/api/window';
import { isTauri } from './update/updater';

export const WindowVisible = createContext(true);

export function useWindowVisible() {
  const [visible, setVisible] = useState(() => !isTauri() && !document.hidden);
  useEffect(() => {
    if (!isTauri()) {
      const update = () => setVisible(!document.hidden);
      document.addEventListener('visibilitychange', update);
      return () => document.removeEventListener('visibilitychange', update);
    }
    let active = true;
    let received = false;
    const native = getCurrentWindow();
    const listener = listen<boolean>('main-visible', ({ payload }) => {
      received = true;
      if (active) setVisible(payload);
    });
    void listener.then(async () => {
      const shown = await native.isVisible() && !await native.isMinimized();
      if (active && !received) setVisible(shown);
    }).catch(() => { if (active) setVisible(!document.hidden); });
    return () => {
      active = false;
      void listener.then(off => off()).catch(() => {});
    };
  }, []);
  useEffect(() => {
    document.documentElement.toggleAttribute('data-paused', !visible);
  }, [visible]);
  return visible;
}
