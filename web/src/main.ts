import "./startup.ts";
import { initBaseline } from "./baseline.ts";
import { openConnect, watchUsb } from "./connect.ts";
import { hop, wakeCreature } from "./creature.ts";
import { connection, onBadgeButtons, onConnection } from "./device.ts";
import { byId, hideToast, isPlainClick } from "./dom.ts";
import { restoreFilm } from "./film.ts";
import { growFur } from "./fur.ts";
import { initHome, refreshHome, showingAtHome } from "./home.ts";
import { Leds } from "./leds.ts";
import { loadFonts } from "./name.ts";
import { type Button, describeError, isNewer } from "./protocol.ts";
import { sceneOf } from "./scenes.ts";
import { change, hasUserContent, notifyChange, onChange, restore, show, showing, state } from "./state.ts";
import { type Content, desiredContent, type Known, readStored, Sync } from "./sync.ts";
import { badgeView } from "./view-badge.ts";
import { addSharedPattern, closePatternEditor, effectsView, isPatternEditorOpen } from "./view-effects.ts";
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

const views = {
  name: () => nameView(panel),
  effects: () => effectsView(panel, builtInPatterns),
  film: () => filmView(panel),
  badge: () => badgeView(version),
};
type Tab = keyof typeof views;
const isTab = (name: string): name is Tab => Object.hasOwn(views, name);
/** The tab of the editor that a hash opens. Null stands for the front page. */
const tabOf = (hash: string): Tab | null => {
  const name = hash.slice(1);
  return isTab(name) ? name : null;
};
let openTab = tabOf(location.hash);

const contentForPreview = (): Content =>
  openTab === null
    ? { ...desiredContent(), showing: showingAtHome() }
    : desiredContent(openTab === "name" ? pagesFromCurrent() : undefined);
const known: Known = factory;
const preview = new Sync(panel.badge, known, contentForPreview, 0, () => {});

/** Whether the buttons may have led the preview to another screen than the app chose. */
let isAstray = false;
let isFromButton = false;
onChange(() => {
  if (isAstray && !isFromButton) {
    delete known.showing;
    isAstray = false;
  }
  preview.push();
});

/** Shows what a button has changed, but leaves a formula alone that is being typed. */
function showNewSettings(): void {
  if (openTab === "badge" || (openTab === "effects" && !isPatternEditorOpen())) openView();
}

/** The buttons on the creature do what they do on a real badge. The app takes over the settings that they change. */
async function pressButton(key: Button): Promise<void> {
  await panel.badge.press(key);
  isAstray = true;
  const { brightness, backdrop } = await panel.badge.settings();
  if (brightness === known.brightness && backdrop === known.backdrop) return;
  Object.assign(known, { brightness, backdrop });
  // Someone who only tries the buttons has made nothing worth keeping.
  if (!hasUserContent) return;
  isFromButton = true;
  change({ brightness, backdrop: sceneOf(backdrop, state.patterns) });
  isFromButton = false;
  showNewSettings();
}
wakeCreature(panel, (key) => void pressButton(key));
const stage = document.querySelector<HTMLElement>("#creature .creature");
// A finger scrolls and does not hover, so on phones the creature stays a picture.
const canStroke = "(hover: hover) and (pointer: fine) and (prefers-reduced-motion: no-preference)";
if (stage && matchMedia(canStroke).matches) {
  growFur(stage).catch((error: unknown) => console.info("The creature stays a picture.", error));
}

const view = byId("view", HTMLElement);
const tabs = byId("tabs", HTMLElement).querySelectorAll("a");
const homeTitle = document.title;

function openView(): void {
  openTab = tabOf(location.hash);
  // Under Name, the badge shows the name, so that the preview and a connected badge agree.
  if (openTab === "name" && !("name" in showing)) show({ name: true });
  leaveNameView(panel);
  view.replaceChildren(...(openTab ? [views[openTab]()] : []));
  for (const tab of tabs) tab.ariaCurrent = tab.hash === `#${openTab}` ? "page" : null;
  document.title = openTab ? "Badge editor - ledbadge" : homeTitle;
  preview.push();
  // On the front page, the hash can lead to a section.
  if (openTab) scrollTo(0, 0);
  else {
    refreshHome();
    closePatternEditor();
  }
}
initHome(builtInPatterns, version);
byId("loading", HTMLElement).remove();
openView();
window.addEventListener("hashchange", () => {
  // Its undo button belongs to the view that is closed now.
  hideToast();
  openView();
});

// The creature moves over when the front page changes to the editor and back.
document.addEventListener("click", (event) => {
  const link =
    event.target instanceof Element ? event.target.closest<HTMLAnchorElement>('a[href^="#"]') : null;
  if (!link || !isPlainClick(event) || !("startViewTransition" in document)) return;
  if ((tabOf(link.hash) === null) === (openTab === null)) return;
  event.preventDefault();
  const transition = document.startViewTransition(async () => {
    // After a double click, the first one has already opened it.
    if (location.hash === link.hash) return;
    const opened = new Promise((resolve) => addEventListener("hashchange", resolve, { once: true }));
    location.hash = link.hash;
    await opened;
  });
  // It rejects when another click cuts the movement short.
  transition.ready.catch(() => {});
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
const connectButton = byId("connect-badge", HTMLButtonElement);
connectButton.addEventListener("click", () => {
  if (connection.kind === "lost" && connection.retry) connection.retry();
  else openConnect();
});
let kindBefore = connection.kind;

function describeConnection(): string {
  switch (connection.kind) {
    case "none":
      return "";
    case "lost":
      return "Connection lost";
    case "reconnecting":
      return "Reconnecting";
    case "connected": {
      const { progress } = connection;
      if (progress instanceof Error) return `${describeError(progress)}.`;
      if (typeof progress === "number") return `Sending film, ${Math.floor(progress * 100)} %`;
      if (progress === "waiting") return "Sending";
      const isOutdated = isNewer(version, connection.hello.version);
      // An older firmware stores what it does not know, but cannot show it.
      return isOutdated ? "Saved. Update your badge to see everything" : "Saved on your badge";
    }
  }
}

function showConnection(): void {
  const { kind } = connection;
  // Connecting may have changed name and patterns. After a reconnect they are
  // the same, and opening the view again would interrupt the user.
  if (kind === "connected" && kindBefore !== "connected" && kindBefore !== "reconnecting") {
    openView();
    hop();
  }
  kindBefore = kind;
  const isDone = kind === "connected" && connection.progress === "done";
  statusLine.dataset.kind = isDone ? "done" : kind;
  statusLine.textContent = describeConnection();
  connectButton.hidden = kind === "connected";
  connectButton.textContent = kind === "lost" ? "Reconnect" : "Connect badge";
}
onConnection(showConnection);
onBadgeButtons(showNewSettings);
showConnection();
watchUsb();
