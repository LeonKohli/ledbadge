/**
 * Moves the locks of the fur: a hand drags them along, and they lie down again. As in the hair of games
 * (TressFX), each piece of a lock springs back to its place, keeps its length, and bends only so far from the
 * piece before it. Lengths are centimetres.
 */

export interface Vector {
  x: number;
  y: number;
  z: number;
}

/** A turn, as a quaternion. */
interface Turn extends Vector {
  w: number;
}

/** A place on a lock that moves. */
interface Joint extends Vector {
  /** Where it is at rest, and where it was a step ago. */
  rest: Vector;
  before: Vector;
  /** From the joint before it, or from the root, at rest. */
  piece: Vector;
  /** How this piece has turned since. */
  turn: Turn;
  /** How far out of each solid it stays, where 1 is on its surface. Some lie deeper at rest. */
  levels: number[];
}

interface Lock {
  root: Vector;
  joints: Joint[];
  /** How well the hand holds it. Neighbours differ, or the fur would move like a sheet. */
  hold: number;
  isMoving: boolean;
  /** Those that grow next to it. */
  neighbours: Lock[];
  /** Its part of `Groom.places`. */
  places: Float32Array;
}

const STEP_SECONDS = 1 / 60;
/** After a longer pause, the fur goes on from here instead of catching up. */
const MAX_STEPS = 3;
const STIFFNESS = 24;
const DAMPING = 10;
/** How far around it and how deep the hand takes hold of the fur. */
const REACH = 2.2;
const DEPTH = 2.4;
/** The hand moves at most this far at once, so that a fast one skips nothing. */
const HAND_STEP = 0.3;
/** How far each piece bends from the one before it, as an angle. The first one is rooted in the skin. */
const BENDS = [0.6, 0.25, 0.2];
/** The hand drags the tips more than what lies below them. */
const DRAG = [0.35, 0.7, 1];
/** How far apart neighbouring locks grow, and how much they take each other along. */
const NEAR = 1.5;
const RUB = 0.25;
/** Nobody sees less than this. */
const STILL = 0.006;
const STILL_STEP = 0.001;
/** The body and the feet are egg-shaped: their middles, and half their widths, depths and heights. */
const SOLIDS = [
  { middle: { x: 0, y: 0, z: 0 }, size: { x: 5.25, y: 4.7, z: 5.6 } },
  { middle: { x: -2.3, y: -2.9, z: -6.95 }, size: { x: 1.75, y: 2.6, z: 1.45 } },
  { middle: { x: 2.3, y: -2.9, z: -6.95 }, size: { x: 1.75, y: 2.6, z: 1.45 } },
];

const distance = (a: Vector, b: Vector): number => Math.hypot(a.x - b.x, a.y - b.y, a.z - b.z);
const levelOf = (at: Vector, { middle, size }: (typeof SOLIDS)[number]): number =>
  Math.hypot((at.x - middle.x) / size.x, (at.y - middle.y) / size.y, (at.z - middle.z) / size.z);
const minus = (a: Vector, b: Vector): Vector => ({ x: a.x - b.x, y: a.y - b.y, z: a.z - b.z });
export const dot = (a: Vector, b: Vector): number => a.x * b.x + a.y * b.y + a.z * b.z;
const cross = (a: Vector, b: Vector): Vector => ({
  x: a.y * b.z - a.z * b.y,
  y: a.z * b.x - a.x * b.z,
  z: a.x * b.y - a.y * b.x,
});
/** For a root and three joints, see `Groom.places`. */
const NUMBERS = 4 * 8;
const NO_TURN: Turn = { x: 0, y: 0, z: 0, w: 1 };
const copy = ({ x, y, z }: Vector): Vector => ({ x, y, z });

export class Groom {
  /** Eight numbers for each root and joint: where it is, how far from its place at rest, and its turn. */
  readonly places: Float32Array<ArrayBuffer>;
  readonly #locks: Lock[];
  #hand: Vector | null = null;
  #backlog = 0;

