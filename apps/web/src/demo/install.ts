/**
 * Points this page's real app at the in-browser demo server: `/api` requests,
 * the gateway socket, storage and history. Runs once, inside the `/demo`
 * frame only, before the app makes its first request.
 */
import { AppGateway, setAppGateway } from "../gateway/client";
import { THEME_STORAGE_KEY } from "../theme/themes";
import { DemoServer } from "./server";
import { DemoSocket } from "./socket";

let installed: DemoServer | undefined;

/** Same-origin storage is shared with the visitor's real Caper tabs: keep the demo's in memory. */
function memoryStorage(): Storage {
  const values = new Map<string, string>();
  try {
    // Read (never write) the visitor's theme so the demo matches it.
    const theme = window.localStorage.getItem(THEME_STORAGE_KEY);
    if (theme) values.set(THEME_STORAGE_KEY, theme);
  } catch {
    /* Storage is optional. */
  }
  const storage = {
    get length() {
      return values.size;
    },
    key: (index: number) => [...values.keys()][index] ?? null,
    getItem: (key: string) => values.get(key) ?? null,
    setItem: (key: string, value: string) => void values.set(key, String(value)),
    removeItem: (key: string) => void values.delete(key),
    clear: () => values.clear(),
  };
  // `Object.keys(localStorage)` lists stored keys in a real Storage; mirror that.
  return new Proxy(storage, {
    ownKeys: (target) => [...Reflect.ownKeys(target), ...values.keys()],
    getOwnPropertyDescriptor: (target, key) =>
      typeof key === "string" && values.has(key) && !(key in target)
        ? { configurable: true, enumerable: true, value: values.get(key) }
        : Reflect.getOwnPropertyDescriptor(target, key),
  }) as Storage;
}

export function installDemo() {
  if (installed) return installed;
  const server = new DemoServer(window.location.origin);
  installed = server;

  Object.defineProperty(window, "localStorage", { configurable: true, value: memoryStorage() });
  Object.defineProperty(window, "sessionStorage", { configurable: true, value: memoryStorage() });

  // The frame shares the homepage's session history: in-app navigation must
  // not add Back entries to the visitor's page, so the URL stays /demo.
  window.history.pushState = () => undefined;
  window.history.replaceState = () => undefined;

  // Voice is not part of the demo: never ask the visitor for their microphone.
  if (navigator.mediaDevices)
    navigator.mediaDevices.getUserMedia = () =>
      Promise.reject(new DOMException("The demo does not use your microphone.", "NotAllowedError"));

  const realFetch = window.fetch.bind(window);
  window.fetch = (input, init) => {
    const request = new Request(input, init);
    const url = new URL(request.url);
    if (url.origin === window.location.origin && url.pathname.startsWith("/api/")) return server.handle(request);
    return realFetch(input, init);
  };

  setAppGateway(new AppGateway(() => new DemoSocket(server)));

  // The homepage pauses the demo while it is off screen.
  window.addEventListener("message", (event) => {
    if (event.origin !== window.location.origin) return;
    const data = event.data as { type?: unknown; visible?: unknown } | null;
    if (data?.type === "caper-demo-visibility") server.setPaused(data.visible === false);
  });

  // Escape that no menu or dialog in the app used closes the homepage's window.
  window.addEventListener("keydown", (event) => {
    if (event.key === "Escape" && !event.defaultPrevented && window.parent !== window)
      window.parent.postMessage({ type: "caper-demo-escape" }, window.location.origin);
  });

  server.start();
  return server;
}
