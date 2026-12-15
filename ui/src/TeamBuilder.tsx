import { useCallback, useEffect, useLayoutEffect, useRef, useState } from 'react';
import type { PointerEvent } from 'react';
import { createPortal } from 'react-dom';
import type { TeamLobby, TeamParticipant, TierApi } from './api/tierApi';
import { getInsertionIndex, maxSpectators, maxTeamSize, movePlayer, shuffleTeams, teamTiers } from './teamShuffle';
import type { DropTarget, PlayerPosition, ShuffleMode, SlotBounds, TeamBoard, TeamColumnId, TeamTier } from './teamShuffle';

const pollInterval = 4000;
const maxPlayers = 2 * maxTeamSize;
const dragThreshold = 5;
const liftScale = 1.04;
const cardMotion = { duration: 160, easing: 'cubic-bezier(0.2, 0.7, 0.25, 1)', id: 'team-card-move' };
const shuffleWidth = 150;
const shuffleHeight = 204;
const turnTime = 180;
const gatherTime = 360;
const riffleStart = turnTime + gatherTime + 80;
const riffleTime = 470;
const dealStart = riffleStart + 2 * riffleTime + 120;
const dealStagger = 75;
const dealTravel = 360;
const revealTime = 180;
const shuffleEase = 'cubic-bezier(0.2, 0.7, 0.2, 1)';
const blueLabel = '블루 팀';
const redLabel = '레드 팀';
const modeLabels = [
  ['random', '완전 랜덤'],
  ['balanced', '티어 균형'],
] as const;

function lobbyParticipants(lobby: TeamLobby | null) {
  return lobby?.status === 'ready' ? lobby.participants : null;
}

function rosterKey(participants: TeamParticipant[]) {
  return JSON.stringify(participants.map(({ id }) => id).sort());
}

const tierCrestUrl = (tier: TeamTier) =>
  `https://raw.communitydragon.org/latest/plugins/rcp-fe-lol-static-assets/global/default/images/ranked-mini-crests/${tier}.svg`;

function TeamPlayer({ player }: {
  player: TeamParticipant;
}) {
  const profile = (
    <>
      <span className="team-player-icon">
        {player.profileIconId !== null && (
          <img
            key={player.profileIconId}
            src={`https://raw.communitydragon.org/latest/plugins/rcp-be-lol-game-data/global/default/v1/profile-icons/${player.profileIconId}.jpg`}
            alt="" width={48} height={48} decoding="async"
            onError={event => { event.currentTarget.hidden = true; }}
          />
        )}
      </span>
      <span className="team-player-name">
        <span>{player.gameName ?? '이름 확인 중'}</span>
      </span>
    </>
  );
  return (
    <div className="team-player">
      <div className="team-player-entry">{profile}</div>
      <span className="team-tier">
        <img key={player.tier} src={tierCrestUrl(player.tier)} alt="" width={20} height={20} decoding="async"
          onError={event => { event.currentTarget.hidden = true; }} />
        {teamTiers.find(([tier]) => tier === player.tier)?.[1]}
      </span>
      <div className="team-player-back" aria-hidden="true" />
    </div>
  );
}

function TeamColumn({ color, label, players, liftedId }: {
  color: TeamColumnId;
  label: string;
  players: TeamParticipant[];
  liftedId: string | undefined;
}) {
  return (
    <section className={`team-column team-column-${color}`} data-team-column={color}>
      <h2>{label}</h2>
      <div className="team-roster">
        {players.map(player => (
          <div className="team-player-slot" key={player.id} data-team-player={player.id}
            aria-hidden={liftedId === player.id ? true : undefined}
            data-team-placeholder={liftedId === player.id ? '' : undefined}>
            <TeamPlayer player={player} />
          </div>
        ))}
        {Array.from({ length: Math.max(0, maxTeamSize - players.length) }, (_, index) => (
          <div className="team-slot-empty" key={`empty-${index}`}>빈 자리</div>
        ))}
      </div>
    </section>
  );
}

interface LobbyView {
  lobby: TeamLobby | null;
  result: TeamBoard | null;
  key: string | null;
}

interface DragPreview {
  sourceId: string;
  boardKey: string;
  board: TeamBoard;
  width: number;
  height: number;
  teamsHeight: number;
}

interface DropColumn {
  column: TeamColumnId;
  element: HTMLElement;
  slots: SlotBounds[];
}

