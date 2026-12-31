/** Checks the parts that TypeScript and Rust both define, on the real core. */

import { expect, test } from "bun:test";
import { encodeFilm } from "../src/film.ts";
import { decodeName, encodeName } from "../src/name.ts";
import { HEIGHT, PIXELS, WIDTH } from "../src/panel.ts";
import {
  BadgeClient,
  Command,
  isNewer,
  MAX_FILM_BYTES,
  MAX_FORMULA_BYTES,
  MAX_NAME_BYTES,
  MAX_PATTERNS_BYTES,
  RefusedError,
  Status,
  StoredObject,
  type Transport,
} from "../src/protocol.ts";
import { FILM } from "../src/scenes.ts";
import { Simulator } from "../src/simulator.ts";
import { showOnBadge } from "../src/sync.ts";
import { newBadge } from "./badge.ts";

test("the badge knows every command", async () => {
  const { badge } = newBadge();
  for (const command of Object.values(Command)) {
    const error = await badge.request(command).catch((e: unknown) => e);
    if (error instanceof RefusedError) expect(error.status).not.toBe(Status.Unknown);
  }
});

test("the badge shows a page as it was drawn", async () => {
  const { badge, simulator } = newBadge();
  const levels = Array.from({ length: PIXELS }, (_, i) => i % 16);
  const page = { text: "", font: "Bold", motion: 0, entrance: 0, seconds: 7 } as const;
  await badge.store(StoredObject.Name, encodeName([{ ...page, picture: { width: WIDTH, levels } }]));
  simulator.frame(20);
  expect([...(await badge.screen())]).toEqual(levels);

  const [read] = decodeName(await badge.read(StoredObject.Name));
  expect(read).toMatchObject({ motion: 0, entrance: 0, seconds: 7, picture: { width: WIDTH, levels } });
});

test("the badge plays a film frame by frame", async () => {
  const { badge, simulator } = newBadge();
  // The first frame lights one column more with every row, the second moves
  // that down by a row.
  const frames = [0, 1].map((shift) =>
    Float32Array.from({ length: PIXELS }, (_, i) =>
      i % WIDTH <= (Math.floor(i / WIDTH) + shift) % HEIGHT ? 1 : 0,
    ),
  );
  await badge.store(StoredObject.Film, encodeFilm(frames, "Smooth", { frameMillis: 40, blends: false }));
  await showOnBadge(badge, { scene: FILM });
  for (const [frame, millis] of [
    [0, 20],
    [1, 60],
  ] as const) {
    simulator.frame(millis);
    const levels = await badge.screen();
    const rows = Array.from(
      { length: HEIGHT },
      (_, y) => levels.filter((level, i) => i % HEIGHT === y && level === 15).length,
    );
    expect(rows).toEqual(Array.from({ length: HEIGHT }, (_, y) => ((y + frame) % HEIGHT) + 1));
  }
});

test.each([
  ["name", StoredObject.Name, MAX_NAME_BYTES],
  ["patterns", StoredObject.Patterns, MAX_PATTERNS_BYTES],
  ["film", StoredObject.Film, MAX_FILM_BYTES],
])("the badge has room for the largest %s and no more", async (_, object, max) => {
  const { badge } = newBadge();
  const begin = (length: number): Promise<Uint8Array> =>
    badge.request(Command.Begin, Uint8Array.of(object, length, length >> 8, length >> 16, 0));
  await begin(max);
  expect(begin(max + 1)).rejects.toBeInstanceOf(RefusedError);
});

test("an upload stops after its first failure", async () => {
  const simulator = new Simulator();
  let writes = 0;
  const transport: Transport = {
    // Several pieces are on their way at once, as over USB and Bluetooth.
    window: 4,
    onPacket: () => {},
    onClose: () => {},
    close: () => {},
    send: async (packet) => {
      await simulator.send(packet);
      if (packet[2] === Command.Write && ++writes === 3) throw new Error("The answer was lost");
    },
  };
  simulator.onPacket = (packet) => transport.onPacket(packet);
  const badge = new BadgeClient(transport);
  let share = 0;
  const upload = badge.store(StoredObject.Film, new Uint8Array(MAX_FILM_BYTES), (next) => {
    share = next;
  });
  let shareAtFailure = -1;
  await upload.catch(() => {
    shareAtFailure = share;
  });
  await Bun.sleep(0);
  expect(share).toBe(shareAtFailure);
});

test("changing the settings keeps the Snake record", async () => {
  const { badge } = newBadge();
  await badge.request(Command.SetSettings, Uint8Array.of(0, 0, 42, 1, 0, 0, 0, 0));
  await badge.setSettings({ brightness: 3, backdrop: 205 });
  expect([...(await badge.request(Command.GetSettings))].slice(0, 4)).toEqual([3, 205, 42, 1]);
});

test.each([
  ["Test: x/9", null],
  ["1".padStart(MAX_FORMULA_BYTES), null],
  ["1".padStart(MAX_FORMULA_BYTES + 1), "too long"],
  ["Cafe: x$3", { at: 7 }],
  // Two bytes for é, but one character.
  ["Café: x$3", { at: 7 }],
] as const)("tries the formula %p", async (formula, result) => {
  const { badge } = newBadge();
  expect(await badge.tryFormula(formula)).toEqual(result);
});

test.each([
  ["1.10.0", "1.9.0", true],
  ["1.9.0", "1.10.0", false],
  ["2.0.0", "1.9.9", true],
  ["1.0.0", "1.0.0", false],
])("%s is newer than %s: %p", (a, b, expected) => {
  expect(isNewer(a, b)).toBe(expected);
});
