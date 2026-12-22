import { button, choice, h, toast } from "./dom.ts";
import { drawingEditor, stopDrawing } from "./drawing.ts";
import { film } from "./film.ts";
import { Leds, still } from "./leds.ts";
import {
  DEFAULT_PAGE,
  ENTRANCES,
  encodeName,
  FONTS,
  isFont,
  MAX_PAGES,
  MOTIONS,
  type Page,
  type Picture,
  pictureOf,
  scrolls,
} from "./name.ts";
import { PIXELS, WIDTH } from "./panel.ts";
import { describeError, StoredObject } from "./protocol.ts";
import { effects, FILM, type Scene } from "./scenes.ts";
import { change, changePage, notifyChange, patternTitle, show, state } from "./state.ts";

const ASPECTS = ["Font", "Entrance", "Motion", "Backdrop"] as const;
type Aspect = (typeof ASPECTS)[number];
const SECONDS = [3, 5, 8, 15, 30];
const NEW_PAGE_SECONDS = 5;
/** The tiles follow the text after this pause in typing. */
const TYPING_PAUSE_MILLIS = 250;

// These stay when the user goes to another tab of the app and back.
let currentIndex = 0;
let aspect: Aspect = "Entrance";

/** Whether the user is drawing the picture of the current page. */
let isDrawing = false;

/** The pages in the order for the preview, which starts with the one that is being edited. */
export function pagesFromCurrent(): Page[] {
  return [...state.pages.slice(currentIndex), ...state.pages.slice(0, currentIndex)];
}

/** Has to be called before another view uses the large display. */
export function leaveNameView(panel: Leds): void {
  isDrawing = false;
  stopDrawing(panel);
}

function currentPage(): Page {
  // Connecting a badge or another browser tab can replace the pages by fewer.
  currentIndex = Math.min(currentIndex, state.pages.length - 1);
  return state.pages[currentIndex] ?? DEFAULT_PAGE;
}

/** A tile that shows the current page with one thing changed. */
interface Option {
  label: string;
  isChosen: boolean;
  changes: Partial<Page>;
  backdrop?: Scene | null;
  choose: () => void;
}

function options(page: Page): Option[] {
  switch (aspect) {
    case "Font":
      return Object.keys(FONTS)
        .filter(isFont)
        .map((font) => ({
          label: font,
          isChosen: page.font === font,
          changes: { font },
          choose: () => changePage(currentIndex, { font }),
        }));
    case "Entrance":
      return ENTRANCES.map((label, entrance) => ({
        label,
        isChosen: page.entrance === entrance,
        // A short stay repeats the entrance often.
        changes: { entrance, seconds: 1 },
        choose: () => changePage(currentIndex, { entrance }),
      }));
    case "Motion":
      return MOTIONS.map((label, motion) => ({
        label,
        isChosen: page.motion === motion,
        changes: { motion, entrance: 0 },
        choose: () => changePage(currentIndex, { motion }),
      }));
    case "Backdrop":
      return [
        { label: "None", scene: null },
        ...effects.map(({ title, scene }) => ({ label: title, scene })),
        ...(film ? [{ label: "Your film", scene: FILM }] : []),
        ...state.patterns.map((line) => ({ label: patternTitle(line), scene: line })),
      ].map(({ label, scene }) => ({
        label,
        isChosen: state.backdrop === scene,
        changes: { entrance: 0 },
        backdrop: scene,
        choose: () => {
          change({ backdrop: scene });
          show({ name: true });
        },
      }));
  }
}

/** Makes a simulated badge show what `option` would look like. */
function showOption(leds: Leds, option: Option): void {
  leds.run(async (badge) => {
    const page = { ...currentPage(), ...option.changes };
    const { backdrop = null } = option;
    const isPattern = typeof backdrop === "string";
    if (backdrop === FILM && film) await badge.store(StoredObject.Film, film.bytes);
    if (isPattern) await badge.store(StoredObject.Patterns, new TextEncoder().encode(backdrop));
    // This badge has only the one pattern, whose number is 1.
    await badge.setSettings(3, isPattern ? 1 : (backdrop ?? 0));
    await badge.store(StoredObject.Name, encodeName([page]));
  });
}

