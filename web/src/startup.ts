/** Replaces the loading text if the app fails to start. It has to be the first import to catch errors in the others. */

const loading = document.getElementById("loading");

function showFailure(): void {
  // The first view replaces the loading text.
  if (!loading?.isConnected) return;
  const reload = document.createElement("button");
  reload.type = "button";
  reload.textContent = "Reload";
  reload.addEventListener("click", () => location.reload());
  loading.replaceChildren("The app could not start. Check your connection and reload the page. ", reload);
}

addEventListener("error", showFailure);
addEventListener("unhandledrejection", showFailure);