interface CardRect {
  left: number;
  top: number;
  width: number;
  height: number;
  transform?: string;
  boxShadow?: string;
}

interface CardFlip {
  previous: Map<string, CardRect>;
  landingId?: string;
  shuffle?: { result: TeamBoard; participants: ReadonlySet<string> };
}

interface LiftedCard {
  offsetX: number;
  offsetY: number;
  width: number;
  height: number;
  teamsHeight: number;
  columns: DropColumn[];
  target: DropTarget | null;
  board: TeamBoard;
}

interface DragSession {
  source: PlayerPosition;
  board: TeamBoard;
  boardKey: string;
  pointerId: number;
  capture: Element;
  x: number;
  y: number;
  grabOffset?: DOMPoint;
  lift: LiftedCard | null;
}

function getBoard(players: TeamParticipant[], result: TeamBoard | null): TeamBoard {
  if (result) return result;
  const board: TeamBoard = { blue: [], red: [], spectators: [] };
  for (const { id, teamId } of players) {
    const column = teamId === 100 ? 'blue' : teamId === 200 ? 'red' : 'spectators';
    board[column].push(id);
  }
  // Spectators fill the empty team seats, shorter team first.
  while (board.spectators.length) {
    const team = board.blue.length <= board.red.length ? board.blue : board.red;
    if (team.length >= maxPlayers / 2) break;
    team.push(board.spectators.shift()!);
  }
  return board;
}

function playerSlots(root: HTMLElement) {
  return Array.from(root.querySelectorAll<HTMLElement>('[data-team-player]'));
}

function readDropColumns(builder: HTMLElement): DropColumn[] {
  return Array.from(builder.querySelectorAll<HTMLElement>('[data-team-column]'), element => {
    const column = element.dataset.teamColumn as TeamColumnId;
    const origin = element.getBoundingClientRect();
    // Freeze the untransformed slots so inserting the placeholder can't move a hit boundary.
    const slots = playerSlots(element).map(slot => {
      const rect = slot.getBoundingClientRect();
      return {
        left: rect.left - origin.left, right: rect.right - origin.left,
        top: rect.top - origin.top, bottom: rect.bottom - origin.top,
      };
    });
    return { column, element, slots };
  });
}

function containsPoint(rect: SlotBounds, x: number, y: number) {
  return x >= rect.left && x < rect.right && y >= rect.top && y < rect.bottom;
}

function getDropTarget(session: DragSession, builder: HTMLElement): DropTarget | null {
  const { x, y, source, lift, board } = session;
  const viewport = builder.closest('.app') ?? builder;
  if (!lift || !containsPoint(viewport.getBoundingClientRect(), x, y)) return null;
  for (const { column, element, slots } of lift.columns) {
    const rect = element.getBoundingClientRect();
    if (!containsPoint(rect, x, y)) continue;
    const localX = x - rect.left;
    const localY = y - rect.top;
    const grid = column === 'spectators';
    if (column !== source.column && board[column].length >= (grid ? maxSpectators : maxTeamSize)) {
      const index = slots.findIndex(slot => containsPoint(slot, localX, localY));
      const playerId = board[column][index];
      return playerId === undefined ? null : { column, playerId };
    }
    return { column, index: getInsertionIndex(slots, grid ? 2 : 1, localX, localY) };
  }
  return null;
}

function readCardRect(slot: HTMLElement): CardRect {
  // Keep the layout rect and sampled transform separate so a new FLIP can resume even mid-tilt.
  const { left, top, width, height } = slot.getBoundingClientRect();
  const card = slot.firstElementChild!;
  const style = card.classList.contains('team-player-moving') ? getComputedStyle(card) : null;
  return {
    left, top, width, height,
    transform: style?.transform === 'none' ? undefined : style?.transform,
    boxShadow: style?.boxShadow,
  };
}

function readCardRects(builder: HTMLElement, readRect: (slot: HTMLElement) => CardRect = readCardRect) {
  return new Map(playerSlots(builder).filter(slot => !slot.hasAttribute('data-team-placeholder'))
    .map(slot => [slot.dataset.teamPlayer!, readRect(slot)]));
}

function liftedRect(x: number, y: number, lift: LiftedCard): CardRect {
  return {
    left: x - lift.offsetX * liftScale,
    top: y - lift.offsetY * liftScale,
    width: lift.width * liftScale,
    height: lift.height * liftScale,
  };
}

