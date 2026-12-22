/** Drawing with the finger or the mouse on the large display. */

import { mirror } from "./device.ts";
import { button, choice, h } from "./dom.ts";
import { type Leds, toLight } from "./leds.ts";
import type { Picture } from "./name.ts";
import { HEIGHT, MAX_LEVEL, PIXELS, WIDTH } from "./panel.ts";

const PENS = [
  { label: "Bright", level: MAX_LEVEL },
  { label: "Dim", level: 6 },
  { label: "Off", level: 0 },
] as const;

/** Index into `PENS`. It is kept from one picture to the next. */
let pen = 0;
/** Removes the listeners of the current drawing from the display. */
let listeners: AbortController | null = null;

/** Gives the display back to the simulated badge. */
export function stopDrawing(panel: Leds): void {
  listeners?.abort();
  listeners = null;
  panel.override = null;
  panel.canvas.classList.remove("drawable");
}

/** Starts drawing on `panel` and returns the controls. `store` is called after every change. */
export function drawingEditor(
  panel: Leds,
  picture: Picture,
  store: (picture: Picture) => void,
  done: () => void,
): HTMLElement {
  stopDrawing(panel);
  // The new picture is as wide as the panel, with the old one in the middle.
  let levels: number[] = Array(PIXELS).fill(0);
  picture.levels.forEach((level, i) => {
    levels[i + ((WIDTH - picture.width) >> 1) * HEIGHT] = level;
  });
  const history: number[][] = [];
  const show = (): void => {
    panel.override = toLight(levels);
    void mirror([...levels]);
  };
  const save = (): void => store({ width: WIDTH, levels: [...levels] });
  const replace = (next: number[]): void => {
    levels = next;
    show();
    save();
  };

  const { canvas } = panel;
  let last: { x: number; y: number } | null = null;
  const pixelAt = (event: PointerEvent): { x: number; y: number } => {
    const box = canvas.getBoundingClientRect();
    return {
      x: Math.floor(((event.clientX - box.left) / box.width) * WIDTH),
      y: Math.floor(((event.clientY - box.top) / box.height) * HEIGHT),
    };
  };
  // Pointer events can be several pixels apart, so this draws a line.
  const drawTo = (event: PointerEvent): void => {
    const to = pixelAt(event);
    const from = last ?? to;
    const steps = Math.max(Math.abs(to.x - from.x), Math.abs(to.y - from.y), 1);
    for (let i = 0; i <= steps; i++) {
      const x = Math.round(from.x + ((to.x - from.x) * i) / steps);
      const y = Math.round(from.y + ((to.y - from.y) * i) / steps);
      if (x >= 0 && x < WIDTH && y >= 0 && y < HEIGHT) {
        levels[x * HEIGHT + y] = PENS[pen]?.level ?? MAX_LEVEL;
      }
    }
    last = to;
    show();
  };
  const endStroke = (): void => {
    if (last) save();
    last = null;
  };

  listeners = new AbortController();
  const { signal } = listeners;
  canvas.addEventListener(
    "pointerdown",
    (event) => {
      canvas.setPointerCapture(event.pointerId);
      history.push([...levels]);
      drawTo(event);
    },
    { signal },
  );
  canvas.addEventListener("pointermove", (event) => last && drawTo(event), { signal });
  canvas.addEventListener("pointerup", endStroke, { signal });
  canvas.addEventListener("pointercancel", endStroke, { signal });
  canvas.classList.add("drawable");
  show();

  return h(
    "div",
    { className: "drawing" },
    h("p", {}, "Draw on the display above."),
    choice(
      "Pen",
      PENS.map(({ label }) => label),
      pen,
      (index) => {
        pen = index;
      },
    ),
    h(
      "div",
      { className: "actions" },
      button("Done", "primary", done),
      button("Undo", "", () => {
        const before = history.pop();
        if (before) replace(before);
      }),
      button("Clear", "", () => {
        history.push([...levels]);
        replace(Array(PIXELS).fill(0));
      }),
    ),
  );
}
