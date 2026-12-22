/**
 * The connection to the user's badge.
 *
 * The app sets the clock, reads what the badge stores, and merges it: Without content of their own, the user gets what is on
 * the badge. Two different names lead to a question, patterns come from both
 * sides (baseline.ts), and with the same name on both sides, settings that were
 * changed with the buttons win. From then on a `Sync` sends all changes.
 *
 * When a Bluetooth link breaks, the app connects again and sends what is
 * missing. The user can keep editing meanwhile.
 */

import { mergePatterns, saveBaseline, settingsChanged } from "./baseline.ts";
import { film, filmId, setFilm } from "./film.ts";
import { decodeName } from "./name.ts";
import { BadgeClient, type Button, type Hello, StoredObject, type Transport } from "./protocol.ts";
import { FILM, sceneOf } from "./scenes.ts";
import { change, hasOwnName, hasUserContent, onChange, show, showing, state } from "./state.ts";
import { desiredContent, isSame, type Known, type Progress, readStored, type Stored, Sync } from "./sync.ts";

export type Connection =
  | { kind: "none" }
  | { kind: "lost" }
  /** The link broke, and the app tries to connect again. */
  | { kind: "reconnecting" }
  | { kind: "connected"; hello: Hello; progress: Progress };

/** What only the user can answer while connecting. */
export interface Questions {
  /** Whether to replace the name in the app with the one on the badge. */
  useNameFromBadge(name: Uint8Array): Promise<boolean>;
}

/** Everything that is needed to go on after the link broke. */
interface Session {
  badge: BadgeClient;
  transport: Transport;
  hello: Hello;
  /** Updated by the `Sync` of the session, so the next one knows what is missing. */
  known: Known;
}

/** Waits until the user pauses typing, because every upload rewrites the flash. */
const SYNC_DELAY_MILLIS = 700;
const RECONNECT_PAUSE_MILLIS = 1000;
const RECONNECT_MILLIS = 120_000;
const CONNECTION_LOST = "The connection was lost";

export let connection: Connection = { kind: "none" };
let active: { session: Session; sync: Sync } | null = null;

const listeners = new Set<() => void>();

/** Calls `listener` whenever `connection` changes. Returns a function that stops it. */
export function onConnection(listener: () => void): () => void {
  listeners.add(listener);
  return () => listeners.delete(listener);
}

function setConnection(next: Connection): void {
  connection = next;
  for (const listener of listeners) listener();
}

onChange(() => active?.sync.push());

/** With `showsName`, the badge switches to the name, so that its owner sees that it worked. */
export async function connect(transport: Transport, ask: Questions, showsName: boolean): Promise<void> {
  disconnect();
  const badge = new BadgeClient(transport);
  const isClosed = watchLink(badge, transport);
  try {
    const hello = await badge.hello();
    await badge.setTime(new Date());
    const stored = await readStored(badge);
    await mergeStored(stored, ask);
    if (isClosed()) throw new Error(CONNECTION_LOST);
    if (showsName) show({ name: true });
    // The badge cannot tell what it shows. Assuming that it matches leaves the
    // display alone until the user chooses something.
    startSession({ badge, transport, hello, known: showsName ? stored : { ...stored, showing } });
  } catch (error) {
    badge.close();
    throw error;
  }
}

/** Merges what the badge stores into the state of the app. Asks before it replaces the user's name. */
async function mergeStored(stored: Stored, ask: Questions): Promise<void> {
  const lines = stored.patterns.split("\n").filter((line) => line !== "");
  const patterns = hasUserContent ? mergePatterns(lines) : lines;
  const hasName = (stored.name[0] ?? 0) > 0;
  const hasSameName = isSame(stored.name, desiredContent().name);
  const isNamed = hasOwnName();
  const usesName = hasName && !hasSameName && (!isNamed || (await ask.useNameFromBadge(stored.name)));
  const pages = usesName ? decodeName(stored.name) : state.pages;
  // Someone who chose an effect or a film but no name yet keeps their choice.
  const usesSettings = usesName ? isNamed || !hasUserContent : hasSameName && settingsChanged(stored);
  if (!usesSettings) {
    change({ pages, patterns });
    return;
  }
  // The app does not read the film from the badge. If it kept its own, the
  // sync would replace the one on the badge.
  if (stored.backdrop === FILM && film && filmId(film.bytes.length, film.bytes) !== stored.film) {
    setFilm(null);
  }
  const { brightness, backdrop } = stored;
  change({ pages, patterns, brightness, backdrop: sceneOf(backdrop, lines) });
}

