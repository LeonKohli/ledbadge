/** Stands in for what the modules under test need from a browser. */

// Bun imports a file as its path, which `fetch` does not accept.
globalThis.fetch = Object.assign(async (path: unknown) => new Response(Bun.file(String(path))), {
  preconnect: () => {},
});

const entries = new Map<string, string>();
Object.defineProperty(globalThis, "localStorage", {
  value: {
    getItem: (key: string) => entries.get(key) ?? null,
    setItem: (key: string, value: string) => entries.set(key, value),
    removeItem: (key: string) => entries.delete(key),
  },
});
