import { useState } from 'react';
import { AugmentTooltip } from './Arena';
import type { GameData } from './api/tierApi';
import { ItemTooltip, SpellTooltip, parseItemDescription } from './itemTooltip';
import { portraitUrl, recoverPortrait } from './portrait';

export function championName(id: number, data?: GameData) {
  return data?.champions[id]?.name ?? `챔피언 #${id}`;
}

export function MatchChampion({ id, data, label = false }: { id: number; data?: GameData; label?: boolean }) {
  const name = championName(id, data);
  return <img className="match-champion" src={portraitUrl(id)} alt={label ? name : ''}
    width={32} height={32} loading="lazy" decoding="async" onError={recoverPortrait} />;
}

export function MatchProfileIcon({ id }: { id: number }) {
  const [failed, setFailed] = useState(false);
  const url = `https://raw.communitydragon.org/latest/plugins/rcp-be-lol-game-data/global/default/v1/profile-icons/${id}.jpg`;
  return <span className="match-profile-icon">
    {!failed && <img src={url} alt="" width={56} height={56} onError={() => setFailed(true)} />}
  </span>;
}

const assetLabels = { items: '아이템', spells: '스펠', runes: '룬' };

export function MatchAsset({ id, data, kind = 'items' }: {
  id?: number; data?: GameData; kind?: keyof typeof assetLabels;
}) {
  const asset = id ? data?.[kind][id] : undefined;
  const anchorClassName = 'match-asset';
  if (!id) return <span className="match-asset" aria-label="빈 슬롯" />;
  const name = asset?.name ?? `${assetLabels[kind]} #${id}`;
  const content = asset
    ? <img src={asset.icon} alt={name} width={24} height={24} loading="lazy" decoding="async"
        onError={({ currentTarget }) => { currentTarget.style.visibility = 'hidden'; }} />
    : <span className="build-sr-only">{name}</span>;
  if (kind === 'items') {
    return <ItemTooltip name={name} item={data?.items[id]} anchorClassName={anchorClassName}>
      {content}
    </ItemTooltip>;
  }
  if (kind === 'spells') {
    return <SpellTooltip name={name} spell={data?.spells[id]} anchorClassName={anchorClassName}>
      {content}
    </SpellTooltip>;
  }
  return <AugmentTooltip anchorClassName={anchorClassName} text={() => <>
    <strong className="counter-tooltip-heading">{name}</strong>
    {asset?.description && <span className="tooltip-body">{parseItemDescription(asset.description)}</span>}
  </>}>{content}</AugmentTooltip>;
}

const tiers: Record<string, string> = {
  IRON: '아이언', BRONZE: '브론즈', SILVER: '실버', GOLD: '골드', PLATINUM: '플래티넘',
  EMERALD: '에메랄드', DIAMOND: '다이아몬드', MASTER: '마스터', GRANDMASTER: '그랜드마스터',
  CHALLENGER: '챌린저', UNRANKED: '언랭크',
};

export const tierCrest = (tier: string) => `https://raw.communitydragon.org/latest/plugins/rcp-fe-lol-static-assets/global/default/images/ranked-mini-crests/${tier.toLowerCase()}.svg`;

export function rankName(tier: string | number | null, rank: string | number | null) {
  if (tier == null || tier === '' || tier === 'UNRANKED' || tier === 'unranked') return '언랭크';
  const name = tiers[String(tier).toUpperCase()] ?? String(tier);
  return rank ? `${name} ${rank}` : name;
}