function positionGhost(ghost: HTMLElement | null, session: DragSession) {
  if (!ghost || !session.lift) return;
  const { left, top } = liftedRect(session.x, session.y, session.lift);
  ghost.style.transform = `translate3d(${left}px, ${top}px, 0) scale(${liftScale})`;
}

function cancelCardFlip(card: Element) {
  card.getAnimations().find(animation => animation.id === cardMotion.id)?.cancel();
  card.classList.remove('team-player-moving');
}

function playCardShuffle(
  builder: HTMLElement, slots: HTMLElement[], previous: Map<string, CardRect>, participants: ReadonlySet<string>,
  onDone?: () => void,
) {
  const table = builder.querySelector('.team-columns')!.getBoundingClientRect();
  const deckLeft = table.left + (table.width - shuffleWidth) / 2;
  const deckTop = table.top + (table.height - shuffleHeight) / 2 + 14;
  // Read all slot bounds before taking any card out of flow. Deal across each row, blue first.
  const arrivals = slots.flatMap(slot => {
    const id = slot.dataset.teamPlayer!;
    const from = previous.get(id);
    if (!from || !participants.has(id) || slot.hasAttribute('data-team-placeholder')) return [];
    return [{ from, to: slot.getBoundingClientRect(), card: slot.firstElementChild! }];
  }).sort((a, b) => a.to.top - b.to.top || a.to.left - b.to.left);

  const stops = new Set<() => void>();
  arrivals.forEach(({ from, to, card }, order) => {
    const deal = dealStart + order * dealStagger;
    // Turn face down in place before gathering, and face up again only after landing.
    const arrive = deal + dealTravel;
    const duration = arrive + revealTime;
    const dimensions = (left: number, top: number, width: number, height: number) => ({
      left: `${left - to.left}px`, top: `${top - to.top}px`, width: `${width}px`, height: `${height}px`,
    });
    const flat = (rect: CardRect, scaleX = 1): Keyframe => ({
      ...dimensions(rect.left, rect.top, rect.width, rect.height),
      transform: `rotate(0deg) scaleX(${scaleX})`, filter: 'brightness(1)',
      backgroundColor: '#192030', outlineColor: 'transparent', boxShadow: rect.boxShadow ?? 'none',
    });
    const stacked = (depth: number, shift = 0, tilt = 0): Keyframe => {
      const visibleDepth = Math.min(depth, 2);
      return {
        ...dimensions(deckLeft + shift + visibleDepth * 4, deckTop - visibleDepth * 6, shuffleWidth, shuffleHeight),
        transform: `rotate(${tilt}deg) scaleX(1)`, filter: `brightness(${1 - visibleDepth * 0.12})`,
        backgroundColor: '#1f2838', outlineColor: '#2a3549', boxShadow: '0 6px 14px #0008',
      };
    };
    const frame = (time: number, pose: Keyframe, easing = 'ease-in-out'): Keyframe => ({
      ...pose, offset: time / duration, easing, zIndex: 30 - order,
    });
    const deck = stacked(order);
    const side = order % 2 ? 1 : -1;
    const split = stacked(Math.floor(order / 2), side * shuffleWidth * 0.4, side * 5);
    const half = turnTime / 2;
    const frames = [frame(0, flat(from), 'ease-in'), frame(half, flat(from, 0), 'ease-out'),
      frame(turnTime, flat(from), shuffleEase), frame(turnTime + gatherTime, deck)];
    for (let round = 0; round < 2; round++) {
      const start = riffleStart + round * riffleTime;
      const drop = start + 180 + (arrivals.length - 1 - order) * 22;
      frames.push(frame(start, deck), frame(start + 150, split, 'linear'),
        frame(drop, split, 'ease-in'), frame(drop + 90, deck));
    }
    frames.push(frame(riffleStart + 2 * riffleTime, deck),
      frame(deal, deck, shuffleEase), frame(arrive, flat(to), 'ease-in'), frame(arrive + half, flat(to, 0), 'ease-out'),
      frame(duration, flat(to)));

    const options: KeyframeAnimationOptions = { duration, fill: 'both' };
    // Faces swap while the card is edge-on.
    const swap = (selector: string, front: number) => {
      const stops: [number, number][] = [[0, front], [half, front], [half, 1 - front], [arrive + half, 1 - front],
        [arrive + half, front], [duration, front]];
      const frames = stops.map(([time, opacity]) => ({ offset: time / duration, opacity }));
      return Array.from(card.querySelectorAll(selector), face => face.animate(frames, options));
    };

    card.classList.add('team-player-moving', 'team-player-shuffling');
    const motion = card.animate(frames, options);
    const faces = [...swap('.team-player-entry, .team-tier', 1), ...swap('.team-player-back', 0)];
    const stop = () => {
      motion.onfinish = motion.oncancel = null;
      motion.cancel();
      for (const face of faces) face.cancel();
      card.classList.remove('team-player-moving', 'team-player-shuffling');
      stops.delete(stop);
    };
    stops.add(stop);
    motion.oncancel = stop;
    motion.onfinish = () => {
      stop();
      if (!stops.size) onDone?.();
    };
  });
  if (!arrivals.length) onDone?.();
  return () => { for (const stop of stops) stop(); };
}

