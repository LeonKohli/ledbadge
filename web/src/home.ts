/** The front page. Its text is in index.html, and this file brings its badges to life. */

import firmware from "../firmware.bin" with { type: "file" };
import { openConnect } from "./connect.ts";
import { button, byId, isPlainClick, toast } from "./dom.ts";
import { encodeFilm } from "./film.ts";
import { Leds } from "./leds.ts";
import { DEFAULT_PAGE, type Page } from "./name.ts";
import { HEIGHT, PIXELS, WIDTH } from "./panel.ts";
import { type BadgeClient, MenuEntry, StoredObject } from "./protocol.ts";
import { effects, FILM } from "./scenes.ts";
import { change, changePage, hasOwnName, onChange, type Showing, show, state } from "./state.ts";
import { showOnBadge } from "./sync.ts";
import { showPage } from "./tiles.ts";
import { editPattern } from "./view-effects.ts";

const EYES: Showing = { app: MenuEntry.Eyes };
const NAME: Showing = { name: true };

/** What the large display shows on the front page: the eyes of the creature until it has a name to wear. */
export function showingAtHome(): Showing {
  return hasOwnName() ? NAME : EYES;
}

const firstName = byId("first-name", HTMLInputElement);

/** Fills the field with the name, which the editor or a badge may have changed. */
export function refreshHome(): void {
  const [page] = state.pages;
  firstName.value = hasOwnName() && page ? page.text : "";
  // Typing would replace a page that was drawn by hand.
  byId("first", HTMLElement).hidden = page?.picture != null;
}

/** `patterns` are the ones that a new badge has, `version` is the one of the bundled firmware. */
export function initHome(patterns: readonly string[], version: string): void {
  firstName.addEventListener("input", () => {
    changePage(0, { text: firstName.value });
  });
  firstName.addEventListener("keydown", (event) => {
    if (event.key === "Enter") location.hash = "name";
  });
  // The field already works while the app loads.
  if (firstName.value) changePage(0, { text: firstName.value });
  byId("connect-installed", HTMLButtonElement).addEventListener("click", () => openConnect());
  initDemos(patterns);

  const file = `ledbadge-v${version}.bin`;
  Object.assign(byId("download", HTMLAnchorElement), { href: firmware, download: file });
  byId("flash", HTMLElement).textContent = `wchisp flash ${file}`;
  for (const command of document.querySelectorAll(".command")) initCopy(command);
}

const COPIED_MILLIS = 2000;

/** Adds a button that copies the command beside it. */
function initCopy(command: Element): void {
  let timer: ReturnType<typeof setTimeout> | undefined;
  const copy = async (): Promise<void> => {
    try {
      await navigator.clipboard.writeText(command.querySelector("code")?.textContent ?? "");
      label.textContent = "Copied";
    } catch {
      label.textContent = "Not copied";
    }
    clearTimeout(timer);
    timer = setTimeout(() => {
      label.textContent = "Copy";
    }, COPIED_MILLIS);
  };
  const label = button("Copy", "", () => void copy());
  label.ariaLive = "polite";
  command.append(label);
}

/** Offers a way back once the editor is open, after the user's name was changed to what a creature shows. */
function offerUndo(what: string, undo: () => void): void {
  const goBack = (): void => {
    undo();
    location.hash = "home";
  };
  addEventListener("hashchange", () => toast(`${what} changed`, goBack), { once: true });
}

/** A creature of the front page and what its link opens in the editor. */
interface Demo {
  prepare: (badge: BadgeClient) => Promise<unknown>;
  open?: () => void;
}

function initDemos(patterns: readonly string[]): void {
  const rings = patterns.find((line) => line.startsWith("Rings:")) ?? "";
  const wearName = (look: Partial<Page>, backdrop: number) => (badge: BadgeClient) =>
    showPage(badge, { ...DEFAULT_PAGE, ...state.pages[0], ...look, seconds: 2 }, backdrop);
  const effect = (title: string): number => effects.find((other) => other.title === title)?.scene ?? 0;
  const showAlone = (what: Showing) => async (badge: BadgeClient) => {
    await badge.setSettings({ brightness: 3, backdrop: 0 });
    await showOnBadge(badge, what);
  };
  const flip = { motion: 0, entrance: 3 };
  const sand = effect("Sand");
  const demos: Record<string, Demo> = {
    name: {
      prepare: wearName(flip, 0),
      open: () => {
        const { motion, entrance } = state.pages[0] ?? DEFAULT_PAGE;
        changePage(0, flip);
        offerUndo("Animation", () => changePage(0, { motion, entrance }));
      },
    },
    shapes: {
      prepare: showAlone({ scene: effect("Tesseract") }),
      open: () => show({ scene: effect("Tesseract") }),
    },
    formula: { prepare: showAlone({ pattern: rings }), open: () => editPattern(rings) },
    film: {
      prepare: async (badge) => {
        await badge.store(
          StoredObject.Film,
          encodeFilm(walk(), "Smooth", { frameMillis: 40, blends: false }),
        );
        await showOnBadge(badge, { scene: FILM });
      },
    },
    clock: { prepare: showAlone({ app: MenuEntry.Clock }), open: () => show({ app: MenuEntry.Clock }) },
    backdrop: {
      prepare: wearName({ motion: 0, entrance: 0 }, sand),
      open: () => {
        const { backdrop } = state;
        change({ backdrop: sand });
        show({ name: true });
        offerUndo("Effect", () => change({ backdrop }));
      },
    },
  };
  for (const link of byId("features", HTMLElement).querySelectorAll("a")) {
    const demo = demos[link.dataset.demo ?? ""];
    if (!demo) continue;
    const leds = new Leds().run(demo.prepare);
    link.querySelector(".creature")?.append(leds.canvas);
    link.addEventListener("click", (event) => {
      if (isPlainClick(event)) demo.open?.();
    });
    if (link.dataset.demo === "name" || link.dataset.demo === "backdrop")
      onChange(() => leds.run(demo.prepare));
  }
}

const WALKER = [
  ".....oo.....",
  "...oooooo...",
  "..oooooooo..",
  ".oooooooooo.",
  ".o........o.",
  ".o.##..##.o.",
  ".o.##..##.o.",
  ".o........o.",
  ".oooooooooo.",
  "..oooooooo..",
];
const STEPS = ["...##...##..", "..##...##..."];
const SHADES: Record<string, number> = { o: 0.4, "#": 1 };

/** The frames of a film in which a small creature crosses the display. */
function walk(): Float32Array[] {
  const spriteWidth = WALKER[0]?.length ?? 0;
  const framesPerDot = 2;
  return Array.from({ length: (WIDTH + spriteWidth) * framesPerDot }, (_, frame) => {
    const left = Math.floor(frame / framesPerDot) - spriteWidth;
    const rows = [...WALKER, STEPS[Math.floor(frame / 8) % 2] ?? ""];
    const pixels = new Float32Array(PIXELS);
    for (let y = 0; y < HEIGHT; y++) {
      for (let x = Math.max(left, 0); x < Math.min(left + spriteWidth, WIDTH); x++) {
        pixels[y * WIDTH + x] = SHADES[rows[y]?.[x - left] ?? ""] ?? 0;
      }
    }
    return pixels;
  });
}
