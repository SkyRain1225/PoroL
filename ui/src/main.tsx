import { StrictMode } from 'react';
import { createRoot } from 'react-dom/client';
import { getCurrentWindow } from '@tauri-apps/api/window';
import { App } from './App';
import { mockTierApi } from './api/mockTierApi';
import { tauriTierApi } from './api/tauriTierApi';
import { SkillOverlay } from './SkillOverlay';
import 'pretendard/dist/web/variable/pretendardvariable-dynamic-subset.css';
import './styles.css';

// 앱처럼 쓰이게 우클릭 메뉴, 끌기, 드래그 선택을 막는다. 입력 칸 안의 선택은 허용한다.
const isEditable = (target: EventTarget | null) =>
  target instanceof HTMLElement &&
  (target.isContentEditable || target.closest('input, textarea') !== null);

document.addEventListener('contextmenu', (event) => event.preventDefault());
document.addEventListener('dragstart', (event) => event.preventDefault());
document.addEventListener('selectstart', (event) => {
  if (!isEditable(event.target)) event.preventDefault();
});

// 이미지 스켈레톤: 불러오기 전 img에는 CSS가 반짝이 배경을 깔고, 끝나면(성공·실패) 표시를 붙여 끈다.
// load/error는 버블링되지 않아 캡처 단계에서 받는다. 같은 img의 src가 바뀌면 다시 로딩 상태로 돌린다.
const markImage = (event: Event) => {
  if (event.target instanceof HTMLImageElement) event.target.dataset.imgReady = '';
};
document.addEventListener('load', markImage, true);
document.addEventListener('error', markImage, true);
new MutationObserver((records) => {
  for (const { target } of records) {
    if (target instanceof HTMLImageElement && !target.complete) delete target.dataset.imgReady;
  }
}).observe(document.documentElement, { subtree: true, attributes: true, attributeFilter: ['src'] });

const root = document.getElementById('root');

if (root) {
  const useTauri = '__TAURI_INTERNALS__' in window;
  const showOverlay = useTauri && getCurrentWindow().label === 'skill-overlay';
  if (showOverlay) document.documentElement.classList.add('skill-overlay-window');

  createRoot(root).render(
    <StrictMode>
      {showOverlay ? <SkillOverlay /> : <App
        api={useTauri ? tauriTierApi : mockTierApi}
        sourceLabel={useTauri ? undefined : '예시 데이터'}
      />}
    </StrictMode>,
  );
}
