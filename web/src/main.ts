import "./startup.ts";
import { initBaseline } from "./baseline.ts";
import { openConnect, watchUsb } from "./connect.ts";
import { connection, onConnection } from "./device.ts";
import { button, byId, hideToast } from "./dom.ts";
import { restoreFilm } from "./film.ts";
import { Leds } from "./leds.ts";
import { loadFonts } from "./name.ts";
import { describeError } from "./protocol.ts";
import { notifyChange, onChange, restore, state } from "./state.ts";
import { desiredContent, readStored, Sync } from "./sync.ts";
import { badgeView } from "./view-badge.ts";
import { addSharedPattern, effectsView } from "./view-effects.ts";
import { filmView } from "./view-film.ts";
import { leaveNameView, nameView, pagesFromCurrent } from "./view-name.ts";

// The large display is a simulated badge, new at first. It has the built-in
// patterns and the version of the bundled firmware, because all crates share one.
const panel = new Leds(byId("panel", HTMLCanvasElement));
const [, factory, { version }] = await Promise.all([
  loadFonts(),
  readStored(panel.badge),
  panel.badge.hello(),
]);
const builtInPatterns = factory.patterns.split("\n");
restore(builtInPatterns);
initBaseline(factory.patterns);
restoreFilm();
await addSharedPattern(panel);
await panel.badge.setTime(new Date());

const views = {
  name: () => nameView(panel),
  effects: () => effectsView(panel, builtInPatterns),
  film: () => filmView(panel),
  badge: () => badgeView(version),
};
type Tab = keyof typeof views;
const isTab = (name: string): name is Tab => Object.hasOwn(views, name);
let openTab: Tab = "name";

const preview = new Sync(
  panel.badge,
  factory,
  () => {
    const content = desiredContent(pagesFromCurrent());
    return openTab === "name" ? { ...content, showing: { name: true } } : content;
  },
  0,
  () => {},
);
onChange(() => preview.push());

const main = byId("view", HTMLElement);
const tabs = byId("tabs", HTMLElement).querySelectorAll("a");

function openView(): void {
  const wanted = location.hash.slice(1);
  openTab = isTab(wanted) ? wanted : "name";
  leaveNameView(panel);
  main.replaceChildren(views[openTab]());
  for (const tab of tabs) tab.ariaCurrent = tab.hash === `#${openTab}` ? "page" : null;
  preview.push();
  scrollTo(0, 0);
}
openView();
window.addEventListener("hashchange", () => {
  // Its undo button belongs to the view that is closed now.
  hideToast();
  openView();
});
// Another browser tab saved something.
window.addEventListener("storage", ({ key }) => {
  if (key === "badge") restore(state.patterns);
  else if (key === "film") restoreFilm();
  else return;
  notifyChange();
  openView();
});

const statusLine = byId("status", HTMLElement);
const connectionPlace = byId("connection", HTMLElement);
let kindBefore = connection.kind;

function showConnection(): void {
  // Connecting may have changed name and patterns. After a reconnect they are
  // the same, and opening the view again would interrupt the user.
  if (connection.kind === "connected" && kindBefore !== "connected" && kindBefore !== "reconnecting") {
    openView();
  }
  kindBefore = connection.kind;
  connectionPlace.replaceChildren();
  delete statusLine.dataset.kind;
  if (connection.kind === "reconnecting") {
    statusLine.textContent = "Connection lost, reconnecting";
    return;
  }
  if (connection.kind !== "connected") {
    const isLost = connection.kind === "lost";
    statusLine.textContent = isLost ? "Connection lost" : "No badge connected";
    connectionPlace.append(button(isLost ? "Reconnect" : "Connect", "primary", () => openConnect()));
    return;
  }
  const { hello, progress } = connection;
  statusLine.dataset.kind = progress instanceof Error ? "problem" : "connected";
  if (progress instanceof Error) statusLine.textContent = `${describeError(progress)}.`;
  else if (typeof progress === "number") {
    statusLine.textContent = `Sending film, ${Math.floor(progress * 100)} %`;
  } else statusLine.textContent = progress === "waiting" ? "Sending" : "Badge is up to date";
  connectionPlace.textContent = `Battery ${hello.percent} %`;
}
onConnection(showConnection);
showConnection();
watchUsb();