  /** Each lock is its root and the joints after it. */
  constructor(locks: Vector[][]) {
    this.places = new Float32Array(locks.length * NUMBERS);
    this.#locks = locks.map(([root = { x: 0, y: 0, z: 0 }, ...places], i) => ({
      root,
      joints: places.map((rest, j) => ({
        ...rest,
        rest,
        before: rest,
        piece: minus(rest, places[j - 1] ?? root),
        turn: NO_TURN,
        levels: SOLIDS.map((solid) => Math.min(levelOf(rest, solid), 1)),
      })),
      hold: 0.85 + 0.15 * Math.sin(i * 12.9898),
      isMoving: false,
      neighbours: [],
      places: this.places.subarray(i * NUMBERS, (i + 1) * NUMBERS),
    }));
    for (const lock of this.#locks) {
      const { root } = lock;
      const far = (other: Lock): number => distance(root, other.root);
      // Most locks are far away, so one direction rules them out at little cost.
      const near = this.#locks.filter(
        (other) => Math.abs(other.root.x - root.x) < NEAR && other !== lock && far(other) < NEAR,
      );
      lock.neighbours = near.sort((a, b) => far(a) - far(b)).slice(0, 6);
      write(lock);
    }
  }

  /** Moves the hand, which strokes the fur on its way. Without a place, it lets go. */
  stroke(to: Vector | null): void {
    const from = this.#hand;
    this.#hand = to;
    if (!from || !to) return;
    const steps = Math.ceil(distance(from, to) / HAND_STEP);
    const by = { x: (to.x - from.x) / steps, y: (to.y - from.y) / steps, z: (to.z - from.z) / steps };
    for (let i = 1; i <= steps; i++) {
      const hand = { x: from.x + by.x * i, y: from.y + by.y * i, z: from.z + by.z * i };
      for (const lock of this.#locks) carry(lock, hand, by);
    }
  }

  /** Lets time pass, and tells whether something still moves. */
  step(seconds: number): boolean {
    this.#backlog = Math.min(this.#backlog + seconds, MAX_STEPS * STEP_SECONDS);
    for (; this.#backlog >= STEP_SECONDS; this.#backlog -= STEP_SECONDS) {
      const moving = this.#locks.filter((lock) => lock.isMoving);
      for (const lock of moving) relax(lock);
      for (const lock of moving) rub(lock);
      for (const lock of moving) {
        constrain(lock);
        settle(lock);
        write(lock);
      }
    }
    return this.#locks.some((lock) => lock.isMoving);
  }
}

function write({ root, joints, places }: Lock): void {
  places.set([root.x, root.y, root.z, 0, 0, 0, 0, 1]);
  joints.forEach((joint, i) => {
    const { x, y, z, rest, turn } = joint;
    places.set([x, y, z, distance(joint, rest), turn.x, turn.y, turn.z, turn.w], (i + 1) * 8);
  });
}

function carry(lock: Lock, hand: Vector, by: Vector): void {
  let isHeld = false;
  lock.joints.forEach((joint, i) => {
    // The camera looks along y, so the hand reaches what is seen around it.
    const beside = Math.hypot(joint.x - hand.x, joint.z - hand.z) / REACH;
    const below = Math.max((joint.y - hand.y) / DEPTH, 0);
    if (beside >= 1 || below >= 1) return;
    const drag = (1 - beside ** 2) ** 2 * (1 - below ** 2) * lock.hold * (DRAG[i] ?? 1);
    // Along itself, hair cannot be pushed: the hand glides over it.
    const piece = minus(joint, lock.joints[i - 1] ?? lock.root);
    const along = dot(by, piece) / Math.max(dot(piece, piece), 1e-6);
    joint.x += (by.x - piece.x * along) * drag;
    joint.y += (by.y - piece.y * along) * drag;
    joint.z += (by.z - piece.z * along) * drag;
    isHeld = true;
  });
  if (!isHeld) return;
  constrain(lock);
  // The hand holds what it moves, so nothing flies off.
  for (const joint of lock.joints) joint.before = copy(joint);
  lock.isMoving = true;
  write(lock);
}

