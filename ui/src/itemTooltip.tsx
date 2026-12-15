import { Fragment, useEffect, useMemo, useState, type ReactNode } from 'react';
import { AugmentTooltip } from './Arena';
import { revealPortrait, showCachedPortrait } from './portrait';
import type { GameData, TierApi } from './api/tierApi';

const gameDataRequests = new WeakMap<TierApi, Promise<GameData>>();

export function useGameData(api: TierApi, supplied?: GameData) {
  const [attempt, setAttempt] = useState(0);
  const [result, setResult] = useState<{ api: TierApi; attempt: number; data?: GameData; failed?: boolean }>();

  useEffect(() => {
    if (supplied) {
      gameDataRequests.set(api, Promise.resolve(supplied));
      return;
    }
    let active = true;
    let request = gameDataRequests.get(api);
    if (!request) {
      request = Promise.resolve().then(() => api.gameData());
      gameDataRequests.set(api, request);
      void request.catch(() => {
        if (gameDataRequests.get(api) === request) gameDataRequests.delete(api);
      });
    }
    void request.then(
      (data) => { if (active) setResult({ api, attempt, data }); },
      () => { if (active) setResult({ api, attempt, failed: true }); },
    );
    return () => { active = false; };
  }, [api, attempt, supplied]);

  return {
    result: supplied ? { data: supplied, failed: false } : result?.api === api && result.attempt === attempt ? result : undefined,
    retry: () => setAttempt((previous) => previous + 1),
  };
}

type Item = GameData['items'][string];
type Spell = GameData['spells'][string];
type ImageAsset = { name: string; image_url: string };

const effectColors = new Map([
  ['magicdamage', 'magic'], ['scaleap', 'magic'],
  ['physicaldamage', 'physical'], ['scalead', 'physical'],
  ['truedamage', 'true'], ['healing', 'healing'], ['heal', 'healing'], ['shield', 'shield'],
]);

// Riot descriptions often end in <br><br> or empty tags, which would render as blank space.
function trimTrailingBreaks(parent: Node) {
  let last = parent.lastChild;
  while (last) {
    if (last.nodeName.toLowerCase() !== 'br') {
      trimTrailingBreaks(last);
      if (last.textContent?.trim()) return;
    }
    parent.removeChild(last);
    last = parent.lastChild;
  }
}

// Template contents stay inert. Only text and explicitly mapped React elements leave the template.
export function parseItemDescription(html: string): ReactNode {
  const template = document.createElement('template');
  template.innerHTML = html;
  trimTrailingBreaks(template.content);
  function render(node: Node, inStats: boolean, index: number): ReactNode {
    if (node.nodeType === Node.TEXT_NODE) {
      const text = node.textContent ?? '';
      return inStats ? text.split(/([+−-]?\d+(?:[.,]\d+)*%?)/).map((part, i) =>
        i % 2 ? <span key={i} className="tooltip-stat-value">{part}</span> : part) : text;
    }
    if (node.nodeType !== Node.ELEMENT_NODE) return null;
    const tag = node.nodeName.toLowerCase();
    if (tag === 'br') return <br key={index} />;
    const children = Array.from(node.childNodes, (child, i) => render(child, inStats || tag === 'stats', i));
    if (tag === 'stats') return <span className="tooltip-item-stats" key={index}>{children}</span>;
    if (tag === 'passive' || tag === 'active') return <strong key={index}>{children}</strong>;
    const color = effectColors.get(tag);
    return color ? <span key={index} data-effect={color}>{children}</span>
      : <Fragment key={index}>{children}</Fragment>;
  }
  return Array.from(template.content.childNodes, (child, i) => render(child, false, i));
}

