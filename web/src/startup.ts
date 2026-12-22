/** Runs before the rest of the app loads, so it has to be the first import. */

import { button, byId, h } from "./dom.ts";
import { load } from "./storage.ts";

// Someone with a design of their own comes to work on it. The logo still leads to the front page.
if (location.hash === "" && load("badge") !== null) location.replace("#name");

function showFailure(): void {
  // main.ts removes the loading text as soon as everything has started.
  if (!document.getElementById("loading")) return;
  byId("toast", HTMLElement).replaceChildren(
    h("span", {}, "The badges could not start. Check your connection and reload the page."),
    button("Reload", "", () => location.reload()),
  );
}

addEventListener("error", showFailure);
addEventListener("unhandledrejection", showFailure);