function playCardFlip(builder: HTMLElement, { previous, landingId, shuffle }: CardFlip, onShuffleDone?: () => void) {
  const reducedMotion = window.matchMedia('(prefers-reduced-motion: reduce)').matches;
  const slots = playerSlots(builder);
  for (const slot of slots) cancelCardFlip(slot.firstElementChild!);
  if (reducedMotion) {
    onShuffleDone?.();
    return;
  }
  if (shuffle) return playCardShuffle(builder, slots, previous, shuffle.participants, onShuffleDone);

  const moves = slots.flatMap(slot => {
    const id = slot.dataset.teamPlayer!;
    const from = previous.get(id);
    if (!from || slot.hasAttribute('data-team-placeholder')) return [];
    const to = slot.getBoundingClientRect();
    const x = from.left - to.left;
    const y = from.top - to.top;
    const landing = id === landingId;
    const scaleX = (landing || from.transform) && to.width ? from.width / to.width : 1;
    const scaleY = (landing || from.transform) && to.height ? from.height / to.height : 1;
    const moved = x !== 0 || y !== 0 || scaleX !== 1 || scaleY !== 1;
    if (!moved && !from.transform) return [];

    const first: Keyframe = {
      transform: `translate3d(${x}px, ${y}px, 0) ${from.transform ?? 'rotate(0deg)'} scale(${scaleX}, ${scaleY})`,
      boxShadow: from.boxShadow ?? (landing ? 'var(--team-lift-shadow)' : 'none'),
    };
    const last: Keyframe = { transform: 'none', boxShadow: 'none' };
    const card = slot.firstElementChild!;
    return [{ card, frames: [first, last] }];
  });

  for (const { card, frames } of moves) {
    card.classList.add('team-player-moving');
    const animation = card.animate(frames, cardMotion);
    animation.onfinish = () => {
      // A newer FLIP may have already taken over this card.
      if (!card.getAnimations().some(current => current.id === cardMotion.id)) {
        card.classList.remove('team-player-moving');
      }
    };
  }
}

