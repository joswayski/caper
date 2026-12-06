// @vitest-environment happy-dom
import { act, lazy } from "react";
import { createRoot } from "react-dom/client";
import { describe, expect, it, vi } from "vitest";
import { LazyBoundary } from "./LazyBoundary";

describe("LazyBoundary", () => {
  it("isolates a stale chunk load failure without unmounting sibling call UI", async () => {
    const BrokenPanel = lazy(() => Promise.reject(new TypeError("Failed to fetch dynamically imported module")));
    const consoleError = vi.spyOn(console, "error").mockImplementation(() => undefined);
    const host = document.createElement("div");
    document.body.append(host);
    const root = createRoot(host);
    try {
      await act(async () => {
        root.render(
          <div>
            <div data-testid="active-call">In call</div>
            <LazyBoundary>
              <BrokenPanel />
            </LazyBoundary>
          </div>,
        );
        await Promise.resolve();
        await Promise.resolve();
      });
      expect(host.querySelector('[role="alert"]')?.textContent).toContain("could not be loaded");
      expect(host.querySelector('[data-testid="active-call"]')?.textContent).toBe("In call");
    } finally {
      await act(async () => {
        root.unmount();
      });
      host.remove();
      consoleError.mockRestore();
    }
  });
});
