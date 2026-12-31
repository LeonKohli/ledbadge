/** The dialog that connects a badge. */

import { connect, connection, disconnect, onConnection, type Questions, screen } from "./device.ts";
import { button, byId, h, toast } from "./dom.ts";
import { Leds, still, toLight } from "./leds.ts";
import { decodeName, encodeName, type Page, pictureOf } from "./name.ts";
import { PIXELS } from "./panel.ts";
import { type BadgeClient, Button, describeError, MenuEntry, StoredObject } from "./protocol.ts";
import { state } from "./state.ts";
import { Bluetooth, Usb } from "./transports.ts";

const dialog = byId("connect", HTMLDialogElement);
const hasBluetooth = "bluetooth" in navigator;
/** Chrome on Android has the serial API too, but does not list the badge on most phones. */
const hasSerial = "serial" in navigator && !(hasBluetooth && /Android/.test(navigator.userAgent));

/** There, Chrome cannot show the digits by itself. */
const needsSystemPairing =
  /Windows|X11|Linux/.test(navigator.userAgent) && !/Android/.test(navigator.userAgent);

/** An iPad says that it is a Mac. */
const isIos =
  /iPhone|iPad/.test(navigator.userAgent) ||
  (/Macintosh/.test(navigator.userAgent) && navigator.maxTouchPoints > 1);

class DialogClosedError extends Error {}

/** Rejects the question that is open in the dialog, if there is one. */
let rejectQuestion: (reason: Error) => void = () => {};

dialog.addEventListener("close", () => {
  rejectQuestion(new DialogClosedError());
  dialog.replaceChildren();
});

function showStep(title: string, ...content: (Node | string)[]): void {
  const heading = h("h2", { id: "connect-title" }, title);
  const close = button("Close", "quiet", () => dialog.close());
  dialog.replaceChildren(h("header", {}, heading, close), ...content);
  if (!dialog.open) dialog.showModal();
  // The button that had the focus may be gone.
  else (dialog.querySelector<HTMLElement>(".tile, .actions button") ?? close).focus();
}

/** Opens the dialog and says how to connect, or why this browser cannot. */
export function openConnect(problem = ""): void {
  if (!hasBluetooth && isIos) {
    showStep(
      "Connect with Bluefy",
      h(
        "p",
        {},
        "Browsers on iPhones and iPads have no Bluetooth. The free browser app Bluefy adds it. Install it once, then open this page in it.",
      ),
      h(
        "div",
        { className: "actions" },
        h(
          "a",
          { className: "button primary", href: `bluefy://open?url=${encodeURIComponent(location.href)}` },
          "Open in Bluefy",
        ),
        h(
          "a",
          { className: "button", href: "https://apps.apple.com/app/id1492822055" },
          "Get Bluefy from the App Store",
        ),
      ),
      h(
        "p",
        { className: "note" },
        "What you design here stays in this browser and does not move to Bluefy.",
      ),
    );
    return;
  }
  if (!hasBluetooth && !hasSerial) {
    showStep(
      "This browser cannot connect to the badge",
      h("p", {}, "On Android, use Chrome. On a computer, use Chrome or Edge, or Firefox with a USB cable."),
      h("p", {}, "You can still design everything here. It stays saved in this browser."),
    );
    return;
  }
  const actions = h("div", { className: "actions" });
  if (hasBluetooth) actions.append(button("Find badge", "primary", () => void search("bluetooth")));
  if (hasSerial) {
    actions.append(button("Connect with USB cable", hasBluetooth ? "" : "primary", () => void search("usb")));
  }
  showStep(
    "Connect your badge",
    h("p", { className: "problem", role: "alert" }, problem),
    ...(hasBluetooth
      ? [
          pairingGuide(),
          h(
            "p",
            { className: "note" },
            needsSystemPairing
              ? "On Windows and Linux, pair a new badge in the Bluetooth settings of the system first, while “Phone” is open on it. If Windows does not list it, choose “Show all devices”. After that, connect here."
              : "A badge that is paired with this device connects without these steps.",
          ),
        ]
      : [h("p", {}, "Plug in the badge with a USB-C cable.")]),
    actions,
    h(
      "p",
      { className: "note" },
      "A new badge needs the ",
      h("a", { href: "#install", onclick: () => dialog.close() }, "ledbadge firmware"),
      " before it can connect.",
    ),
  );
}

/** Shows on a simulated badge which buttons to press, over and over until the dialog changes. */
function pairingGuide(): HTMLElement {
  const leds = new Leds();
  const steps = [
    "Hold the top button until the menu appears.",
    "Press it briefly until “Phone” appears.",
    "Press the side button to open it.",
    "Tap “Find badge” here and choose “badge” with the number that yours shows. It can also be listed as “ledbadge”.",
    "If both show the same six digits, confirm here and press the side button of the badge.",
  ].map((text) => h("li", {}, text));
  const wait = (millis: number): Promise<void> => new Promise((resolve) => setTimeout(resolve, millis));
  const mark = (current: number): void => {
    steps.forEach((item, i) => {
      item.ariaCurrent = i === current ? "step" : null;
    });
  };
  leds.run(async (badge: BadgeClient) => {
    await badge.store(StoredObject.Name, encodeName(state.pages.slice(0, 1)));
    // Gives the caller time to put the canvas on the page.
    await wait(100);
    while (dialog.open && leds.canvas.isConnected) {
      // An empty formula goes back to the name.
      await badge.tryFormula("");
      mark(0);
      await wait(2200);
      await badge.press(Button.TopLong);
      mark(1);
      await wait(1200);
      for (let i = 0; i < MenuEntry.Phone; i++) {
        await badge.press(Button.Top);
        await wait(450);
      }
      mark(2);
      await wait(1600);
      await badge.press(Button.Side);
      mark(3);
      // The simulated phone comes after three seconds, see sim/src/lib.rs.
      await wait(3200);
      mark(4);
      await wait(2800);
      await badge.press(Button.Side);
      await wait(1000);
    }
  });
  return h(
    "div",
    { className: "guide" },
    h("div", { className: "case" }, leds.canvas),
    h("ol", {}, ...steps),
  );
}

