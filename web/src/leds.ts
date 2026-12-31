import { HEIGHT, MAX_LEVEL, MAX_LIGHT, PIXELS, WIDTH } from "./panel.ts";
import { BadgeClient } from "./protocol.ts";
import { Simulator } from "./simulator.ts";

/** Milliseconds between frames, as on the badge. */
const FRAME_MILLIS = 20;
const REDUCED_FRAME_MILLIS = 1000;
/** After a longer pause, animations go on from here instead of catching up. */
const MAX_BACKLOG_MILLIS = 200;
const reducedMotion = matchMedia("(prefers-reduced-motion: reduce)");

/** Roughly how much brighter an LED is than white on a screen. */
const LED_TO_SCREEN = 5;

/**
 * The colour for each amount of light, as the bytes of an RGBA pixel. A screen
 * cannot show the range of an LED, so the curve is steep for little light and
 * flat for much.
 */
const COLOURS = Uint32Array.from({ length: 256 }, (_, value) => {
  const light = Math.min(value / MAX_LIGHT, 1);
  const shown = ((LED_TO_SCREEN * light) / (1 + (LED_TO_SCREEN - 1) * light)) ** (1 / 2.2);
  const mix = (off: number, on: number): number => Math.round(off + (on - off) * shown);
  return new Uint32Array(Uint8Array.of(mix(20, 232), mix(26, 243), mix(34, 255), 255).buffer)[0] ?? 0;
});

function newCanvas(): HTMLCanvasElement {
  const canvas = document.createElement("canvas");
  canvas.width = WIDTH;
  canvas.height = HEIGHT;
  canvas.className = "leds";
  return canvas;
}

function paint(canvas: HTMLCanvasElement, light: Uint8Array): void {
  const pixels = Uint32Array.from(light, (value) => COLOURS[value] ?? 0);
  const image = new ImageData(new Uint8ClampedArray(pixels.buffer), WIDTH, HEIGHT);
  canvas.getContext("2d")?.putImageData(image, 0, 0);
}

/** Converts levels to light at full brightness, centred on the panel. */
export function toLight(levels: ArrayLike<number>): Uint8Array {
  const width = levels.length / HEIGHT;
  const left = Math.max((WIDTH - width) >> 1, 0);
  const light = new Uint8Array(PIXELS);
  for (let x = 0; x < Math.min(width, WIDTH); x++) {
    for (let y = 0; y < HEIGHT; y++) {
      const share = (levels[x * HEIGHT + y] ?? 0) / MAX_LEVEL;
      light[y * WIDTH + x + left] = Math.round(share ** 2 * MAX_LIGHT);
    }
  }
  return light;
}

/** A canvas with a picture that does not move. */
export function still(levels: ArrayLike<number>): HTMLCanvasElement {
  const canvas = newCanvas();
  paint(canvas, toLight(levels));
  return canvas;
}

/** A canvas with a simulated badge, which runs while it is visible. */
export class Leds {
  readonly canvas: HTMLCanvasElement;
  readonly badge: BadgeClient;
  /** Light to show instead of what the simulated badge draws. */
  override: Uint8Array | null = null;
  #simulator = new Simulator();
  #ready: Promise<unknown> = Promise.resolve();
  #newestRun = 0;
  #drawnAt = 0;

  constructor(canvas = newCanvas()) {
    this.canvas = canvas;
    this.badge = new BadgeClient(this.#simulator);
    this.#ready = this.badge.setTime(new Date());
    ledsByCanvas.set(canvas, this);
    visibility.observe(canvas);
  }

  /** Runs `prepare` after the calls before it. Of several that wait, only the last one runs. */
  run(prepare: (badge: BadgeClient) => Promise<unknown>): this {
    this.#newestRun += 1;
    const run = this.#newestRun;
    this.#ready = this.#ready
      .catch(() => {})
      .then(async () => {
        if (run === this.#newestRun) await prepare(this.badge);
      });
    return this;
  }

  /** See `Simulator.sense`. */
  sense(x: number, y: number, isStroke: boolean): void {
    this.#simulator.sense(x, y, isStroke);
  }

  draw(now: number): void {
    if (this.override) {
      paint(this.canvas, this.override);
      return;
    }
    if (reducedMotion.matches && now - this.#drawnAt < REDUCED_FRAME_MILLIS) return;
    if (now - this.#drawnAt > MAX_BACKLOG_MILLIS) this.#drawnAt = now - FRAME_MILLIS;
    // Patterns can build on the previous frame, so none is skipped even if the
    // screen refreshes less often than the badge.
    let light: Uint8Array | null = null;
    for (; now - this.#drawnAt >= FRAME_MILLIS; this.#drawnAt += FRAME_MILLIS) {
      light = this.#simulator.frame(this.#drawnAt);
    }
    if (light) paint(this.canvas, light);
  }
}

const ledsByCanvas = new WeakMap<Element, Leds>();
const visible = new Set<Leds>();
const visibility = new IntersectionObserver((entries) => {
  for (const { target, isIntersecting } of entries) {
    const leds = ledsByCanvas.get(target);
    if (leds && isIntersecting) visible.add(leds);
    else if (leds) visible.delete(leds);
    if (!target.isConnected) visibility.unobserve(target);
  }
});

function animate(now: number): void {
  for (const leds of visible) leds.draw(now);
  requestAnimationFrame(animate);
}
requestAnimationFrame(animate);
