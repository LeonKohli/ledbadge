/**
 * Brings a badge to the user's state. A `Sync` compares the content that the
 * badge should have with what is known to be on it, and sends the difference.
 * What the buttons of the badge change is read in device.ts.
 */

import { film, filmId } from "./film.ts";
import { encodeName, type Page } from "./name.ts";
import { type BadgeClient, Command, RefusedError, StoredObject } from "./protocol.ts";
import { FILM } from "./scenes.ts";
import { type Showing, showing, state } from "./state.ts";

/** The state a badge should have. */
export interface Content {
  /** Null if the pages are too long. The badge then keeps the name it has. */
  name: Uint8Array | null;
  /** Lines, as the badge stores them. */
  patterns: string;
  brightness: number;
  /** Number of a scene, see scenes.ts. */
  backdrop: number;
  showing: Showing;
  /** Null while it is not in use, so that it is not uploaded for nothing. */
  film: Uint8Array | null;
}

/** What a badge stores. The film is only identified, because reading all of it takes long. */
export interface Stored {
  name: Uint8Array;
  patterns: string;
  brightness: number;
  backdrop: number;
  /** See `filmId`. */
  film: string;
}

/** What is known about a badge. What is missing here gets sent. */
export type Known = Partial<Stored & { showing: Showing }>;

/** A number is the uploaded share of a film, 0 to 1. */
export type Progress = "waiting" | "done" | number | Error;

/** The content for a badge with the user's current state. The preview passes the pages in another order. */
export function desiredContent(pages: readonly Page[] = state.pages): Content {
  const { backdrop } = state;
  const usesFilm = backdrop === FILM || ("scene" in showing && showing.scene === FILM);
  return {
    name: encodeIfFits(pages),
    patterns: state.patterns.join("\n"),
    brightness: state.brightness,
    backdrop: typeof backdrop === "number" ? backdrop : state.patterns.indexOf(backdrop ?? "") + 1,
    showing,
    film: usesFilm ? (film?.bytes ?? null) : null,
  };
}

export function encodeIfFits(pages: readonly Page[]): Uint8Array | null {
  try {
    return encodeName(pages);
  } catch {
    // The view of the name shows the error.
    return null;
  }
}

export async function readStored(badge: BadgeClient): Promise<Stored> {
  const name = await badge.read(StoredObject.Name);
  const patterns = new TextDecoder().decode(await badge.read(StoredObject.Patterns));
  const settings = await badge.settings();
  const { length, data } = await badge.peek(StoredObject.Film);
  return { name, patterns, ...settings, film: filmId(length, data) };
}

/** Switches the display. An invalid pattern changes nothing. */
export async function showOnBadge(badge: BadgeClient, what: Showing): Promise<void> {
  if ("scene" in what) await badge.request(Command.Scene, Uint8Array.of(what.scene));
  else if ("app" in what) await badge.request(Command.Open, Uint8Array.of(what.app));
  // An empty formula goes back to the name.
  else await badge.tryFormula("pattern" in what ? what.pattern : "");
}

const RETRY_MILLIS = 2000;

/** Brings a badge to the desired content and sends only what differs. */
export class Sync {
  #badge: BadgeClient;
  #known: Known;
  #desired: () => Content;
  #delay: number;
  #onProgress: (progress: Progress) => void;
  #timer: ReturnType<typeof setTimeout> | undefined;
  #isRunning = false;
  #runAgain = false;
  /** The film that is being uploaded. Clearing it cancels the upload. */
  #uploading: Uint8Array | null = null;
  #isStopped = false;

  /**
   * Keeps `known` up to date, so that another `Sync` can go on with it after
   * the connection broke. Waits for `delay` milliseconds without a change
   * before it sends what takes long.
   */
  constructor(
    badge: BadgeClient,
    known: Known,
    desired: () => Content,
    delay: number,
    onProgress: (progress: Progress) => void,
  ) {
    this.#badge = badge;
    this.#known = known;
    this.#desired = desired;
    this.#delay = delay;
    this.#onProgress = onProgress;
  }

