type Child = Node | string;

/** Creates an element with properties and children. */
export function h<K extends keyof HTMLElementTagNameMap>(
  tag: K,
  properties: Partial<HTMLElementTagNameMap[K]> = {},
  ...children: Child[]
): HTMLElementTagNameMap[K] {
  const element = Object.assign(document.createElement(tag), properties);
  element.append(...children);
  return element;
}

export function button(label: string, className: string, onclick: () => void): HTMLButtonElement {
  return h("button", { type: "button", className, onclick }, label);
}

/** Whether a click on a link opens it here, not in another tab or window. */
export function isPlainClick(event: MouseEvent): boolean {
  return !(event.ctrlKey || event.metaKey || event.shiftKey);
}

/** A row of buttons, one of which is chosen. */
export function choice(
  label: string,
  options: readonly string[],
  chosen: number,
  choose: (index: number) => void,
): HTMLElement {
  const mark = (index: number): void => {
    buttons.forEach((other, i) => {
      other.ariaPressed = String(i === index);
    });
  };
  const buttons = options.map((option, index) =>
    button(option, "", () => {
      mark(index);
      choose(index);
    }),
  );
  mark(chosen);
  return h("div", { className: "choice", role: "group", ariaLabel: label }, ...buttons);
}

export function byId<T extends HTMLElement>(id: string, type: new () => T): T {
  const found = document.getElementById(id);
  if (!(found instanceof type)) throw new Error(`#${id} is missing in index.html`);
  return found;
}

const TOAST_MILLIS = 7000;
let toastTimer: ReturnType<typeof setTimeout> | undefined;

/** Shows a short message, with a button to undo what it reports. */
export function toast(message: string, undo?: () => void): void {
  hideToast();
  const place = byId("toast", HTMLElement);
  place.append(h("span", {}, message));
  if (undo) {
    place.append(
      button("Undo", "quiet", () => {
        hideToast();
        undo();
      }),
    );
  }
  toastTimer = setTimeout(hideToast, TOAST_MILLIS);
}

export function hideToast(): void {
  clearTimeout(toastTimer);
  byId("toast", HTMLElement).replaceChildren();
}
