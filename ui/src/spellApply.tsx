import { useEffect } from 'react';
import { invoke } from '@tauri-apps/api/core';

export type FlashKey = 'D' | 'F';
export type SpellRequest = { championId: number; spellIds: [number, number]; flashKey: FlashKey };
export type SpellApplyOptions = {
  flashKey: FlashKey;
  onSpellRequest: (request: SpellRequest) => void;
};

// 웹뷰를 새로 불러와도 Rust 쪽 최댓값보다 커야 한다.
let spellApplySeq = Date.now();
let spellCancellation = Promise.resolve();

export function cancelSpellApply() {
  spellCancellation = invoke<void>('cancel_spell_apply', { seq: ++spellApplySeq }).catch(() => {});
}

export function applySpellRequest(request: SpellRequest) {
  const seq = ++spellApplySeq;
  void spellCancellation.then(() => {
    if (seq === spellApplySeq) return invoke('apply_summoner_spells', { ...request, seq });
  }).catch(() => {});
}

export function SpellApplication({ championId, spellIds, options }: {
  championId: number; spellIds?: readonly number[]; options?: SpellApplyOptions;
}) {
  const { flashKey, onSpellRequest } = options ?? {};
  const [first, second] = spellIds?.length === 2 ? spellIds : [];
  useEffect(() => {
    if (!flashKey || !onSpellRequest || !first || !second || first === second
      || ![first, second].every(id => Number.isInteger(id) && id > 0)) return;
    onSpellRequest({ championId, spellIds: [first, second], flashKey });
  }, [championId, first, second, flashKey, onSpellRequest]);
  return null;
}
