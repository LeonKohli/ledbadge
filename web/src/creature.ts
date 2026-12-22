/** What the creature on the large display feels: its eyes follow the pointer, it likes to be stroked, and the buttons of its badge work. */

import { byId } from "./dom.ts";
import type { Leds } from "./leds.ts";
import { Button } from "./protocol.ts";

/** As in firmware/board/board.c. */
const LONG_PRESS_MILLIS = 500;
const BOTH_PRESS_MILLIS = 1000;
/** Someone who strokes this far without a pause means it. A pointer that only passes by moves less. */
const STROKE_WIDTHS = 0.9;
const STROKE_PAUSE_MILLIS = 700;

const creature = byId("creature", HTMLElement);
const reducedMotion = matchMedia("(prefers-reduced-motion: reduce)");

/** The creature jumps when something worked out. */
export function hop(): void {
  if (reducedMotion.matches) return;
  creature.firstElementChild?.animate(
    [
      { transform: "none" },
      { transform: "scale(1.02, 0.96)", offset: 0.25 },
      { transform: "translateY(-3%) scale(0.985, 1.02)", offset: 0.6 },
      { transform: "none" },
    ],
    { duration: 320, easing: "ease-out" },
  );
}

/** `onPress` is called with every button that the user presses on the creature's badge. */
export function wakeCreature(leds: Leds, onPress: (button: Button) => void): void {
  followPointer(leds);
  initButtons(onPress);
}

function followPointer(leds: Leds): void {
  let last: { x: number; y: number; at: number } | null = null;
  let stroked = 0;

  const feel = (event: PointerEvent): void => {
    const eyes = leds.canvas.getBoundingClientRect();
    const body = creature.firstElementChild?.getBoundingClientRect();
    if (!body || eyes.width === 0) return;
    const x = (event.clientX - body.left) / body.width;
    const y = (event.clientY - body.top) / body.height;
    const isOnFur = event.target instanceof Element && event.target.closest("img") !== null;
    if (last && event.timeStamp - last.at > STROKE_PAUSE_MILLIS) stroked = 0;
    if (last && isOnFur) {
      stroked += Math.hypot(x - last.x, y - last.y);
    }
    last = { x, y, at: event.timeStamp };
    // The eyes turn all the way for something that is as far away as the creature is wide.
    const fromEyes = (at: number, middle: number): number => (at - middle) / body.width;
    leds.sense(
      Math.tanh(fromEyes(event.clientX, eyes.x + eyes.width / 2) * 2),
      Math.tanh(fromEyes(event.clientY, eyes.y + eyes.height / 2) * 2),
      stroked > STROKE_WIDTHS,
    );
  };
  addEventListener("pointermove", feel, { passive: true });
}

/** Tells short, long and double presses apart as the firmware does. */
function initButtons(onPress: (button: Button) => void): void {
  const pressed = new Set<HTMLElement>();
  let holding: ReturnType<typeof setTimeout> | undefined;
  /** Whether letting go does nothing any more. */
  let isUsed = false;

  const press = (key: HTMLElement, long: Button): void => {
    if (pressed.has(key)) return;
    pressed.add(key);
    key.dataset.down = "";
    clearTimeout(holding);
    const areBoth = pressed.size > 1;
    isUsed = areBoth;
    const hold = (): void => {
      isUsed = true;
      onPress(areBoth ? Button.Both : long);
    };
    holding = setTimeout(hold, areBoth ? BOTH_PRESS_MILLIS : LONG_PRESS_MILLIS);
  };
  const release = (key: HTMLElement, short: Button | null): void => {
    if (!pressed.delete(key)) return;
    delete key.dataset.down;
    clearTimeout(holding);
    if (!isUsed && short !== null) onPress(short);
  };

  for (const { id, short, long } of [
    { id: "key-top", short: Button.Top, long: Button.TopLong },
    { id: "key-side", short: Button.Side, long: Button.SideLong },
  ]) {
    const key = byId(id, HTMLButtonElement);
    const isPressKey = (event: KeyboardEvent): boolean => event.key === "Enter" || event.key === " ";
    key.addEventListener("pointerdown", (event) => {
      press(key, long);
      key.setPointerCapture(event.pointerId);
    });
    key.addEventListener("pointerup", () => release(key, short));
    key.addEventListener("pointercancel", () => release(key, null));
    key.addEventListener("keydown", (event) => {
      if (!isPressKey(event)) return;
      event.preventDefault();
      press(key, long);
    });
    key.addEventListener("keyup", (event) => {
      if (!isPressKey(event)) return;
      event.preventDefault();
      release(key, short);
    });
    // Screen readers click without a pointer or a key.
    key.addEventListener("click", ({ detail }) => {
      if (detail === 0) onPress(short);
    });
    key.addEventListener("blur", () => release(key, null));
    // A long touch would open the menu of the browser.
    key.addEventListener("contextmenu", (event) => event.preventDefault());
  }
}
