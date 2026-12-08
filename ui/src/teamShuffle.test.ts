import { getInsertionIndex, movePlayer, shuffleTeams } from './teamShuffle';
import type { TeamBoard, TeamTier } from './teamShuffle';

function check(condition: boolean, message: string) {
  if (!condition) throw new Error(message);
}

const tiers: TeamTier[] = ['challenger', 'grandmaster', 'gold', 'silver', 'iron'];
const players = tiers.map((tier, id) => ({ tier, id }));
const ids = (team: typeof players) => team.map(({ id }) => id).join(',');

const first = shuffleTeams(players, 'balanced', 0);
const last = shuffleTeams(players, 'balanced', 0.99);
check(ids(first.blue) === '0,2' && ids(first.red) === '1,3,4', 'finds a minimum-difference split');
check(ids(last.blue) === '0,3,4' && ids(last.red) === '1,2', 'can choose a different tied split and put the extra player on blue');
check(ids(players) === '0,1,2,3,4', 'leaves the roster untouched');

const random = shuffleTeams(players, 'random', 0);
check(ids(random.blue) === '0,1' && ids(random.red) === '2,3,4', 'random can select an unbalanced tier split');
const two = shuffleTeams(players.slice(0, 2), 'balanced', 0.99);
check(two.blue.length === 1 && two.red.length === 1, 'splits a two-player roster');

const board: TeamBoard = { blue: ['a', 'b', 'c', 'd', 'e'], red: ['f', 'g'], spectators: ['h', 'i'] };
const bluePlayer = { column: 'blue', playerId: 'b' } as const;
const spectator = { column: 'spectators', playerId: 'h' } as const;

const moved = movePlayer(board, bluePlayer, { column: 'red' });
check(moved.blue.join(',') === 'a,c,d,e' && moved.red.join(',') === 'f,g,b', 'appends to a team with room');
const benched = movePlayer(board, bluePlayer, { column: 'spectators' });
check(benched.blue.join(',') === 'a,c,d,e' && benched.spectators.join(',') === 'h,i,b', 'moves a team member to spectators');
const joined = movePlayer(board, spectator, { column: 'red' });
check(joined.red.join(',') === 'f,g,h' && joined.spectators.join(',') === 'i', 'moves a spectator onto a team');
const joinedEmpty = movePlayer({ ...board, red: [] }, spectator, { column: 'red' });
check(joinedEmpty.red.join(',') === 'h', 'accepts a player into an empty team');
check(movePlayer(board, spectator, { column: 'blue' }) === board, 'rejects moves into a full team');

const swapped = movePlayer(board, spectator, { column: 'blue', playerId: 'c' });
check(swapped.blue.join(',') === 'a,b,h,d,e' && swapped.spectators.join(',') === 'c,i', 'swaps a spectator into a full team');
const teamSwap = movePlayer(board, { column: 'red', playerId: 'g' }, bluePlayer);
check(teamSwap.blue.join(',') === 'a,g,c,d,e' && teamSwap.red.join(',') === 'f,b', 'swaps two team members in place');
const reordered = movePlayer(board, bluePlayer, { column: 'blue', playerId: 'e' });
check(reordered.blue.join(',') === 'a,e,c,d,b', 'swaps two positions in the same team');
check(movePlayer(board, bluePlayer, bluePlayer) === board, 'ignores dropping on the source player');
check(movePlayer(board, bluePlayer, { column: 'blue' }) === board, 'ignores empty-space drops in the same team');
check(movePlayer(board, bluePlayer, { column: 'red', playerId: 'missing' }) === board, 'ignores a stale target');
check(movePlayer(board, { column: 'red', playerId: 'b' }, { column: 'spectators' }) === board, 'ignores a stale source');
const fullBench: TeamBoard = { ...board, spectators: ['h', 'i', 'j', 'k'] };
check(movePlayer(fullBench, bluePlayer, { column: 'spectators' }) === fullBench, 'rejects a fifth spectator');
const benchSwap = movePlayer(fullBench, bluePlayer, spectator);
check(benchSwap.blue.join(',') === 'a,h,c,d,e' && benchSwap.spectators.join(',') === 'b,i,j,k', 'swaps with a full spectator list');

const inserted = movePlayer(board, bluePlayer, { column: 'red', index: 1 });
check(inserted.blue.join(',') === 'a,c,d,e' && inserted.red.join(',') === 'f,b,g', 'inserts between players in a team with room');
const intoFirst = movePlayer(board, bluePlayer, { column: 'spectators', index: 0 });
check(intoFirst.spectators.join(',') === 'b,h,i', 'inserts before the first spectator');
const movedDown = movePlayer(board, bluePlayer, { column: 'blue', index: 4 });
check(movedDown.blue.join(',') === 'a,c,d,b,e', 'shifts intervening players up in a full team');
const movedUp = movePlayer(movedDown, bluePlayer, { column: 'blue', index: 0 });
check(movedUp.blue.join(',') === 'b,a,c,d,e', 'shifts intervening players down');
const movedLast = movePlayer(fullBench, spectator, { column: 'spectators', index: 4 });
check(movedLast.spectators.join(',') === 'i,j,k,h', 'reorders a full spectator grid');
for (const index of [-1, 1, 2, 6, 2.5, NaN]) {
  check(movePlayer(board, bluePlayer, { column: 'blue', index }) === board, 'ignores adjacent or invalid gaps');
}
check(movePlayer(board, spectator, { column: 'blue', index: 2 }) === board, 'rejects insertion into a full team');
check(movePlayer(fullBench, bluePlayer, { column: 'spectators', index: 0 }) === fullBench,
  'rejects insertion into a full spectator grid');
check(board.blue.join(',') === 'a,b,c,d,e' && board.red.join(',') === 'f,g' && board.spectators.join(',') === 'h,i',
  'leaves the input board untouched');

const leftSlot = { left: 0, right: 100, top: 0, bottom: 40 };
const rightSlot = { ...leftSlot, left: 120, right: 220 };
const below = { ...leftSlot, top: 50, bottom: 110 };
const spectatorSlots = [leftSlot, rightSlot, below];
check(getInsertionIndex(spectatorSlots, 2, 25, 20) === 0, 'inserts before the first card in the row');
check(getInsertionIndex(spectatorSlots, 2, 130, 20) === 1, 'uses horizontal position within a grid row');
check(getInsertionIndex(spectatorSlots, 2, 210, 20) === 2, 'inserts after the rightmost card of the first row');
check(getInsertionIndex(spectatorSlots, 2, 15, 45) === 2, 'inserts between two rows regardless of horizontal position');
check(getInsertionIndex(spectatorSlots, 2, 25, 80) === 2, 'inserts on the second row');
check(getInsertionIndex(spectatorSlots, 2, 180, 80) === 3, 'appends in the unoccupied right cell of the final row');
check(getInsertionIndex([leftSlot, below], 1, 25, 22) === 1, 'uses the vertical midpoint in a single-column team');
check(getInsertionIndex([], 2, 180, 80) === 0, 'inserts at the start of an empty grid');