export function TeamBuilder({ api, active }: { api: TierApi; active: boolean }) {
  const [view, setView] = useState<LobbyView>(() => ({
    lobby: null, result: null, key: null,
  }));
  const [failed, setFailed] = useState(false);
  const [mode, setMode] = useState<ShuffleMode>('random');
  const [copyNotice, setCopyNotice] = useState<{ key: string; message: string } | null>(null);
  const [shuffling, setShuffling] = useState(false);
  const shuffleDone = useRef<{ key: string; message: string } | null>(null);
  const [moveNotice, setMoveNotice] = useState<{ key: string; message: string } | null>(null);
  const [drag, setDrag] = useState<DragPreview | null>(null);
  const builderRef = useRef<HTMLElement>(null);
  const teamsRef = useRef<HTMLDivElement>(null);
  const ghost = useRef<HTMLDivElement | null>(null);
  const pendingFlip = useRef<CardFlip | null>(null);
  const shuffleCleanup = useRef<(() => void) | undefined>(undefined);
  const dragSession = useRef<DragSession | null>(null);
  const suppressClick = useRef(false);

  const stopShuffle = useCallback(() => {
    shuffleCleanup.current?.();
    shuffleCleanup.current = undefined;
  }, []);

  const stopDrag = useCallback(() => {
    const session = dragSession.current;
    if (!session) return;
    dragSession.current = null;
    setDrag(null);
    if (session.capture.hasPointerCapture(session.pointerId)) {
      session.capture.releasePointerCapture(session.pointerId);
    }
  }, []);

  const cancelDrag = useCallback(() => {
    stopShuffle();
    if (dragSession.current?.lift && builderRef.current) {
      pendingFlip.current = { previous: readCardRects(builderRef.current) };
    }
    stopDrag();
  }, [stopDrag, stopShuffle]);

  useEffect(() => {
    if (!active) return;
    function handleKeyDown(event: KeyboardEvent) {
      if (event.key !== 'Escape') return;
      if (dragSession.current) {
        event.preventDefault();
        event.stopPropagation();
      }
      cancelDrag();
    }
    window.addEventListener('keydown', handleKeyDown, true);
    window.addEventListener('blur', cancelDrag);
    window.addEventListener('resize', cancelDrag);
    return () => {
      window.removeEventListener('keydown', handleKeyDown, true);
      window.removeEventListener('blur', cancelDrag);
      window.removeEventListener('resize', cancelDrag);
    };
  }, [active, cancelDrag]);

  useEffect(() => {
    if (!active) return;
    let stopped = false;
    let timer: number;

    async function poll() {
      try {
        const lobby = await api.teamLobby();
        if (stopped) return;
        const participants = lobbyParticipants(lobby);
        const key = participants ? rosterKey(participants) : null;
        setView(previous => ({
          ...previous, lobby, key, result: key === previous.key ? previous.result : null,
        }));
        setFailed(false);
      } catch {
        if (!stopped) setFailed(true);
      } finally {
        if (!stopped) timer = window.setTimeout(poll, pollInterval);
      }
    }

    timer = window.setTimeout(poll, 0);
    return () => {
      stopped = true;
      window.clearTimeout(timer);
    };
  }, [active, api]);

  const roster = failed && view.lobby?.status !== 'ready' ? null : lobbyParticipants(view.lobby);
  const players = roster ?? [];
  const participants = new Map(players.map(player => [player.id, player]));
  const board = getBoard(roster ?? [], roster ? view.result : null);
  const boardKey = JSON.stringify(board);
  // Everyone seated on a team is shuffled; spectators beyond the 10 seats are not shown.
  const seated = new Set([...board.blue, ...board.red]);
  const selected = players.filter(({ id }) => seated.has(id));
  const preview = drag?.boardKey === boardKey ? drag : null;
  useLayoutEffect(() => stopShuffle, [active, boardKey, stopShuffle]);
  useLayoutEffect(() => {
    const session = dragSession.current;
    if (session && (!active || session.boardKey !== boardKey)) {
      pendingFlip.current = null;
      stopDrag();
      return;
    }
    if (session?.lift) positionGhost(ghost.current, session);
    const flip = pendingFlip.current;
    if (builderRef.current && flip && (!flip.shuffle || flip.shuffle.result === view.result)) {
      const done = () => {
        setShuffling(false);
        if (shuffleDone.current) setMoveNotice(shuffleDone.current);
        shuffleDone.current = null;
      };
      const cleanup = playCardFlip(builderRef.current, flip, flip.shuffle ? done : undefined);
      shuffleCleanup.current = flip.shuffle ? () => { cleanup?.(); setShuffling(false); } : cleanup;
    }
    pendingFlip.current = null;
  }, [active, boardKey, drag, stopDrag, view.result]);

  useEffect(() => {
    if (!copyNotice && !moveNotice) return;
    const timer = window.setTimeout(() => { setCopyNotice(null); setMoveNotice(null); }, 2500);
    return () => window.clearTimeout(timer);
  }, [copyNotice, moveNotice]);

  if (!active) return null;

  const blue = board.blue.map(id => participants.get(id)!);
  const red = board.red.map(id => participants.get(id)!);
  const canShuffle = !failed && selected.length >= 2;
  const canCopy = !failed && blue.length + red.length > 0;
  const status = failed ? '사용자 설정 방을 확인하지 못했습니다. 잠시 후 다시 확인합니다.'
    : !roster && view.lobby?.status === 'offline' ? '리그 오브 레전드 클라이언트를 실행해 주세요.'
    : !roster && view.lobby?.status === 'noLobby' ? '사용자 설정 방을 만들거나 참가해 주세요.'
    : view.lobby === null ? '사용자 설정 방을 확인 중입니다.'
    : players.length === 0 ? '사용자 설정 방에 참가자가 없습니다.'
    : selected.length < 2 ? '팀을 섞으려면 팀에 2명 이상 있어야 합니다.'
    : '';
  const nickname = ({ gameName }: TeamParticipant) => gameName || '이름 확인 중';
  const copyText = `${blueLabel}: ${blue.map(nickname).join(', ')}\n${redLabel}: ${red.map(nickname).join(', ')}`;
  const notice = shuffling ? null
    : copyNotice?.key === copyText ? copyNotice
    : moveNotice?.key === boardKey ? moveNotice : null;
  const pillText = shuffling ? '팀을 섞고 있습니다.' : notice?.message || status;
  const pillTone = failed || notice?.message.includes('못') ? 'error' : notice ? 'ok' : 'wait';

  function shuffle() {
    if (!canShuffle) return;
    stopShuffle();
    const split = shuffleTeams(selected, mode, Math.random());
    const result = {
      blue: split.blue.map(({ id }) => id),
      red: split.red.map(({ id }) => id),
      spectators: board.spectators,
    };
    const builder = builderRef.current;
    if (builder) {
      const previous = readCardRects(builder, slot => slot.firstElementChild!.getBoundingClientRect());
      for (const slot of playerSlots(builder)) cancelCardFlip(slot.firstElementChild!);
      const session = dragSession.current;
      if (session?.lift) previous.set(session.source.playerId, liftedRect(session.x, session.y, session.lift));
      pendingFlip.current = { previous, shuffle: { result, participants: seated } };
    }
    stopDrag();
    setView(previous => previous.key === view.key ? {
      ...previous, result,
    } : previous);
    setCopyNotice(null);
    const done = {
      key: JSON.stringify(getBoard(roster ?? [], result)),
      message: mode === 'balanced' ? '티어 균형에 맞춰 팀을 섞었습니다.' : '팀을 무작위로 섞었습니다.',
    };
    setMoveNotice(null);
    if (builder) {
      shuffleDone.current = done;
      setShuffling(true);
    } else {
      setMoveNotice(done);
    }
  }

  async function copy() {
    try {
      await navigator.clipboard.writeText(copyText);
      setCopyNotice({ key: copyText, message: '결과를 복사했습니다.' });
    } catch {
      setCopyNotice({ key: copyText, message: '결과를 복사하지 못했습니다.' });
    }
  }

  function startDrag(event: PointerEvent<HTMLElement>) {
    if (!event.isPrimary || event.button !== 0 || dragSession.current) return;
    suppressClick.current = false;
    const element = event.target;
    if (event.pointerType !== 'mouse' || !(element instanceof Element)
      || element.closest('button')) return;
    const slot = element.closest<HTMLElement>('[data-team-player]');
    const column = slot?.closest<HTMLElement>('[data-team-column]');
    if (!slot || !column) return;
    stopShuffle();
    const { left, top, transform } = readCardRect(slot);
    const grabOffset = transform
      ? new DOMPoint(event.clientX - left, event.clientY - top)
        .matrixTransform(new DOMMatrixReadOnly(transform).inverse())
      : undefined;
    element.setPointerCapture(event.pointerId);
    dragSession.current = {
      source: { column: column.dataset.teamColumn as TeamColumnId, playerId: slot.dataset.teamPlayer! },
      board, boardKey,
      pointerId: event.pointerId,
      capture: element,
      x: event.clientX,
      y: event.clientY,
      grabOffset,
      lift: null,
    };
  }

  function updateDrag(event: PointerEvent<HTMLElement>) {
    const session = dragSession.current;
    if (!session || session.pointerId !== event.pointerId) return;
    const builder = event.currentTarget;
    const pickingUp = session.lift === null;
    if (!session.lift) {
      if (Math.hypot(event.clientX - session.x, event.clientY - session.y) < dragThreshold) return;
      const slot = session.capture.closest<HTMLElement>('[data-team-player]');
      if (!slot) return;
      const { left, top, width, height } = slot.getBoundingClientRect();
      session.lift = {
        offsetX: session.grabOffset?.x ?? session.x - left,
        offsetY: session.grabOffset?.y ?? session.y - top,
        width, height,
        teamsHeight: teamsRef.current!.getBoundingClientRect().height,
        columns: readDropColumns(builder), target: null, board: session.board,
      };
      // Keep capture on a node that stays mounted when the source changes columns.
      builder.setPointerCapture(event.pointerId);
      session.capture = builder;
      suppressClick.current = true;
    }
    const lift = session.lift;
    session.x = event.clientX;
    session.y = event.clientY;
    positionGhost(ghost.current, session);
    const target = getDropTarget(session, builder);
    if (!pickingUp && lift.target?.column === target?.column
      && lift.target?.playerId === target?.playerId && lift.target?.index === target?.index) return;
    const nextBoard = target ? movePlayer(session.board, session.source, target) : session.board;
    lift.target = target;
    if (!pickingUp && nextBoard === lift.board) return;
    lift.board = nextBoard;
    pendingFlip.current = { previous: readCardRects(builder) };
    setDrag({
      sourceId: session.source.playerId, boardKey, board: nextBoard,
      width: lift.width, height: lift.height, teamsHeight: lift.teamsHeight,
    });
  }

  function finishDrag(event: PointerEvent<HTMLElement>) {
    const session = dragSession.current;
    if (!session || session.pointerId !== event.pointerId) return;
    const { source, lift } = session;
    if (lift) {
      const previous = readCardRects(event.currentTarget);
      previous.set(source.playerId, liftedRect(event.clientX, event.clientY, lift));
      pendingFlip.current = { previous, landingId: source.playerId };
    }
    stopDrag();
    if (!lift?.target || lift.board === session.board) return;
    const { board: result } = lift;
    setView(previous => {
      const currentBoard = getBoard(lobbyParticipants(previous.lobby) ?? [], previous.result);
      if (previous.key !== view.key || JSON.stringify(currentBoard) !== boardKey) return previous;
      return { ...previous, result };
    });
    setCopyNotice(null);
    setMoveNotice({ key: JSON.stringify(getBoard(roster ?? [], result)), message: '플레이어를 옮겼습니다.' });
  }

  function cancelPointerDrag(event: PointerEvent<HTMLElement>) {
    if (event.pointerId === dragSession.current?.pointerId) cancelDrag();
  }

  const displayBoard = preview?.board ?? board;
  const liftedPlayer = preview && participants.get(preview.sourceId);
  const renderPlayers = (column: TeamColumnId) => displayBoard[column].map(id => participants.get(id)!);

  return (
    <section className="team-builder" ref={builderRef} aria-labelledby="team-builder-heading"
      data-team-dragging={preview ? '' : undefined}
      onPointerDown={startDrag} onPointerMove={updateDrag} onPointerUp={finishDrag}
      onPointerCancel={cancelPointerDrag}
      onLostPointerCapture={event => {
        if (event.target === dragSession.current?.capture) cancelPointerDrag(event);
      }}
      onDragStart={event => { if (dragSession.current) event.preventDefault(); }}
      onClickCapture={event => {
        if (event.detail > 0 && suppressClick.current) {
          event.preventDefault();
          event.stopPropagation();
        }
      }}>
      <header className="tier-toolbar team-builder-header">
        <h1 id="team-builder-heading" className="build-sr-only">팀 나누기</h1>
        <div className="lane-picker aram-tabs team-modes" role="group" aria-label="팀 섞기 방식">
          {modeLabels.map(([id, label]) => (
            <button key={id} type="button" aria-pressed={mode === id} onClick={() => setMode(id)}>{label}</button>
          ))}
        </div>
        <div className="team-builder-summary">
          <button type="button" className="team-action team-shuffle" disabled={!canShuffle}
            aria-describedby={!canShuffle ? 'team-builder-status' : undefined} onClick={shuffle}>
            팀 섞기
          </button>
          <button type="button" className="team-action" disabled={!canCopy} onClick={() => void copy()}>
            결과 복사
          </button>
        </div>
      </header>
      <div className="team-columns" ref={teamsRef} style={{ minHeight: preview?.teamsHeight }}>
        <TeamColumn color="blue" label={blueLabel} players={renderPlayers('blue')} liftedId={preview?.sourceId} />
        <TeamColumn color="red" label={redLabel} players={renderPlayers('red')} liftedId={preview?.sourceId} />
      </div>
      <p id="team-builder-status" className="team-builder-status" role="status">{pillText && <span key={pillText} className="team-builder-pill" data-tone={pillTone}>{pillText}</span>}</p>
      {preview && liftedPlayer && createPortal(
        <div className="team-player-ghost" aria-hidden="true"
          ref={element => {
            ghost.current = element;
            if (element) element.inert = true;
          }}
          style={{ width: preview.width, height: preview.height }}>
          <TeamPlayer player={liftedPlayer} />
        </div>,
        document.body,
      )}
    </section>
  );
}
