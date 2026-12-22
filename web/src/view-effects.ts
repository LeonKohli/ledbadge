import { connection, press, screen } from "./device.ts";
import { button, h, toast } from "./dom.ts";
import { Leds, toLight } from "./leds.ts";
import { encodeName } from "./name.ts";
import { Button, MenuEntry, StoredObject } from "./protocol.ts";
import { effects } from "./scenes.ts";
import {
  change,
  patternsFit,
  patternTitle,
  type Showing,
  show,
  showing,
  splitPattern,
  state,
} from "./state.ts";
import { showOnBadge } from "./sync.ts";

const APPS = [
  { app: MenuEntry.Clock, label: "Clock" },
  { app: MenuEntry.Eyes, label: "Eyes" },
  { app: MenuEntry.Snake, label: "Snake" },
] as const;

const NEW_PATTERN = "New: sin(x/3+t*3)*sin(y/3+t)";
/** The parameter of a link that shares a pattern. */
const LINK_PARAMETER = "pattern";
/** A `Sync` has opened the game on the badge by then. */
const SNAKE_START_MILLIS = 900;

/** Index of the pattern that is open in the editor. */
let editing: number | null = null;

function isShown(what: Showing): boolean {
  return JSON.stringify(what) === JSON.stringify(showing);
}

/** `panel` is the large display, `builtIn` the patterns that a new badge has. */
export function effectsView(panel: Leds, builtIn: readonly string[]): HTMLElement {
  const view = h("section", { className: "view" });

  const tile = (label: string, what: Showing): HTMLElement => {
    const element = button("", "tile", () => {
      show(what);
      render();
      // Rendering replaced the tile that had the focus.
      view.querySelector<HTMLElement>('.tile[aria-pressed="true"]')?.focus({ preventScroll: true });
    });
    const leds = new Leds().run(async (badge) => {
      await badge.setTime(new Date());
      await badge.setSettings(3, 0);
      await badge.store(StoredObject.Name, encodeName(state.pages.slice(0, 1)));
      await showOnBadge(badge, what);
    });
    element.ariaPressed = String(isShown(what));
    element.append(leds.canvas, h("span", {}, label));
    return element;
  };

  const overview = (): HTMLElement[] => {
    const chosen = "pattern" in showing ? state.patterns.indexOf(showing.pattern) : -1;
    return [
      h(
        "p",
        { className: "note" },
        "What you choose here fills the display. To run an effect together with your name, choose it as the backdrop under Name.",
      ),
      h("h2", {}, "Apps"),
      h(
        "div",
        { className: "tiles" },
        tile("Name", { name: true }),
        ...APPS.map(({ app, label }) => tile(label, { app })),
      ),
      ...(isShown({ app: MenuEntry.Snake }) ? [snakeControls(panel)] : []),
      h("h2", {}, "Effects"),
      h("div", { className: "tiles" }, ...effects.map(({ title, scene }) => tile(title, { scene }))),
      h(
        "header",
        {},
        h("h2", {}, "Patterns"),
        ...(chosen >= 0 ? [button("Edit pattern", "quiet", () => edit(chosen))] : []),
        button("New pattern", "quiet", addPattern),
      ),
      h(
        "div",
        { className: "tiles" },
        ...state.patterns.map((line) => tile(patternTitle(line), { pattern: line })),
      ),
      ...(missingPatterns().length > 0
        ? [h("div", { className: "actions" }, button("Restore built-in patterns", "", restorePatterns))]
        : []),
    ];
  };

  const missingPatterns = (): string[] => {
    const formulas = new Set(state.patterns.map((line) => splitPattern(line).formula));
    return builtIn.filter((line) => !formulas.has(splitPattern(line).formula));
  };

  const restorePatterns = (): void => {
    const patterns = [...state.patterns, ...missingPatterns()];
    if (patternsFit(patterns)) change({ patterns });
    else toast("There is no room on the badge. Delete some patterns first.");
    render();
  };

  const edit = (index: number): void => {
    editing = index;
    render();
  };

  const addPattern = (): void => {
    const patterns = [...state.patterns, NEW_PATTERN];
    if (!patternsFit(patterns)) {
      toast("There is no room on the badge. Delete a pattern first.");
      return;
    }
    change({ patterns });
    show({ pattern: NEW_PATTERN });
    edit(patterns.length - 1);
  };

  const closeEditor = (): void => {
    editing = null;
    render();
  };

  const render = (): void => {
    const isEditing = editing !== null && state.patterns[editing] !== undefined;
    view.replaceChildren(...(isEditing ? patternEditor(panel, editing ?? 0, closeEditor) : overview()));
  };
  render();
  return view;
}

