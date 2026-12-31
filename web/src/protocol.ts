/** The client side of the protocol in core/src/protocol.rs. */

import { PIXELS } from "./panel.ts";

const PROTOCOL_VERSION = 1;

export const Command = {
  Hello: 0,
  Scene: 1,
  SetTime: 2,
  Press: 3,
  Screen: 4,
  GetSettings: 5,
  SetSettings: 6,
  Read: 7,
  Begin: 8,
  Write: 9,
  Commit: 10,
  Try: 11,
  Show: 12,
  Open: 13,
  Say: 15,
} as const;
type Command = (typeof Command)[keyof typeof Command];

export const Status = { Ok: 0, Unknown: 1, Invalid: 2 } as const;

export const Button = { Top: 0, TopLong: 1, Side: 2, SideLong: 3, Off: 4 } as const;
export type Button = (typeof Button)[keyof typeof Button];

/** Positions in `ENTRIES` in core/src/apps/mod.rs. */
export const MenuEntry = { Phone: 1, Clock: 3, Eyes: 4, Snake: 5 } as const;

export const StoredObject = { Firmware: 0, Name: 1, Patterns: 2, Film: 3 } as const;
type StoredObject = (typeof StoredObject)[keyof typeof StoredObject];

/** The size of each flash region in core/src/storage.rs without its 8-byte header. */
export const MAX_NAME_BYTES = 0x2000 - 8;
export const MAX_PATTERNS_BYTES = 0x1000 - 8;
export const MAX_FILM_BYTES = 0x28000 - 8;
/** `MAX_SOURCE_BYTES` in core/src/pattern.rs: a pattern line, title included. */
export const MAX_FORMULA_BYTES = 160;

const MAX_MESSAGE_BYTES = 61;

/** Object data per packet. */
const CHUNK = 56;
const TIMEOUT_MILLIS = 5000;
/** The position that the badge reports for a formula that is too long. */
const FORMULA_TOO_LONG = 0xffff;

/** The badge answered with a status other than `Ok`. */
export class RefusedError extends Error {
  constructor(
    readonly status: number,
    readonly detail: Uint8Array,
  ) {
    super("The badge refused the request");
  }
}

/** An error as text for the user. Browser exceptions are too technical to show. */
export function describeError(error: unknown): string {
  if (error instanceof DOMException) return "The connection failed";
  return error instanceof Error ? error.message : String(error);
}

/** Carries packets to a badge and back. */
export interface Transport {
  /** How many requests may be unanswered at once. */
  readonly window: number;
  onPacket: (packet: Uint8Array) => void;
  onClose: () => void;
  /** Packets have to arrive in the order of the calls. */
  send(packet: Uint8Array<ArrayBuffer>): Promise<void>;
  close(): void;
  /** Connects to the same badge again. Missing where a link cannot come back by itself. */
  reopen?(): Promise<Transport>;
}

export interface Hello {
  /** Battery charge. */
  percent: number;
  /** Firmware version, "major.minor.patch". */
  version: string;
}

/** Whether version `a` is higher than `b`. Both look like "1.10.0". */
export function isNewer(a: string, b: string): boolean {
  return a.localeCompare(b, "en", { numeric: true }) > 0;
}

/** What is wrong with a formula: the position of the first error, or that it is too long. */
export type FormulaError = { at: number } | "too long";

interface PendingRequest {
  resolve(body: Uint8Array): void;
  reject(reason: Error): void;
  timer: ReturnType<typeof setTimeout>;
}

export class BadgeClient {
  #transport: Transport;
  #number = 0;
  #pending = new Map<number, PendingRequest>();
  #lastOperation: Promise<unknown> = Promise.resolve();

  constructor(transport: Transport) {
    this.#transport = transport;
    transport.onPacket = (packet) => this.#receive(packet);
  }

  close(): void {
    this.#transport.close();
    this.failAll(new Error("The connection was closed"));
  }

  /** Rejects every unanswered request, for when no answer can arrive any more. */
  failAll(reason: Error): void {
    for (const { reject, timer } of this.#pending.values()) {
      clearTimeout(timer);
      reject(reason);
    }
    this.#pending.clear();
  }

