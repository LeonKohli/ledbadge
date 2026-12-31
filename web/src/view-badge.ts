import firmware from "../firmware.bin" with { type: "file" };
import { openConnect } from "./connect.ts";
import { connection, disconnect, install, onConnection } from "./device.ts";
import { button, choice, h } from "./dom.ts";
import { describeError, isNewer, RefusedError } from "./protocol.ts";
import { change, state } from "./state.ts";

const BRIGHTNESSES = ["Low", "Medium", "High", "Full"];

const BUTTONS = [
  [
    "Top",
    "Next page of your name. If it has only one, the menu",
    "Menu. After three seconds, off. A press switches it on again.",
  ],
  ["Side", "Next effect behind your name. After a pause, the plain name", "Darker, then brighter again"],
] as const;

const INTERRUPTED =
  "The update did not finish. Your badge keeps its version and its content. Connect it again to retry.";

/** The uploaded share of the firmware, 0 to 1, or how the upload ended. */
let update: number | Error | "sent" | null = null;
onConnection(() => {
  if (update === "sent" && connection.kind === "connected") update = null;
});
/** Shows `update` in the view that is open, which can be another one than at the start of the upload. */
let refreshFirmware = (): void => {};

/** `bundled` is the version of the firmware that comes with this app. */
export function badgeView(bundled: string): HTMLElement {
  const section = h("section");
  let shown = "";
  const refresh = (): void => {
    const { version = "", percent = 0 } = connection.kind === "connected" ? connection.hello : {};
    const next = [
      connection.kind,
      version,
      percent,
      typeof update === "number" ? "uploading" : update,
    ].join();
    const bar = section.querySelector("progress");
    if (bar && typeof update === "number") bar.value = update;
    // A button that is replaced between press and release gets no click, so
    // progress alone replaces nothing.
    if (next !== shown) section.replaceChildren(...firmwareSection(bundled));
    shown = next;
  };
  refresh();
  refreshFirmware = refresh;
  const stop = onConnection(() => (section.isConnected ? refresh() : stop()));
  return h(
    "section",
    { className: "view" },
    h(
      "section",
      {},
      h("h2", {}, "Brightness"),
      choice("Brightness", BRIGHTNESSES, state.brightness, (brightness) => change({ brightness })),
    ),
    section,
    h(
      "section",
      {},
      h("h2", {}, "Buttons"),
      h("p", { className: "note" }, "They work on the creature’s badge as they do on yours. Try them."),
      buttonHelp(),
    ),
  );
}

function buttonHelp(): HTMLElement {
  const cell = (tag: "td" | "th", text: string): HTMLElement => h(tag, {}, text);
  const rows = BUTTONS.map(([button, press, hold]) =>
    h("tr", {}, h("th", { scope: "row" }, button), cell("td", press), cell("td", hold)),
  );
  return h(
    "table",
    {},
    h("thead", {}, h("tr", {}, cell("td", ""), cell("th", "Press"), cell("th", "Hold"))),
    h("tbody", {}, ...rows),
  );
}

function firmwareSection(bundled: string): HTMLElement[] {
  const title = h("h2", {}, "Connection");
  const actions = (action: HTMLElement): HTMLElement => h("div", { className: "actions" }, action);
  if (update === "sent") {
    return [
      title,
      h("p", {}, `The badge installs version ${bundled} and restarts.`),
      h(
        "p",
        {},
        "If it stays dark for more than a minute, ",
        h("a", { href: "#install" }, "install the firmware by cable"),
        ".",
      ),
      ...(connection.kind === "lost" ? [actions(button("Connect badge", "", () => openConnect()))] : []),
    ];
  }
  if (connection.kind !== "connected") {
    return [
      title,
      update instanceof Error
        ? h("p", { className: "problem", role: "alert" }, INTERRUPTED)
        : h("p", {}, "Connect your badge to check for an update."),
      actions(button("Connect badge", "", () => openConnect())),
    ];
  }
  if (typeof update === "number") {
    return [
      title,
      h("p", {}, `Uploading version ${bundled}. Keep this page open and stay close to the badge.`),
      h("progress", { max: 1, value: update, ariaLabel: "Upload" }),
    ];
  }
  const { version, percent } = connection.hello;
  const content = isNewer(bundled, version)
    ? [
        h(
          "p",
          {},
          `Battery at ${percent} %. The badge has version ${version}. The update takes about half a minute and keeps your content.`,
        ),
        actions(button(`Update to ${bundled}`, "primary", () => void uploadFirmware())),
      ]
    : [h("p", {}, `Battery at ${percent} %. Version ${version} is up to date.`)];
  if (update instanceof Error && isNewer(bundled, version)) {
    const reason =
      update instanceof RefusedError ? "The badge refused it. Charge it first" : describeError(update);
    const problem = `${reason}. The badge still runs version ${version}.`;
    content.push(h("p", { className: "problem", role: "alert" }, problem));
  }
  return [title, ...content, actions(button("Disconnect", "quiet", disconnect))];
}

async function uploadFirmware(): Promise<void> {
  const report = (next: typeof update): void => {
    update = next;
    refreshFirmware();
  };
  report(0);
  try {
    const response = await fetch(firmware);
    if (!response.ok) throw new Error("The firmware could not be loaded");
    await install(new Uint8Array(await response.arrayBuffer()), report);
    report("sent");
  } catch (error) {
    // The badge restarts after the last piece, sometimes before its answer has arrived.
    if (update === 1 && connection.kind !== "connected") report("sent");
    else report(error instanceof Error ? error : new Error(String(error)));
  }
}