function patternEditor(panel: Leds, index: number, close: () => void): HTMLElement[] {
  const parts = splitPattern(state.patterns[index] ?? "");
  const title = h("input", { value: parts.title, maxLength: 20, autocomplete: "off" });
  const formula = h("textarea", {
    value: parts.formula,
    rows: 4,
    maxLength: 150,
    spellcheck: false,
    autocapitalize: "off",
  });
  const problem = h("p", { className: "problem", role: "alert" });

  const update = async (): Promise<void> => {
    // `splitPattern` would not recognise a title with one of these.
    const name = title.value.replace(/[:?]/g, "").trim();
    const text = formula.value.replace(/\s+/g, " ").trim();
    const line = name ? `${name}: ${text}` : text;
    const error = text === "" ? { at: line.length } : await panel.badge.tryFormula(line);
    if (error === "too long") problem.textContent = "This formula is too long.";
    else if (error) {
      const rest = line.slice(error.at);
      problem.textContent = rest ? `Check the formula from here: ${rest}` : "The formula is not complete.";
    } else problem.textContent = "";
    if (error) return;
    const before = state.patterns[index];
    const patterns = state.patterns.with(index, line);
    if (!patternsFit(patterns)) {
      problem.textContent = "There is no room on the badge. Delete a pattern first.";
      return;
    }
    change({ patterns, backdrop: state.backdrop === before ? line : state.backdrop });
    show({ pattern: line });
  };
  title.addEventListener("input", () => void update());
  formula.addEventListener("input", () => void update());

  const remove = (): void => {
    const { patterns, backdrop } = state;
    const line = patterns[index] ?? "";
    const wasBackdrop = backdrop === line;
    change({ patterns: patterns.toSpliced(index, 1), backdrop: wasBackdrop ? null : backdrop });
    show({ name: true });
    close();
    toast(`“${patternTitle(line)}” deleted`, () => {
      change({
        patterns: state.patterns.toSpliced(index, 0, line),
        backdrop: wasBackdrop ? line : state.backdrop,
      });
      close();
    });
  };

  return [
    h("header", {}, h("h2", {}, "Edit pattern"), button("Done", "primary", close)),
    h("label", {}, "Title", title),
    h("label", {}, "Formula", formula),
    problem,
    h("details", {}, h("summary", {}, "What a formula can use"), formulaHelp()),
    h(
      "div",
      { className: "actions" },
      button("Share", "", () => void share(state.patterns[index] ?? "")),
      button("Delete pattern", "", remove),
    ),
  ];
}

function formulaHelp(): HTMLElement {
  const list = h("dl");
  for (const [names, meaning] of [
    ["x, y, t", "Column 0 to 43, row 0 to 10, seconds"],
    ["i, h, m, s", "Number of the pixel, hour, minute, second"],
    ["last(x,y)", "Pixel in the previous frame, for fire, trails and echoes"],
    ["near(x,y)", "Sum of the eight pixels around it in the previous frame"],
    ["name(x,y)", "Pixel of your name, to bend it or set it on fire"],
    [
      "sin cos abs floor sqrt random hypot atan2 min max",
      "As in JavaScript, except that random(a) always gives the same number for the same a",
    ],
    ["+ - * / % < > == != && || ! & | ^ ~ << >> a ? b : c", "Arithmetic, comparison, bits and conditions"],
  ] as const) {
    list.append(h("dt", {}, names), h("dd", {}, meaning));
  }
  const intro =
    "The formula runs 50 times a second for every pixel. Its result is the brightness of the pixel, from 0 to 1.";
  return h("div", {}, h("p", {}, intro), list);
}

/** Shares a link that adds the pattern to the app of whoever opens it. */
async function share(line: string): Promise<void> {
  const url = `${location.origin}${location.pathname}?${LINK_PARAMETER}=${encodeURIComponent(line)}#effects`;
  if (navigator.maxTouchPoints > 0 && "share" in navigator) {
    // It rejects when the user closes the list of apps.
    await navigator.share({ title: patternTitle(line), url }).catch(() => {});
    return;
  }
  await navigator.clipboard.writeText(url);
  toast("Link copied");
}

/** Adds the pattern of a shared link, if the page was opened with one. */
export async function addSharedPattern(panel: Leds): Promise<void> {
  const line = new URLSearchParams(location.search).get(LINK_PARAMETER)?.replace(/\s+/g, " ").trim();
  if (!line) return;
  history.replaceState(null, "", `${location.pathname}#effects`);
  if (state.patterns.includes(line)) show({ pattern: line });
  else if ((await panel.badge.tryFormula(line)) !== null) toast("The pattern in this link is not valid.");
  else if (!patternsFit([...state.patterns, line])) {
    toast("There is no room for the pattern. Delete another one and open the link again.");
  } else {
    change({ patterns: [...state.patterns, line] });
    show({ pattern: line });
  }
}

function snakeControls(panel: Leds): HTMLElement {
  const steer = (key: Button): void => {
    // Players look at the badge, so they need to feel the button.
    navigator.vibrate?.(12);
    void panel.badge.press(key);
    press(key).catch(() => {});
  };
  // A click comes only when the finger lifts, which is too late for a game.
  const turnButton = (label: string, key: Button): HTMLElement =>
    h("button", { type: "button", onpointerdown: () => steer(key) }, label);
  const controls = h(
    "div",
    { className: "snake" },
    turnButton("Turn left", Button.Top),
    turnButton("Turn right", Button.Side),
  );
  const keys = new AbortController();
  window.addEventListener(
    "keydown",
    (event) => {
      if (!controls.isConnected) keys.abort();
      else if (event.key === "ArrowLeft") steer(Button.Top);
      else if (event.key === "ArrowRight") steer(Button.Side);
    },
    { signal: keys.signal },
  );
  // The game on the badge is another one than in the preview, so with a badge
  // the display copies what that one shows.
  const copyScreen = async (): Promise<void> => {
    try {
      while (controls.isConnected) {
        const levels = await screen();
        if (!levels) break;
        panel.override = toLight(levels);
      }
    } catch {
      // The status line tells when the connection is lost.
    }
    panel.override = null;
  };
  if (connection.kind === "connected") setTimeout(() => void copyScreen(), SNAKE_START_MILLIS);
  return controls;
}