function ItemDetails({ name, item }: { name: string; item?: Item }) {
  const html = item?.description;
  const description = useMemo(() => html && parseItemDescription(html), [html]);
  if (!item || (item.gold === undefined && !description)) {
    return <strong className="counter-tooltip-heading">{name}</strong>;
  }
  return <>
    <span className="tooltip-asset-heading">
      <img src={item.icon} alt="" width={40} height={40} loading="lazy" />
      <span><strong>{name}</strong>
        {item.gold !== undefined && <span className="tooltip-gold"><span aria-hidden="true">● </span>{item.gold.toLocaleString('ko-KR')} 골드</span>}
      </span>
    </span>
    {description && <span className="tooltip-body">{description}</span>}
  </>;
}

export function ItemTooltip({ name, item, stats, children, anchorClassName = 'build-asset', tabIndex }: {
  name: string; item?: Item; stats?: ReactNode; children: ReactNode; anchorClassName?: string; tabIndex?: number;
}) {
  return <AugmentTooltip anchorClassName={anchorClassName} tabIndex={tabIndex}
    text={<><ItemDetails name={name} item={item} />{stats}</>}>{children}</AugmentTooltip>;
}

export function SpellTooltip({ name, spell, stats, children, anchorClassName = 'build-asset', tabIndex }: {
  name: string; spell?: Spell; stats?: ReactNode; children: ReactNode; anchorClassName?: string; tabIndex?: number;
}) {
  const html = spell?.description;
  const description = useMemo(() => html && parseItemDescription(html), [html]);
  return <AugmentTooltip anchorClassName={anchorClassName} tabIndex={tabIndex} text={<>
    {spell ? <>
      <span className="tooltip-asset-heading">
        <img src={spell.icon} alt="" width={40} height={40} loading="lazy" />
        <span><strong>{name}</strong>
          {spell.cooldown && <span className="tooltip-meta">재사용 대기시간 {spell.cooldown}초</span>}
        </span>
      </span>
      {description && <span className="tooltip-body">{description}</span>}
    </> : <strong className="counter-tooltip-heading">{name}</strong>}
    {stats}
  </>}>{children}</AugmentTooltip>;
}

function spellFilename(url: string) {
  return url.split(/[?#]/, 1)[0]?.split('/').pop()?.toLowerCase();
}

export function catalogSpellIds(assets?: ImageAsset[], spells?: GameData['spells']) {
  if (assets?.length !== 2 || !spells) return undefined;
  const entries = Object.entries(spells);
  return assets.map(asset => {
    const filename = spellFilename(asset.image_url);
    // Localized names can be shared by different spells, including Mark variants.
    const matches = filename ? entries.filter(([, spell]) => spellFilename(spell.icon) === filename) : [];
    return matches.length === 1 ? Number(matches[0]?.[0]) : 0;
  });
}

export function BuildAsset({ asset, items, spells, stats, compact = false }: {
  asset: ImageAsset; items?: GameData['items']; spells?: GameData['spells']; stats?: ReactNode; compact?: boolean;
}) {
  const id = asset.image_url.match(/\/(\d+)\.(?:png|webp)(?:[?#].*)?$/i)?.[1];
  const item = items && ((id && items[id]) || Object.values(items).find(entry => entry.name === asset.name));
  const anchorClassName = compact ? 'tooltip-icon-anchor' : 'build-asset';
  const content = <img src={asset.image_url} alt={asset.name} width={compact ? 28 : 36} height={compact ? 28 : 36}
    className="tier-fade" ref={showCachedPortrait} onLoad={revealPortrait} loading="lazy" decoding="async" />;

  if (!item && spells) {
    const filename = spellFilename(asset.image_url);
    const entries = Object.values(spells);
    const spell = (filename && entries.find(entry => spellFilename(entry.icon) === filename))
      || entries.find(entry => entry.name === asset.name);
    if (spell) {
      return <SpellTooltip name={spell.name} spell={spell} stats={stats} anchorClassName={anchorClassName}>
        {content}
      </SpellTooltip>;
    }
  }
  return <ItemTooltip name={asset.name} item={item} stats={stats} anchorClassName={anchorClassName}>
    {content}
  </ItemTooltip>;
}
