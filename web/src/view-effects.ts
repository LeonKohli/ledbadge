import { connection, press, screen } from "./device.ts";
import { button, choice, h, toast } from "./dom.ts";
import { film } from "./film.ts";
import { type Leds, toLight } from "./leds.ts";
import { DEFAULT_PAGE, encodeName } from "./name.ts";
import { Button, type FormulaError, MAX_FORMULA_BYTES, MenuEntry, StoredObject } from "./protocol.ts";
import { effects, FILM, type Scene } from "./scenes.ts";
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
import { type Option, showPage, tileList } from "./tiles.ts";

const APPS = [
  { app: MenuEntry.Clock, label: "Clock" },
  { app: MenuEntry.Eyes, label: "Eyes" },
  { app: MenuEntry.Snake, label: "Snake" },
] as const;

/** What the badge shows: a scene behind the name, a scene alone, or an app. */
const MODES = ["Behind your name", "On its own", "Apps"] as const;
type Mode = (typeof MODES)[number];

const NEW_PATTERN = "New: sin(x/3+t*3)*sin(y/3+t)";
/** The parameter of a link that shares a pattern. */
const LINK_PARAMETER = "pattern";
/** A `Sync` has opened the game on the badge by then. */
const SNAKE_START_MILLIS = 900;

/** Index of the pattern that is open in the editor. */
let editing: number | null = null;

/** Shows a pattern and opens it in the editor, if the user still has it. */
export function editPattern(line: string): void {
  const index = state.patterns.indexOf(line);
  editing = index < 0 ? null : index;
  show({ pattern: line });
}

export function closePatternEditor(): void {
  editing = null;
}

function currentMode(): Mode {
  if ("app" in showing) return "Apps";
  return "name" in showing ? "Behind your name" : "On its own";
}

/** The scene that runs now, behind the name or alone. */
function currentScene(): Scene | null {
  if ("scene" in showing) return showing.scene;
  return "pattern" in showing ? showing.pattern : state.backdrop;
}

function showAlone(scene: Scene): Showing {
  return typeof scene === "string" ? { pattern: scene } : { scene };
}

