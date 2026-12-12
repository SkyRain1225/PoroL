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
