import { useEffect, useState } from 'react';

const GAME_DATA = 'https://raw.communitydragon.org/latest/plugins/rcp-be-lol-game-data/global';
const ASSET_PREFIX = '/lol-game-data/assets/';
type IconFile = 'items' | 'cherry-augments';
type Icon = { src: string; name: string | null };

const iconMaps = new Map<IconFile, Promise<Map<number, Icon>>>();

function loadIcons(file: IconFile) {
  let map = iconMaps.get(file);
  if (!map) {
    map = (async () => {
      const augments = file === 'cherry-augments';
      const locale = augments ? 'ko_kr' : 'default';
      const field = augments ? 'augmentSmallIconPath' : 'iconPath';
      const response = await fetch(`${GAME_DATA}/${locale}/v1/${file}.json`);
      if (!response.ok) throw new Error('아이콘 목록을 불러오지 못했습니다.');
      const list: Record<string, unknown>[] = await response.json();
      return new Map(list.flatMap((entry) => {
        const path = entry[field];
        if (typeof path !== 'string' || !path.startsWith(ASSET_PREFIX)) return [];
        return [[Number(entry.id), {
          src: `${GAME_DATA}/default/${path.slice(ASSET_PREFIX.length).toLowerCase()}`,
          name: typeof entry.nameTRA === 'string' ? entry.nameTRA : null,
        }] as const];
      }));
    })().catch(() => {
      iconMaps.delete(file);
      return new Map<number, Icon>();
    });
    iconMaps.set(file, map);
  }
  return map;
}

export function useIcons(file: IconFile, enabled: boolean) {
  const [icons, setIcons] = useState<Map<number, Icon>>();
  useEffect(() => {
    if (!enabled) return;
    let active = true;
    void loadIcons(file).then((map) => { if (active) setIcons(map); });
    return () => { active = false; };
  }, [file, enabled]);
  return icons;
}
