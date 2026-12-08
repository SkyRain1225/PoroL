export const teamTiers = [
  ['unranked', '언랭크'],
  ['iron', '아이언'],
  ['bronze', '브론즈'],
  ['silver', '실버'],
  ['gold', '골드'],
  ['platinum', '플래티넘'],
  ['emerald', '에메랄드'],
  ['diamond', '다이아몬드'],
  ['master', '마스터'],
  ['grandmaster', '그랜드마스터'],
  ['challenger', '챌린저'],
] as const;

export type TeamTier = (typeof teamTiers)[number][0];
export type ShuffleMode = 'balanced' | 'random';

export interface TeamSplit<T> {
  blue: T[];
  red: T[];
}

export interface TeamBoard extends TeamSplit<string> {
  spectators: string[];
}

export type TeamColumnId = keyof TeamBoard;

export interface PlayerPosition {
  column: TeamColumnId;
  playerId: string;
}

export type DropTarget = { column: TeamColumnId } & (
  { index: number; playerId?: never } | { index?: never; playerId?: string }
);

export const maxTeamSize = 5;
export const maxSpectators = 4;

export interface SlotBounds {
  left: number;
  right: number;
  top: number;
  bottom: number;
}

export function getInsertionIndex(slots: readonly SlotBounds[], columns: 1 | 2, x: number, y: number): number {
  if (columns === 1) {
    const index = slots.findIndex(slot => y < (slot.top + slot.bottom) / 2);
    return index < 0 ? slots.length : index;
  }

  for (let start = 0; start < slots.length; start += columns) {
    const first = slots[start]!;
    const end = Math.min(start + columns, slots.length);
    if (y < first.top) return start;
    if (y >= slots[end - 1]!.bottom) continue;
    for (let index = start; index < end; index++) {
      const slot = slots[index]!;
      if (x < (slot.left + slot.right) / 2) return index;
    }
    return end;
  }
  return slots.length;
}

export function movePlayer(board: TeamBoard, source: PlayerPosition, target: DropTarget): TeamBoard {
  const from = board[source.column];
  const to = board[target.column];
  const sourceIndex = from.indexOf(source.playerId);
  const sameColumn = source.column === target.column;
  if (sourceIndex < 0 || source.playerId === target.playerId) return board;

  if (target.playerId !== undefined) {
    const targetIndex = to.indexOf(target.playerId);
    if (targetIndex < 0) return board;
    const nextFrom = [...from];
    const nextTo = sameColumn ? nextFrom : [...to];
    nextFrom[sourceIndex] = target.playerId;
    nextTo[targetIndex] = source.playerId;
    return { ...board, [source.column]: nextFrom, [target.column]: nextTo };
  }

  const capacity = target.column === 'spectators' ? maxSpectators : maxTeamSize;
  if (!sameColumn && to.length >= capacity) return board;
  if (sameColumn && target.index === undefined) return board;

  const nextFrom = from.filter(id => id !== source.playerId);
  const nextTo = sameColumn ? nextFrom : [...to];
  // The index is a gap in the original roster, before the source is removed.
  const gap = target.index ?? to.length;
  if (!Number.isInteger(gap) || gap < 0 || gap > to.length) return board;
  const index = sameColumn && sourceIndex < gap ? gap - 1 : gap;
  if (sameColumn && index === sourceIndex) return board;
  nextTo.splice(index, 0, source.playerId);
  return {
    ...board,
    [source.column]: nextFrom,
    [target.column]: nextTo,
  };
}

export function shuffleTeams<T extends { tier: TeamTier }>(
  players: readonly T[],
  mode: ShuffleMode,
  random: number,
): TeamSplit<T> {
  const size = Math.floor(players.length / 2);
  const scores = players.map(({ tier }) => teamTiers.findIndex(([id]) => id === tier));
  const total = scores.reduce((sum, score) => sum + score, 0);
  const chosen: number[] = [];
  let bestDifference = Infinity;
  let candidates: number[][] = [];

  function visit(start: number, sum: number) {
    const remaining = size - chosen.length;
    if (remaining === 0) {
      const difference = mode === 'balanced' ? Math.abs(total - 2 * sum) : 0;
      if (difference < bestDifference) {
        bestDifference = difference;
        candidates = [];
      }
      if (difference === bestDifference) candidates.push([...chosen]);
      return;
    }
    for (let index = start; index <= players.length - remaining; index++) {
      chosen.push(index);
      visit(index + 1, sum + scores[index]!);
      chosen.pop();
    }
  }

  visit(0, 0);
  // With an odd roster, either side can receive the extra player.
  const orientations = players.length % 2 === 0 ? 1 : 2;
  const index = Math.floor(random * candidates.length * orientations);
  const selected = new Set(candidates[index % candidates.length]);
  const blue = players.filter((_, i) => selected.has(i));
  const red = players.filter((_, i) => !selected.has(i));
  return index < candidates.length ? { blue, red } : { blue: red, red: blue };
}
