/** Lists of choices, each with a simulated badge that shows what it does. */

import { button, h } from "./dom.ts";
import { film } from "./film.ts";
import { Leds } from "./leds.ts";
import { encodeName, type Page } from "./name.ts";
import { type BadgeClient, StoredObject } from "./protocol.ts";
import { FILM, type Scene } from "./scenes.ts";

export interface Option {
  label: string;
  isChosen: boolean;
  /** Makes a badge show what the option does. */
  prepare: (badge: BadgeClient) => Promise<unknown>;
  choose: () => void;
}

interface TileList {
  element: HTMLElement;
  /** Shows changed options, in the same order. */
  refresh: (options: readonly Option[]) => void;
}

export function tileList(label: string, options: readonly Option[]): TileList {
  const tiles = options.map((option) => {
    const leds = new Leds().run(option.prepare);
    const tile = button("", "tile", () => {
      for (const other of tiles) other.tile.ariaPressed = String(other.tile === tile);
      option.choose();
    });
    tile.ariaPressed = String(option.isChosen);
    tile.append(leds.canvas, h("span", {}, option.label));
    return { tile, leds };
  });
  const element = h(
    "div",
    { className: "tiles", role: "group", ariaLabel: label },
    ...tiles.map((t) => t.tile),
  );
  const refresh = (changed: readonly Option[]): void => {
    changed.forEach((option, i) => {
      tiles[i]?.leds.run(option.prepare);
    });
  };
  return { element, refresh };
}

/** Makes a badge show `page` with a scene behind it. */
export async function showPage(badge: BadgeClient, page: Page, scene: Scene | null): Promise<void> {
  const isPattern = typeof scene === "string";
  if (scene === FILM && film) await badge.store(StoredObject.Film, film.bytes);
  if (isPattern) await badge.store(StoredObject.Patterns, new TextEncoder().encode(scene));
  // This badge has only the one pattern, whose number is 1.
  await badge.setSettings({ brightness: 3, backdrop: isPattern ? 1 : (scene ?? 0) });
  await badge.store(StoredObject.Name, encodeName([page]));
}