  /** To be called whenever the desired content may have changed. */
  push(): void {
    const { name, patterns, film } = this.#desired();
    const takesLong =
      (name && !isSame(name, this.#known.name)) ||
      patterns !== this.#known.patterns ||
      (film && filmId(film.length, film) !== this.#known.film);
    if (takesLong) this.#onProgress("waiting");
    this.#schedule(takesLong ? this.#delay : 0);
  }

  stop(): void {
    this.#isStopped = true;
    clearTimeout(this.#timer);
    this.#onProgress = () => {};
  }

  #schedule(delay: number): void {
    clearTimeout(this.#timer);
    this.#timer = setTimeout(() => {
      this.#timer = undefined;
      void this.#run();
    }, delay);
  }

  async #run(): Promise<void> {
    if (this.#isRunning) {
      this.#runAgain = true;
      if (this.#desired().film !== this.#uploading) this.#uploading = null;
      return;
    }
    this.#isRunning = true;
    try {
      do {
        this.#runAgain = false;
        await this.#send(this.#desired());
      } while (this.#runAgain);
      this.#onProgress("done");
      // Something changed during the run and waits for its turn.
      if (this.#timer !== undefined) this.#onProgress("waiting");
    } catch (error) {
      this.#onProgress(error instanceof Error ? error : new Error(String(error)));
      // An answer got lost, so an object may be incomplete. After a refusal the
      // same request would only be refused again.
      if (!(error instanceof RefusedError || this.#isStopped)) this.#schedule(RETRY_MILLIS);
    } finally {
      this.#isRunning = false;
    }
  }

  /**
   * A broken upload can leave the object on the badge empty. Each one is
   * therefore unknown from the first packet to the last. The badge also shows an
   * object as soon as it is complete.
   */
  async #send(desired: Content): Promise<void> {
    const known = this.#known;
    if (desired.name && !isSame(desired.name, known.name)) {
      this.#onProgress("waiting");
      delete known.name;
      await this.#badge.store(StoredObject.Name, desired.name);
      known.name = desired.name;
      known.showing = "name" in desired.showing ? desired.showing : { name: true };
    }
    if (desired.film && filmId(desired.film.length, desired.film) !== known.film) {
      if (!(await this.#sendFilm(desired.film))) return;
      delete known.showing;
    }
    if (desired.patterns !== known.patterns) {
      this.#onProgress("waiting");
      delete known.patterns;
      await this.#badge.store(StoredObject.Patterns, new TextEncoder().encode(desired.patterns));
      known.patterns = desired.patterns;
      delete known.showing;
    }
    if (desired.brightness !== known.brightness || desired.backdrop !== known.backdrop) {
      this.#onProgress("waiting");
      const { brightness, backdrop } = desired;
      // Only what the user changed, because a button may have changed the other.
      await this.#badge.setSettings({
        ...(brightness !== known.brightness && { brightness }),
        ...(backdrop !== known.backdrop && { backdrop }),
      });
      Object.assign(known, { brightness, backdrop });
    }
    // Compared by identity: choosing the same again brings it back after a button
    // of the badge left it.
    if (desired.showing !== known.showing) {
      await showOnBadge(this.#badge, desired.showing);
      known.showing = desired.showing;
    }
  }

  /** Resolves to false if the film was replaced before all of it was sent. */
  async #sendFilm(bytes: Uint8Array): Promise<boolean> {
    delete this.#known.film;
    this.#uploading = bytes;
    const isWanted = (): boolean => this.#uploading === bytes;
    const report = (share: number): void => {
      if (isWanted()) this.#onProgress(share);
    };
    const isComplete = await this.#badge.store(StoredObject.Film, bytes, report, isWanted);
    this.#uploading = null;
    if (isComplete) this.#known.film = filmId(bytes.length, bytes);
    return isComplete;
  }
}

export function isSame(a: Uint8Array, b: Uint8Array | null | undefined): boolean {
  return a.length === b?.length && a.every((byte, i) => byte === b[i]);
}
