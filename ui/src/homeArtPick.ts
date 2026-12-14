/** 홈 화면에 쓰기로 고른 일러스트. 고른 게 없으면 홈은 무작위 스킨을 쓴다. */
export type HomeArtPick = { id: number; name: string; splash: string };

const key = 'porol.homeArt';

export function loadHomeArtPick(): HomeArtPick | undefined {
  try {
    const pick = JSON.parse(window.localStorage.getItem(key) ?? 'null') as HomeArtPick | null;
    return pick && typeof pick.splash === 'string' && pick.splash ? pick : undefined;
  } catch { return undefined; }
}

export function saveHomeArtPick(pick: HomeArtPick | undefined) {
  try {
    if (pick) window.localStorage.setItem(key, JSON.stringify(pick));
    else window.localStorage.removeItem(key);
  } catch { /* 저장하지 못하면 이 화면에서만 표시된다 */ }
  preload(pick?.splash);
}

/** 고른 일러스트 한 장은 미리 받아 참조를 쥐고 있는다. 고른 게 없으면 놓는다. */
let held: HTMLImageElement | undefined;
function preload(url: string | undefined) {
  held = url ? new Image() : undefined;
  if (held && url) held.src = url;
}
preload(loadHomeArtPick()?.splash);