const questions: Questions = {
  useNameFromBadge: (name) =>
    ask((answer) => {
      const option = (page: Page | undefined, label: string, usesBadge: boolean): HTMLElement => {
        const tile = button("", "tile", () => answer(usesBadge));
        tile.append(still(page ? pictureOf(page).levels : []), h("span", {}, label));
        return tile;
      };
      showStep(
        "Which name do you want to keep?",
        h("p", {}, "Your badge has another name than this page. The one that you do not choose is replaced."),
        h(
          "div",
          { className: "tiles" },
          option(decodeName(name)[0], "From the badge", true),
          option(state.pages[0], "From this page", false),
        ),
      );
    }),
};

/** Shows a question and waits for its answer. Closing the dialog rejects it. */
function ask<T>(showQuestion: (answer: (value: T) => void) => void): Promise<T> {
  const { promise, resolve, reject } = Promise.withResolvers<T>();
  // Another connection may still be waiting for its answer.
  rejectQuestion(new DialogClosedError());
  rejectQuestion = reject;
  showQuestion((value) => {
    rejectQuestion = () => {};
    showStep("Connecting", h("p", {}, "Waiting for the badge."));
    resolve(value);
  });
  return promise;
}

/** Says that it worked, with proof: the picture is read from the display of the connected badge. */
function showConnected(): void {
  const leds = new Leds();
  leds.override = new Uint8Array(PIXELS);
  const title = h("h2", { id: "connect-title" });
  const text = h("p", { role: "status" });
  const refresh = (): void => {
    if (connection.kind !== "connected") return;
    const { progress, hello } = connection;
    const isDone = progress === "done";
    title.textContent = isDone ? "Your badge is connected" : "Sending to your badge";
    text.textContent = isDone
      ? `This is what it shows now. Whatever you change here appears on it by itself. Battery at ${hello.percent} %.`
      : "This takes a few seconds.";
  };
  dialog.replaceChildren(
    title,
    h("div", { className: "case" }, leds.canvas),
    text,
    h(
      "div",
      { className: "actions" },
      button("Continue in the editor", "primary", () => {
        dialog.close();
        if (location.hash !== "#name") location.hash = "name";
      }),
    ),
  );
  refresh();
  const stop = onConnection(() => {
    if (!title.isConnected) stop();
    else if (connection.kind === "connected") refresh();
    else dialog.close();
  });
  const mirrorBadge = async (): Promise<void> => {
    while (leds.canvas.isConnected) {
      const levels = await screen();
      if (!levels) return;
      leds.override = toLight(levels);
    }
  };
  // The status line tells when the connection is lost.
  mirrorBadge().catch(() => {});
}

function reportConnected(): void {
  if (dialog.open) showConnected();
  else toast("Your badge is connected. Changes appear on it by themselves.");
}

/** The browser or the system asks for the digits by itself, and only for a new badge. */
function showPairing(): void {
  showStep(
    "Connecting",
    h("p", {}, "Stay close to the badge."),
    h(
      "p",
      {},
      "If this device shows six digits, compare them with the badge. When they are the same, confirm them here and press the side button of the badge.",
    ),
  );
}

function describeFailure(by: "bluetooth" | "usb", error: unknown): string {
  if (!(error instanceof DOMException)) return `${describeError(error)}. Try again.`;
  return by === "bluetooth"
    ? "The badge did not connect. Open “Phone” on it and try again. If that does not help, remove the badge in the Bluetooth settings of this device."
    : "The badge did not connect. Another tab or program may be using it. On Linux, your user needs access to serial ports.";
}

async function search(by: "bluetooth" | "usb"): Promise<void> {
  disconnect();
  try {
    const transport = await (by === "bluetooth" ? Bluetooth.choose(showPairing) : Usb.choose());
    if (!transport) {
      openConnect(
        by === "bluetooth"
          ? "No badge chosen. If yours was not in the list, open “Phone” on it and hold it close to this device. “BT off” there means that its Bluetooth is off: press the side button. “In use” means that another device is connected to it. Also check that Bluetooth is on here and that the browser may look for nearby devices."
          : "No badge chosen. If the list was empty, try another cable. Some cables only charge.",
      );
      return;
    }
    if (dialog.open) showStep("Connecting", h("p", {}, "Waiting for the badge."));
    await connect(transport, questions, true);
    reportConnected();
  } catch (error) {
    if (error instanceof DialogClosedError) return;
    const problem = describeFailure(by, error);
    if (dialog.open) openConnect(problem);
    else toast(problem);
  }
}

/** Connects by itself when a badge that the user chose before is on the USB cable. */
export function watchUsb(): void {
  if (!hasSerial) return;
  const connectKnown = async (): Promise<void> => {
    try {
      // Another tab or program may use the badge. Nobody asked for it here yet.
      const known = await Usb.known().catch(() => null);
      if (!known) return;
      await connect(known, questions, false);
      reportConnected();
    } catch (error) {
      if (!(error instanceof DialogClosedError)) openConnect(`${describeError(error)}. Try again.`);
    }
  };
  navigator.serial.addEventListener("connect", () => void connectKnown());
  void connectKnown();
}
