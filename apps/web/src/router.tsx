import { Suspense, lazy } from "react";
import { createRouter } from "@tanstack/react-router";
import { routeTree } from "./routeTree.gen";

function OfflineRouteError() {
  return (
    <main className="status-page">
      <section className="status-page-card">
        <h1>Caper didn’t load</h1>
        <p>Check your connection, then try again.</p>
        <div className="status-page-actions">
          <a href="/">Return home</a>
          <button type="button" onClick={() => window.location.reload()}>
            Try again
          </button>
        </div>
      </section>
    </main>
  );
}

const LazyRouteError = lazy(() =>
  import("./components/StatusPage").then(
    (module) => ({ default: module.RouteError }),
    () => ({ default: OfflineRouteError }),
  ),
);

function RouteErrorFallback() {
  return (
    <Suspense fallback={<OfflineRouteError />}>
      <LazyRouteError />
    </Suspense>
  );
}

export function getRouter() {
  return createRouter({
    routeTree,
    defaultPreload: "intent",
    scrollRestoration: true,
    defaultErrorComponent: RouteErrorFallback,
  });
}
