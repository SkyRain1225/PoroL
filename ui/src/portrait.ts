import type { SyntheticEvent } from 'react';
import { isTauri } from './update/updater';

const localPortraitBase = 'http://portrait.localhost/';

function communityPortraitUrl(id: string | number) {
  return `https://cdn.communitydragon.org/latest/champion/${id}/square`;
}

export function portraitUrl(id: number): string {
  return isTauri()
    ? `${localPortraitBase}${id}?v=2`
    : communityPortraitUrl(id);
}

export function recoverPortrait({ currentTarget }: SyntheticEvent<HTMLImageElement>) {
  const src = currentTarget.src;
  if (src.startsWith(localPortraitBase)) {
    currentTarget.src = communityPortraitUrl(src.slice(localPortraitBase.length).split('?')[0] ?? '');
  } else {
    currentTarget.style.visibility = 'hidden';
  }
}

// 사진이 다 받아진 뒤에 부드럽게 나타나게 한다.
export function revealPortrait({ currentTarget }: SyntheticEvent<HTMLImageElement>) {
  currentTarget.dataset.loaded = '';
}

// 이미 받아 둔(캐시된) 사진은 효과 없이 바로 보여 준다.
export function showCachedPortrait(image: HTMLImageElement | null) {
  if (image?.complete && image.naturalWidth > 0) image.dataset.loaded = '';
}
