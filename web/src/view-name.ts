import { say } from "./device.ts";
import { button, choice, h, toast } from "./dom.ts";
import { drawingEditor, stopDrawing } from "./drawing.ts";
import { type Leds, still } from "./leds.ts";
import {
  ANIMATIONS,
  DEFAULT_PAGE,
  encodeName,
  FONTS,
  isFont,
  isWide,
  MAX_PAGES,
  type Page,
  type Picture,
  pictureOf,
} from "./name.ts";
import { PIXELS, WIDTH } from "./panel.ts";
import { describeError, RefusedError } from "./protocol.ts";
import { change, changePage, notifyChange, state } from "./state.ts";
import { type Option, showPage, tileList } from "./tiles.ts";

const SECONDS = [3, 5, 8, 15, 30];
const NEW_PAGE_SECONDS = 5;
/** The tiles follow the text after this pause in typing. */
const TYPING_PAUSE_MILLIS = 250;

// This stays when the user goes to another tab of the app and back.
let currentIndex = 0;
/** Whether the user is drawing the picture of the current page. */
let isDrawing = false;
/** Shows the current page as it is now in everything around it: tiles, thumbnails and notes. */
let refreshLook = (): void => {};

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

/** The current page, with an example as long as it is empty. */
function pageForTiles(): Page {
  const page = currentPage();
  return pictureOf(page).width > 0 ? page : { ...page, text: DEFAULT_PAGE.text, picture: null };
}

/** A tile shows the current page with one thing changed, and nothing behind it that would distract. */
function option(label: string, isChosen: boolean, changes: Partial<Page>, preview: Partial<Page>): Option {
  return {
    label,
    isChosen,
    prepare: (badge) => showPage(badge, { ...pageForTiles(), ...changes, ...preview }, null),
    choose: () => {
      changePage(currentIndex, changes);
      refreshLook();
    },
  };
}

function fontOptions(page: Page): Option[] {
  return Object.keys(FONTS)
    .filter(isFont)
    .map((font) => option(font, page.font === font, { font }, { motion: 0, entrance: 0 }));
}

/** The part of the page that fits on the display. */
function beginning(): Picture {
  const { width, levels } = pictureOf(pageForTiles());
  return { width: Math.min(width, WIDTH), levels: levels.slice(0, PIXELS) };
}

function animationOptions(page: Page): Option[] {
  // Pages from a badge can have both an entrance and a motion. The motion is what one sees most of the time.
  const isChosen = (motion: number, entrance: number): boolean =>
    page.motion === motion && (motion > 0 || page.entrance === entrance);
  return ANIMATIONS.map(({ title, motion, entrance }) =>
    // A short stay repeats the entrance often. All of a long name would hide it among what they have in common.
    option(title, isChosen(motion, entrance), { motion, entrance }, { seconds: 1, picture: beginning() }),
  );
}

/** `panel` is the large display, on which the user can draw. */
export function nameView(panel: Leds): HTMLElement {
  const view = h("section", { className: "view" });

  const look = (): HTMLElement[] => {
    const page = currentPage();
    const fonts = page.picture ? null : tileList("Font", fontOptions(page));
    const animations = tileList("Animation", animationOptions(page));
    const note = h("p", { className: "note" });
    const showNote = (): void => {
      note.textContent = isWide(currentPage())
        ? "This is wider than the display, so it moves until its end was shown."
        : "";
    };
    showNote();
    refreshLook = () => {
      fonts?.refresh(fontOptions(currentPage()));
      animations.refresh(animationOptions(currentPage()));
      showNote();
      view.querySelector(".pages")?.replaceWith(pageList());
      const problem = view.querySelector(".problem");
      if (problem) problem.textContent = lengthProblem();
    };
    return [
      ...(fonts ? [h("section", {}, h("h2", {}, "Font"), fonts.element)] : []),
      h("section", {}, h("h2", {}, "Animation"), note, animations.element),
    ];
  };

  const textEditor = (page: Page): HTMLElement => {
    const problem = h("p", { className: "problem", role: "alert" }, lengthProblem());
    const input = h("input", {
      className: "text",
      value: page.text === DEFAULT_PAGE.text ? "" : page.text,
      maxLength: 120,
      placeholder: DEFAULT_PAGE.text,
      autocomplete: "off",
      enterKeyHint: "done",
    });
    let typing: ReturnType<typeof setTimeout> | undefined;
    input.addEventListener("input", () => {
      changePage(currentIndex, { text: input.value });
      problem.textContent = lengthProblem();
      clearTimeout(typing);
      typing = setTimeout(refreshLook, TYPING_PAUSE_MILLIS);
    });
    input.addEventListener("keydown", (event) => {
      if (event.key === "Enter") input.blur();
    });
    const label = state.pages.length > 1 ? "Text of this page" : "Your name";
    return h("div", { className: "field" }, h("label", {}, label, input), problem);
  };

  const pictureActions = (picture: Picture): HTMLElement => {
    const actions = h("div", { className: "actions" });
    // A picture from a badge can be wider than the display, which is all there
    // is to draw on.
    if (picture.width <= WIDTH) {
      actions.append(
        button("Edit drawing", "", () => {
          isDrawing = true;
          render();
        }),
      );
    }
    actions.append(
      button("Replace with text", "", () => {
        const index = currentIndex;
        changePage(index, { picture: null });
        render();
        toast("Drawing deleted", () => {
          changePage(index, { picture });
          render();
        });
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
        view.querySelector("button")?.focus();
      },
    );
  };

  const add = (picture: Picture | null): void => {
    const { font, motion, entrance } = currentPage();
    const page = { ...DEFAULT_PAGE, text: "", picture, font, motion, entrance, seconds: NEW_PAGE_SECONDS };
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
      list.append(
        button("Add page", "quiet", () => add(null)),
        button("Add drawing", "quiet", () => add({ width: WIDTH, levels: Array(PIXELS).fill(0) })),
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
    view.append(...look(), messageForm(panel));
  };
  render();
  return view;
}

/** Shows a text once in between, without changing the name. */
function messageForm(panel: Leds): HTMLElement {
  const input = h("input", {
    maxLength: 60,
    autocomplete: "off",
    enterKeyHint: "send",
    placeholder: "Coffee?",
    ariaLabel: "Message",
  });
  const form = h("form", { className: "message" }, input, h("button", { type: "submit" }, "Show once"));
  form.addEventListener("submit", (event) => {
    event.preventDefault();
    const text = input.value.trim();
    void panel.badge.say(text);
    say(text).catch((error: unknown) => {
      // The status line tells when the connection is lost.
      if (error instanceof RefusedError) toast("Update your badge to show messages.");
    });
  });
  const note = "The badge shows it once and then goes on.";
  return h("section", {}, h("h2", {}, "Message"), h("p", { className: "note" }, note), form);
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
