/** Which app and release sent an API request, for the API's request logs. */
export const CLIENT_LABEL = `web/${__SOURCE_REVISION__ || "dev"}`;

/**
 * Sends {@link CLIENT_LABEL} as `x-caper-client` with every same-origin API
 * request from this page. Other origins (storage uploads, GIFs) get nothing.
 */
export function labelApiRequests() {
  const fetch = window.fetch.bind(window);
  window.fetch = (input, init) => {
    const url = new URL(input instanceof Request ? input.url : String(input), window.location.href);
    if (url.origin !== window.location.origin || !url.pathname.startsWith("/api/")) return fetch(input, init);
    const headers = new Headers(init?.headers ?? (input instanceof Request ? input.headers : undefined));
    headers.set("x-caper-client", CLIENT_LABEL);
    return fetch(input, { ...init, headers });
  };
}