/** `panel` is the large display, `builtIn` the patterns that a new badge has. */
export function effectsView(panel: Leds, builtIn: readonly string[]): HTMLElement {
  const view = h("section", { className: "view" });

  const setMode = (mode: Mode): void => {
    const scene = currentScene();
    if (mode === "Apps") show({ app: MenuEntry.Clock });
    else if (mode === "On its own") show(showAlone(scene ?? effects[0]?.scene ?? 0));
    else {
      change({ backdrop: scene });
      show({ name: true });
    }
    render();
    // Rendering replaced the button that had the focus.
    view.querySelector<HTMLElement>('.choice [aria-pressed="true"]')?.focus();
  };

  const sceneOption = (label: string, scene: Scene | null): Option => {
    const isBehind = currentMode() === "Behind your name";
    return {
      label,
      isChosen: currentScene() === scene,
      prepare: async (badge) => {
        if (isBehind) {
          await showPage(badge, { ...(state.pages[0] ?? DEFAULT_PAGE), motion: 0, entrance: 0 }, scene);
          return;
        }
        if (scene === FILM && film) await badge.store(StoredObject.Film, film.bytes);
        // Some patterns are drawn from the name.
        await badge.store(StoredObject.Name, encodeName(state.pages.slice(0, 1)));
        await badge.setSettings(3, 0);
        await showOnBadge(badge, showAlone(scene ?? 0));
      },
      choose: () => {
        if (isBehind) {
          change({ backdrop: scene });
          show({ name: true });
        } else show(showAlone(scene ?? 0));
        render();
        view.querySelector<HTMLElement>('.tile[aria-pressed="true"]')?.focus({ preventScroll: true });
      },
    };
  };

  const appOption = ({ app, label }: (typeof APPS)[number]): Option => ({
    label,
    isChosen: "app" in showing && showing.app === app,
    prepare: async (badge) => {
      await badge.setTime(new Date());
      await showOnBadge(badge, { app });
    },
    choose: () => {
      show({ app });
      render();
      view.querySelector<HTMLElement>('.tile[aria-pressed="true"]')?.focus({ preventScroll: true });
    },
  });

  const scenes = (): HTMLElement[] => {
    const scene = currentScene();
    const chosen = typeof scene === "string" ? state.patterns.indexOf(scene) : -1;
    const isBehind = currentMode() === "Behind your name";
    return [
      h(
        "section",
        {},
        h("h2", {}, "Effects"),
        tileList("Effects", [
          ...(isBehind ? [sceneOption("None", null)] : []),
          ...effects.map((effect) => sceneOption(effect.title, effect.scene)),
          ...(film ? [sceneOption("Your film", FILM)] : []),
        ]).element,
      ),
      h(
        "section",
        {},
        h(
          "header",
          {},
          h("h2", {}, "Patterns"),
          ...(chosen >= 0 ? [button("Edit pattern", "quiet", () => edit(chosen))] : []),
          button("New pattern", "quiet", addPattern),
        ),
        h("p", { className: "note" }, "Each pattern is one formula that you can change."),
        tileList(
          "Patterns",
          state.patterns.map((line) => sceneOption(patternTitle(line), line)),
        ).element,
        ...(missingPatterns().length > 0
          ? [h("div", { className: "actions" }, button("Restore built-in patterns", "", restorePatterns))]
          : []),
      ),
    ];
  };

  const apps = (): HTMLElement[] => [
    h("section", {}, h("h2", {}, "Apps"), tileList("Apps", APPS.map(appOption)).element),
    ...("app" in showing && showing.app === MenuEntry.Snake ? [snakeControls(panel)] : []),
  ];

  const overview = (): HTMLElement[] => {
    const mode = currentMode();
    const picker = choice("What the badge shows", MODES, MODES.indexOf(mode), (index) =>
      setMode(MODES[index] ?? "Behind your name"),
    );
    return [picker, ...(mode === "Apps" ? apps() : scenes())];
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
    view.querySelector("button")?.focus();
  };

  const addPattern = (): void => {
    const patterns = [...state.patterns, NEW_PATTERN];
    if (!patternsFit(patterns)) {
      toast("There is no room on the badge. Delete a pattern first.");
      return;
    }
    if (currentMode() === "Behind your name") change({ patterns, backdrop: NEW_PATTERN });
    else {
      change({ patterns });
      show({ pattern: NEW_PATTERN });
    }
    edit(patterns.length - 1);
  };

  const closeEditor = (): void => {
    closePatternEditor();
    render();
    view.querySelector<HTMLElement>('.tile[aria-pressed="true"]')?.focus();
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
    problem.textContent = error ? describeFormulaError(line, error) : "";
    if (error) return;
    const before = state.patterns[index];
    const patterns = state.patterns.with(index, line);
    if (!patternsFit(patterns)) {
      problem.textContent = "There is no room on the badge. Delete a pattern first.";
      return;
    }
    const isBackdrop = state.backdrop === before;
    const isBehind = isBackdrop && "name" in showing;
    change({ patterns, backdrop: isBackdrop ? line : state.backdrop });
    show(isBehind ? { name: true } : { pattern: line });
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

function describeFormulaError(line: string, error: FormulaError): string {
  if (error === "too long") {
    return `This is too long. At most ${MAX_FORMULA_BYTES} characters fit with the title, fewer if the formula is complex.`;
  }
  const rest = line.slice(error.at);
  return rest ? `Check the formula from here: ${rest}` : "The formula is not complete.";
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
  try {
    await navigator.clipboard.writeText(url);
    toast("Link copied");
  } catch {
    toast("The browser did not allow copying the link.");
  }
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
  // A click comes only when the finger lifts, which is too late for a game. One
  // without a pointer comes from the keyboard or a screen reader.
  const turnButton = (label: string, key: Button): HTMLElement =>
    h(
      "button",
      {
        type: "button",
        onpointerdown: () => steer(key),
        onclick: ({ detail }) => {
          if (detail === 0) steer(key);
        },
      },
      label,
    );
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