/** `panel` is the large display, on which the user can draw. */
export function nameView(panel: Leds): HTMLElement {
  const view = h("section", { className: "view" });
  /** In the order of `options`. */
  let tiles: Leds[] = [];

  const refreshTiles = (): void => {
    options(currentPage()).forEach((option, i) => {
      const leds = tiles[i];
      if (leds) showOption(leds, option);
    });
  };

  const aspectSection = (): HTMLElement => {
    const page = currentPage();
    const available = ASPECTS.filter((name) => name !== "Font" || !page.picture);
    if (!available.includes(aspect)) aspect = "Entrance";
    const grid = h("div", { className: "tiles" });
    tiles = options(page).map((option) => {
      const leds = new Leds();
      showOption(leds, option);
      const tile = button("", "tile", () => {
        for (const other of grid.children) other.ariaPressed = String(other === tile);
        option.choose();
      });
      tile.ariaPressed = String(option.isChosen);
      tile.append(leds.canvas, h("span", {}, option.label));
      grid.append(tile);
      return leds;
    });
    const picker = choice("What to change", available, available.indexOf(aspect), (index) => {
      aspect = available[index] ?? "Entrance";
      render();
      // Rendering replaced the button that had the focus.
      view.querySelector<HTMLElement>('.aspect .choice [aria-pressed="true"]')?.focus();
    });
    let note = "";
    if (aspect === "Entrance" && scrolls(page)) {
      note = "This text scrolls because it is wider than the display. Entrances work with short text only.";
    } else if (aspect === "Backdrop") {
      note = "The backdrop runs together with your name, on every page.";
    }
    return h("div", { className: "aspect" }, picker, h("p", { className: "note" }, note), grid);
  };

  const textEditor = (page: Page): HTMLElement => {
    const problem = h("p", { className: "problem", role: "alert" }, lengthProblem());
    const input = h("input", {
      className: "text",
      value: page.text,
      maxLength: 120,
      placeholder: DEFAULT_PAGE.text,
      ariaLabel: "Text",
      autocomplete: "off",
      enterKeyHint: "done",
    });
    let typing: ReturnType<typeof setTimeout> | undefined;
    let wasScrolling = scrolls(page);
    input.addEventListener("input", () => {
      changePage(currentIndex, { text: input.value });
      problem.textContent = lengthProblem();
      clearTimeout(typing);
      typing = setTimeout(() => {
        refreshTiles();
        // The note about scrolling has to appear or disappear.
        const isScrolling = scrolls(currentPage());
        if (isScrolling !== wasScrolling) view.querySelector(".aspect")?.replaceWith(aspectSection());
        wasScrolling = isScrolling;
        view.querySelector(".pages")?.replaceWith(pageList());
      }, TYPING_PAUSE_MILLIS);
    });
    input.addEventListener("keydown", (event) => {
      if (event.key === "Enter") input.blur();
    });
    return h("div", {}, input, problem);
  };

  const pictureActions = (picture: Picture): HTMLElement => {
    const actions = h("div", { className: "actions" });
    // A picture from a badge can be wider than the display, which is all there
    // is to draw on.
    if (picture.width <= WIDTH) {
      actions.append(
        button("Edit picture", "", () => {
          isDrawing = true;
          render();
        }),
      );
    }
    actions.append(
      button("Replace with text", "", () => {
        changePage(currentIndex, { picture: null });
        render();
      }),
    );
    return actions;
  };

  const editor = (): HTMLElement => {
    const page = currentPage();
    if (!page.picture) return textEditor(page);
    if (!isDrawing) return pictureActions(page.picture);
    return drawingEditor(
      panel,
      page.picture,
      (picture) => changePage(currentIndex, { picture }),
      () => {
        isDrawing = false;
        render();
      },
    );
  };

  const add = (picture: Picture | null): void => {
    const { font, entrance } = currentPage();
    const page = { ...DEFAULT_PAGE, text: "", picture, font, entrance, seconds: NEW_PAGE_SECONDS };
    currentIndex = state.pages.length;
    isDrawing = picture !== null;
    change({ pages: [...state.pages, page] });
    render();
    if (!isDrawing) view.querySelector<HTMLInputElement>(".text")?.focus();
  };

  const remove = (): void => {
    const page = currentPage();
    const index = currentIndex;
    change({ pages: state.pages.toSpliced(index, 1) });
    render();
    toast("Page deleted", () => {
      change({ pages: state.pages.toSpliced(index, 0, page) });
      render();
    });
  };

  const pageList = (): HTMLElement => {
    const list = h("div", { className: "pages" });
    if (state.pages.length > 1) {
      state.pages.forEach((page, i) => {
        const thumbnail = button("", "page", () => {
          currentIndex = i;
          isDrawing = false;
          // The preview starts with the current page.
          notifyChange();
          render();
        });
        thumbnail.ariaPressed = String(i === currentIndex);
        thumbnail.ariaLabel = `Page ${i + 1}${page.text ? `: ${page.text}` : ""}`;
        thumbnail.append(still(pictureOf(page).levels));
        list.append(thumbnail);
      });
    }
    if (state.pages.length < MAX_PAGES) {
      if (state.pages.length === 1) list.append(h("span", { className: "note" }, "Add a page:"));
      list.append(
        button("+ Text", "quiet", () => add(null)),
        button("+ Picture", "quiet", () => add({ width: WIDTH, levels: Array(PIXELS).fill(0) })),
      );
    }
    return list;
  };

  const timing = (): HTMLElement => {
    const { seconds } = currentPage();
    return h(
      "div",
      { className: "timing" },
      h("span", {}, "Show this page for"),
      choice(
        "Duration",
        SECONDS.map((option) => `${option} s`),
        SECONDS.findIndex((option) => option >= seconds),
        (index) => changePage(currentIndex, { seconds: SECONDS[index] ?? NEW_PAGE_SECONDS }),
      ),
      button("Delete page", "quiet", remove),
    );
  };

  const render = (): void => {
    const hasSeveral = state.pages.length > 1;
    // Otherwise the pointer would go on drawing over the page that comes now.
    stopDrawing(panel);
    view.replaceChildren(...(hasSeveral ? [pageList(), editor()] : [editor(), pageList()]));
    if (isDrawing) return;
    if (hasSeveral) view.append(timing());
    view.append(aspectSection());
  };
  render();
  return view;
}

/** Says that the pages are too long for the badge, or nothing. */
function lengthProblem(): string {
  try {
    encodeName(state.pages);
    return "";
  } catch (error) {
    return `${describeError(error)}.`;
  }
}
