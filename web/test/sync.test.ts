import { expect, test } from "bun:test";
import { connect, connection, disconnect, onConnection, type Questions } from "../src/device.ts";
import { decodeName, encodeName } from "../src/name.ts";
import { BadgeClient, Button, Command, StoredObject } from "../src/protocol.ts";
import { Simulator } from "../src/simulator.ts";
import { change, state } from "../src/state.ts";
import { type Content, desiredContent, type Known, type Progress, Sync } from "../src/sync.ts";
import { newBadge, picturePage } from "./badge.ts";

/** Syncs once and resolves to how it ended. */
async function syncOnce(badge: BadgeClient, known: Known, content: Content): Promise<Progress> {
  const { promise, resolve } = Promise.withResolvers<Progress>();
  const report = (progress: Progress): void => {
    if (progress === "done" || progress instanceof Error) resolve(progress);
  };
  const sync = new Sync(badge, known, () => content, 0, report);
  sync.push();
  const result = await promise;
  sync.stop();
  return result;
}

async function widthsOn(badge: BadgeClient): Promise<(number | undefined)[]> {
  return decodeName(await badge.read(StoredObject.Name)).map((page) => page.picture?.width);
}

test("pages that are too long leave the name on the badge", async () => {
  const { badge } = newBadge();
  const known: Known = {};
  await syncOnce(badge, known, desiredContent([picturePage(1, 15), picturePage(2, 15)]));
  const tooLong = [picturePage(3, 15), picturePage(1000, 15), picturePage(1000, 15)];
  expect(await syncOnce(badge, known, desiredContent(tooLong))).toBe("done");
  expect(await widthsOn(badge)).toEqual([1, 2]);
});

test("after a broken upload the next sync sends the name again", async () => {
  const simulator = new Simulator();
  const content = desiredContent([picturePage(40, 15)]);
  const known: Known = {};
  await syncOnce(new BadgeClient(simulator), known, desiredContent([picturePage(1, 15)]));

  const send = simulator.send.bind(simulator);
  let writes = 0;
  simulator.send = async (packet) => {
    if (packet[2] === Command.Write && ++writes === 3) throw new Error("The link broke");
    await send(packet);
  };
  expect(await syncOnce(new BadgeClient(simulator), known, content)).toBeInstanceOf(Error);

  expect(await syncOnce(new BadgeClient(simulator), known, content)).toBe("done");
  expect(await widthsOn(new BadgeClient(simulator))).toEqual([40]);
});

test("choosing the same effect again brings it back after a button left it", async () => {
  const { badge, simulator } = newBadge();
  const known: Known = {};
  const everyPixel = { ...desiredContent([picturePage(1, 15)]), showing: { pattern: "1" } };
  await syncOnce(badge, known, everyPixel);
  await badge.press(Button.TopLong);
  await syncOnce(badge, known, { ...everyPixel, showing: { pattern: "1" } });
  expect(simulator.frame(20).every((light) => light > 0)).toBe(true);
});

test("a new brightness keeps the effect that a button chose", async () => {
  const { badge } = newBadge();
  const known: Known = {};
  const content = { ...desiredContent([picturePage(1, 15)]), brightness: 2, backdrop: 0 };
  await syncOnce(badge, known, content);
  await badge.press(Button.Side);
  const { backdrop } = await badge.settings();
  expect(backdrop).not.toBe(0);
  await syncOnce(badge, known, { ...content, brightness: 1 });
  expect(await badge.settings()).toEqual({ brightness: 1, backdrop });
});

const questions: Questions = {
  useNameFromBadge: () => Promise.reject(new Error("There is nothing to ask")),
};
/** Resolves when the app has sent everything. */
const synced = (): Promise<void> =>
  new Promise((resolve) => {
    const stop = onConnection(() => {
      if (connection.kind !== "connected" || connection.progress !== "done") return;
      stop();
      resolve();
    });
  });

test("a name that was edited without the badge replaces the old one without a question", async () => {
  const simulator = new Simulator();
  change({ pages: [picturePage(4, 15)] });
  let isDone = synced();
  await connect(simulator, questions, false);
  await isDone;
  disconnect();

  change({ pages: [picturePage(6, 15)] });
  isDone = synced();
  await connect(simulator, questions, false);
  await isDone;
  disconnect();
  expect(await widthsOn(new BadgeClient(simulator))).toEqual([6]);
});

test("a pattern that was changed just before the connection ended does not come back", async () => {
  const pages = [picturePage(4, 15)];
  const { badge, simulator } = newBadge();
  await badge.store(StoredObject.Name, encodeName(pages));
  await badge.store(StoredObject.Patterns, new TextEncoder().encode("Old: x"));
  change({ pages, patterns: ["Old: x"] });
  let isDone = synced();
  await connect(simulator, questions, false);
  await isDone;
  // Settings are sent at once, patterns only after a pause. The connection ends
  // before that.
  isDone = synced();
  change({ brightness: 1 });
  simulator.send = (() => {
    const send = simulator.send.bind(simulator);
    return async (packet) => {
      if (packet[2] === Command.SetSettings) change({ patterns: ["New: x"] });
      await send(packet);
    };
  })();
  await isDone;
  disconnect();

  await connect(simulator, questions, false);
  disconnect();
  expect(state.patterns).toEqual(["New: x"]);
});