function relax(lock: Lock): void {
  const next = (at: number, before: number, rest: number): number => {
    const speed = (at - before) / STEP_SECONDS;
    return at + (speed + (STIFFNESS * (rest - at) - DAMPING * speed) * STEP_SECONDS) * STEP_SECONDS;
  };
  for (const joint of lock.joints) {
    const { x, y, z, before, rest } = joint;
    joint.x = next(x, before.x, rest.x);
    joint.y = next(y, before.y, rest.y);
    joint.z = next(z, before.z, rest.z);
    joint.before = { x, y, z };
  }
}

/** Lays a lock that has almost come to rest in its place. */
function settle(lock: Lock): void {
  lock.isMoving = lock.joints.some(
    (joint) => distance(joint, joint.rest) > STILL || distance(joint, joint.before) > STILL_STEP,
  );
  if (lock.isMoving) return;
  for (const joint of lock.joints) Object.assign(joint, joint.rest, { before: joint.rest, turn: NO_TURN });
}

/** Hairs rub on each other, so neighbours lean the same way. */
function rub({ joints, neighbours }: Lock): void {
  joints.forEach((joint, i) => {
    const pull = { x: 0, y: 0, z: 0 };
    for (const { joints: others } of neighbours) {
      const other = others[i];
      if (!other) continue;
      pull.x += other.x - other.rest.x - joint.x + joint.rest.x;
      pull.y += other.y - other.rest.y - joint.y + joint.rest.y;
      pull.z += other.z - other.rest.z - joint.z + joint.rest.z;
    }
    const share = RUB / Math.max(neighbours.length, 1);
    joint.x += pull.x * share;
    joint.y += pull.y * share;
    joint.z += pull.z * share;
  });
}

/** The turn that takes the direction of `a` to the direction of `b`. */
function turnBetween(a: Vector, b: Vector): Turn {
  const { x, y, z } = cross(a, b);
  const w = Math.sqrt(dot(a, a) * dot(b, b)) + dot(a, b);
  const size = Math.max(Math.hypot(x, y, z, w), 1e-6);
  return { x: x / size, y: y / size, z: z / size, w: w / size };
}

function rotate(v: Vector, turn: Turn): Vector {
  const once = cross(turn, v);
  const twice = cross(turn, once);
  return {
    x: v.x + 2 * (turn.w * once.x + twice.x),
    y: v.y + 2 * (turn.w * once.y + twice.y),
    z: v.z + 2 * (turn.w * once.z + twice.z),
  };
}

/** Hair bends in an arc instead of folding, keeps its length, and stays out of the body and the feet. */
function constrain({ root, joints }: Lock): void {
  let parent = root;
  let turn = NO_TURN;
  joints.forEach((joint, i) => {
    const straight = rotate(joint.piece, turn);
    let piece = minus(joint, parent);
    const length = Math.sqrt(dot(straight, straight));
    const angle = Math.acos(
      Math.min(dot(straight, piece) / Math.max(length * Math.sqrt(dot(piece, piece)), 1e-6), 1),
    );
    const share = Math.min((BENDS[i] ?? 0) / Math.max(angle, 1e-6), 1);
    if (share < 1) {
      const { x, y, z } = turnBetween(straight, piece);
      const sine = Math.sin((angle * share) / 2) / Math.max(Math.hypot(x, y, z), 1e-6);
      const bend = { x: x * sine, y: y * sine, z: z * sine, w: Math.cos((angle * share) / 2) };
      piece = rotate(straight, bend);
    }
    const stretch = length / Math.max(Math.sqrt(dot(piece, piece)), 1e-6);
    joint.x = parent.x + piece.x * stretch;
    joint.y = parent.y + piece.y * stretch;
    joint.z = parent.z + piece.z * stretch;
    SOLIDS.forEach((solid, k) => {
      const { middle } = solid;
      const out = (joint.levels[k] ?? 0) / Math.max(levelOf(joint, solid), 1e-6);
      if (out <= 1) return;
      joint.x = middle.x + (joint.x - middle.x) * out;
      joint.y = middle.y + (joint.y - middle.y) * out;
      joint.z = middle.z + (joint.z - middle.z) * out;
    });
    turn = turnBetween(joint.piece, minus(joint, parent));
    joint.turn = turn;
    parent = joint;
  });
}
