import wasm from "../badge.wasm" with { type: "file" };
import { PIXELS } from "./panel.ts";
import { Command, type Transport } from "./protocol.ts";

/** The functions of sim/src/lib.rs. */
interface Exports {
  memory: WebAssembly.Memory;
  create(): number;
  discard(id: number): void;
  tick(id: number, now: number): number;
  packet(id: number): number;
  request(id: number): number;
  sense(id: number, x: number, y: number, isStroke: boolean): void;
  effect_titles(): number;
  film(pictures: number): number;
  encode_film(pictureMillis: number, max: number, blends: boolean, room: number): number;
}

// All badges share one instance, because browsers reserve gigabytes of address
// space for the memory of each.
const { instance } = await WebAssembly.instantiateStreaming(fetch(wasm));
const core = instance.exports as unknown as Exports;
const discarded = new FinalizationRegistry<number>((id) => core.discard(id));

/** A badge in the browser: the firmware's core, compiled to WebAssembly. */
export class Simulator implements Transport {
  readonly window = 1;
  onPacket: (packet: Uint8Array) => void = () => {};
  onClose: () => void = () => {};
  #id = core.create();

  constructor() {
    discarded.register(this, this.#id);
    // The badge dates requests by its last frame.
    core.tick(this.#id, performance.now());
  }

  /** Draws the frame for `now` and returns its light. The array is valid until the next call to any badge. */
  frame(now: number): Uint8Array {
    const at = core.tick(this.#id, now);
    return new Uint8Array(core.memory.buffer, at, PIXELS);
  }

  async send(packet: Uint8Array<ArrayBuffer>): Promise<void> {
    // The clock is set relative to the last frame, and a page in the background draws none.
    if (packet[2] === Command.SetTime) core.tick(this.#id, performance.now());
    const at = core.packet(this.#id);
    new Uint8Array(core.memory.buffer, at, packet.length).set(packet);
    const length = core.request(this.#id);
    this.onPacket(new Uint8Array(core.memory.buffer, at, length).slice());
  }

  /** Tells the badge where the pointer is, -1 to 1 from its middle, and whether it strokes the fur. */
  sense(x: number, y: number, isStroke: boolean): void {
    core.sense(this.#id, x, y, isStroke);
  }

  close(): void {}
}

/**
 * Encodes pictures for the badge. Each has one byte per pixel, column by column. `max` is the highest level that a
 * pixel can have, and `blends` fades from each picture to the next.
 */
export function encodePictures(
  pictures: Uint8Array,
  pictureMillis: number,
  max: number,
  blends: boolean,
  room: number,
): Uint8Array {
  const buffer = core.film(pictures.length / PIXELS);
  new Uint8Array(core.memory.buffer, buffer, pictures.length).set(pictures);
  const film = core.encode_film(pictureMillis, max, blends, room);
  return bytesAt(film).slice();
}

/** The titles of the effects in the order of their numbers. */
export const effectTitles = new TextDecoder().decode(bytesAt(core.effect_titles())).split("\n");

/** The bytes at an address, where their number comes first. */
function bytesAt(address: number): Uint8Array {
  const length = new DataView(core.memory.buffer).getUint32(address, true);
  return new Uint8Array(core.memory.buffer, address + 4, length);
}