  async request(command: Command, body: Uint8Array = new Uint8Array()): Promise<Uint8Array> {
    this.#number = (this.#number + 1) % 256;
    const number = this.#number;
    const { promise, resolve, reject } = Promise.withResolvers<Uint8Array>();
    const timer = setTimeout(() => {
      this.#pending.delete(number);
      reject(new Error("The badge does not answer"));
    }, TIMEOUT_MILLIS);
    this.#pending.set(number, { resolve, reject, timer });
    const packet = Uint8Array.of(body.length + 2, number, command, ...body);
    const [answer] = await Promise.all([promise, this.#transport.send(packet)]);
    return answer;
  }

  async hello(): Promise<Hello> {
    const answer = await this.request(Command.Hello);
    if (answer[0] !== PROTOCOL_VERSION) {
      throw new Error("This app does not support the firmware on the badge. Reload the page and try again");
    }
    return {
      percent: answer[1] ?? 0,
      version: new TextDecoder().decode(answer.subarray(6)),
    };
  }

  async setTime(date: Date): Promise<void> {
    const local = date.getTime() - date.getTimezoneOffset() * 60_000 - Date.UTC(2020, 0, 1);
    const body = new DataView(new ArrayBuffer(8));
    body.setBigUint64(0, BigInt(local), true);
    await this.request(Command.SetTime, new Uint8Array(body.buffer));
  }

  async press(button: Button): Promise<void> {
    await this.request(Command.Press, Uint8Array.of(button));
  }

  async settings(): Promise<{ brightness: number; backdrop: number }> {
    const [brightness = 0, backdrop = 0] = await this.request(Command.GetSettings);
    return { brightness, backdrop };
  }

  /** What is left out stays as it is on the badge, and so do the bytes that belong to it, such as the Snake record. */
  async setSettings({ brightness, backdrop }: { brightness?: number; backdrop?: number }): Promise<void> {
    const settings = await this.request(Command.GetSettings);
    if (brightness !== undefined) settings[0] = brightness;
    if (backdrop !== undefined) settings[1] = backdrop;
    await this.request(Command.SetSettings, settings);
  }

  /** The levels on the display. */
  async screen(): Promise<Uint8Array> {
    const levels: number[] = [];
    while (levels.length < PIXELS) {
      const at = levels.length / 2;
      const part = await this.request(Command.Screen, Uint8Array.of(at, at >> 8));
      for (const pair of part) levels.push(pair & 15, pair >> 4);
    }
    return Uint8Array.from(levels.slice(0, PIXELS));
  }

  /** Shows levels for a second without storing them. */
  async showLive(levels: ArrayLike<number>): Promise<void> {
    const bytes = Uint8Array.from(
      { length: PIXELS / 2 },
      (_, i) => (levels[i * 2] ?? 0) | ((levels[i * 2 + 1] ?? 0) << 4),
    );
    const parts: Promise<unknown>[] = [];
    for (let at = 0; at < bytes.length; at += CHUNK) {
      const part = this.request(Command.Show, Uint8Array.of(at, ...bytes.subarray(at, at + CHUNK)));
      // The first failure ends this function. Without a handler, the failures
      // of the other parts would be reported as unhandled rejections.
      part.catch(() => {});
      parts.push(part);
      if (parts.length >= this.#transport.window) await parts.shift();
    }
    await Promise.all(parts);
  }

  /** Shows a text once, then goes on with what was there. Cuts off what does not fit in a packet. */
  async say(text: string): Promise<void> {
    const bytes = new Uint8Array(MAX_MESSAGE_BYTES);
    const { written } = new TextEncoder().encodeInto(text, bytes);
    await this.request(Command.Say, bytes.subarray(0, written));
  }

  async read(object: StoredObject): Promise<Uint8Array<ArrayBuffer>> {
    const bytes: number[] = [];
    for (;;) {
      const { length, data } = await this.#readAt(object, bytes.length);
      bytes.push(...data);
      if (bytes.length >= length || data.length === 0) return Uint8Array.from(bytes);
    }
  }

  /** The length of an object and its first bytes. */
  peek(object: StoredObject): Promise<{ length: number; data: Uint8Array }> {
    return this.#readAt(object, 0);
  }

  async #readAt(object: StoredObject, offset: number): Promise<{ length: number; data: Uint8Array }> {
    const answer = await this.request(Command.Read, Uint8Array.of(object, ...littleEndian(offset)));
    const length = new DataView(answer.buffer, answer.byteOffset).getUint32(0, true);
    return { length, data: answer.subarray(4) };
  }

  /** Uploads an object. Resolves to false if `isWanted` returned false before the end. */
  store(
    object: StoredObject,
    data: Uint8Array,
    onProgress: (share: number) => void = () => {},
    isWanted: () => boolean = () => true,
  ): Promise<boolean> {
    return this.#inTurn(async () => {
      await this.request(Command.Begin, Uint8Array.of(object, ...littleEndian(data.length)));
      let next = 0;
      let done = 0;
      let hasFailed = false;
      // The badge takes the pieces only in order. All workers take them from
      // `next`, and the transport keeps the order in which they send.
      const work = async (): Promise<void> => {
        while (next < data.length && !hasFailed && isWanted()) {
          const start = next;
          next += CHUNK;
          const piece = data.subarray(start, start + CHUNK);
          try {
            await this.request(Command.Write, Uint8Array.of(...littleEndian(start), ...piece));
          } catch (error) {
            hasFailed = true;
            throw error;
          }
          if (hasFailed) return;
          done += piece.length;
          onProgress(done / data.length);
        }
      };
      await Promise.all(Array.from({ length: this.#transport.window }, work));
      if (done < data.length) return false;
      await this.request(Command.Commit, littleEndian(crc32(data)));
      return true;
    });
  }

  /** Shows a formula without storing it. Resolves to null if it is valid. */
  tryFormula(formula: string): Promise<FormulaError | null> {
    const bytes = new TextEncoder().encode(formula);
    if (bytes.length > MAX_FORMULA_BYTES) return Promise.resolve("too long");
    return this.#inTurn(async () => {
      let start = 0;
      for (; start + CHUNK < bytes.length; start += CHUNK) {
        // The badge parses after every piece. Only the answer to the last one counts.
        await this.request(Command.Try, Uint8Array.of(start, ...bytes.subarray(start, start + CHUNK))).catch(
          ignoreRefusal,
        );
      }
      try {
        await this.request(Command.Try, Uint8Array.of(start, ...bytes.subarray(start)));
        return null;
      } catch (error) {
        ignoreRefusal(error);
        const [low = 0, high = 0] = error.detail;
        const at = low | (high << 8);
        if (at === FORMULA_TOO_LONG) return "too long";
        // The badge counts bytes, a string counts UTF-16 units.
        return { at: new TextDecoder().decode(bytes.subarray(0, at)).length };
      }
    });
  }

  /**
   * Runs operations that take several packets one after the other. The badge
   * has room for one upload and one formula at a time.
   */
  #inTurn<T>(operation: () => Promise<T>): Promise<T> {
    const result = this.#lastOperation.then(operation);
    this.#lastOperation = result.catch(() => {});
    return result;
  }

  #receive(packet: Uint8Array): void {
    const [length = 0, number = 0, status = 0] = packet;
    const pending = this.#pending.get(number);
    if (!pending) return;
    this.#pending.delete(number);
    clearTimeout(pending.timer);
    const body = packet.slice(3, length + 1);
    if (status === Status.Ok) pending.resolve(body);
    else pending.reject(new RefusedError(status, body));
  }
}

function ignoreRefusal(error: unknown): asserts error is RefusedError {
  if (!(error instanceof RefusedError)) throw error;
}

function littleEndian(value: number): Uint8Array {
  return Uint8Array.of(value, value >>> 8, value >>> 16, value >>> 24);
}

export function crc32(data: Uint8Array): number {
  let crc = ~0;
  for (const byte of data) {
    crc ^= byte;
    for (let bit = 0; bit < 8; bit++) crc = (crc >>> 1) ^ (crc & 1 ? 0xedb88320 : 0);
  }
  return ~crc >>> 0;
}