function startSession(session: Session): void {
  // Two connections can be in the making at once, by cable and by Bluetooth.
  active?.session.badge.close();
  endSession();
  const { badge, hello, known } = session;
  const report = (progress: Progress): void => {
    if (progress === "done") saveBaseline(known);
    setConnection({ kind: "connected", hello, progress });
  };
  const sync = new Sync(badge, known, desiredContent, SYNC_DELAY_MILLIS, report);
  active = { session, sync };
  report("waiting");
  sync.push();
}

function endSession(): void {
  active?.sync.stop();
  active = null;
}

export function disconnect(): void {
  const badge = active?.session.badge;
  endSession();
  badge?.close();
  setConnection({ kind: "none" });
}

/** Reacts when the link closes. The returned function tells whether it has. */
function watchLink(badge: BadgeClient, transport: Transport): () => boolean {
  let isClosed = false;
  transport.onClose = () => {
    isClosed = true;
    badge.failAll(new Error(CONNECTION_LOST));
    const session = active?.session;
    if (session?.badge !== badge) return;
    endSession();
    void reconnect(session);
  };
  return () => isClosed;
}

/** Connects to the same badge again. */
async function reconnect(session: Session): Promise<void> {
  const { transport } = session;
  const reconnecting: Connection = { kind: "reconnecting" };
  setConnection(reconnecting);
  // Any other value means that the user connected or disconnected meanwhile.
  const isWanted = (): boolean => connection === reconnecting;
  const deadline = Date.now() + RECONNECT_MILLIS;
  while (transport.reopen && isWanted() && Date.now() < deadline) {
    const reopened = await transport.reopen().catch(() => null);
    if (!reopened) {
      await new Promise((resolve) => setTimeout(resolve, RECONNECT_PAUSE_MILLIS));
      continue;
    }
    if (!isWanted()) {
      reopened.close();
      return;
    }
    const badge = new BadgeClient(reopened);
    const isClosed = watchLink(badge, reopened);
    try {
      const hello = await badge.hello();
      await badge.setTime(new Date());
      if (!isWanted()) {
        badge.close();
        return;
      }
      if (isClosed()) continue;
      startSession({ ...session, badge, transport: reopened, hello });
      return;
    } catch {
      badge.close();
    }
  }
  if (isWanted()) setConnection({ kind: "lost" });
}

/** Presses a button of the connected badge, if there is one. */
export async function press(button: Button): Promise<void> {
  await active?.session.badge.press(button);
}

/** The levels on the display of the connected badge, null if there is none. */
export async function screen(): Promise<Uint8Array | null> {
  return active ? await active.session.badge.screen() : null;
}

let queuedFrame: ArrayLike<number> | null = null;
let isMirroring = false;

/** Shows levels on the connected badge at once. Skips frames when they come faster than the link takes them. */
export async function mirror(levels: ArrayLike<number>): Promise<void> {
  queuedFrame = levels;
  if (isMirroring) return;
  isMirroring = true;
  try {
    while (queuedFrame && active) {
      const frame = queuedFrame;
      queuedFrame = null;
      await active.session.badge.showLive(frame);
    }
  } catch {
    // The status line tells when the connection is lost.
  }
  queuedFrame = null;
  isMirroring = false;
}

/** Uploads a firmware. The badge installs it and restarts, which ends the connection. */
export async function install(image: Uint8Array, onProgress: (share: number) => void): Promise<void> {
  if (!active) throw new Error(CONNECTION_LOST);
  const { session } = active;
  await session.badge.store(StoredObject.Firmware, image, onProgress);
  disconnect();
  session.known.showing = { name: true };
  // Over USB, the browser reports the badge when it is back.
  if (session.transport.reopen) void reconnect(session);
}
