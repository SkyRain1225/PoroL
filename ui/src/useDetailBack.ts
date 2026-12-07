import { useEffect, useLayoutEffect, useRef } from 'react';

export function useDetailBack(onBack: () => void) {
  const onBackRef = useRef(onBack);
  onBackRef.current = onBack;

  useEffect(() => {
    function handleMouseUp(event: MouseEvent) {
      if (event.button !== 3) return;
      event.preventDefault();
      onBackRef.current();
    }
    function blockDefault(event: MouseEvent) {
      if (event.button === 3) event.preventDefault();
    }

    window.addEventListener('mouseup', handleMouseUp);
    window.addEventListener('mousedown', blockDefault);
    return () => {
      window.removeEventListener('mouseup', handleMouseUp);
      window.removeEventListener('mousedown', blockDefault);
    };
  }, []);

  useLayoutEffect(() => {
    function onKeyDown(event: KeyboardEvent) {
      if (event.key !== 'Escape' || event.defaultPrevented || event.repeat || event.isComposing) return;
      if (event.target instanceof HTMLSelectElement && CSS.supports('selector(:open)') && event.target.matches(':open')) return;
      event.preventDefault();
      onBack();
    }

    window.addEventListener('keydown', onKeyDown);
    return () => window.removeEventListener('keydown', onKeyDown);
  }, [onBack]);
}
