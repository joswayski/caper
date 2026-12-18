import { Suspense, lazy } from "react";
import { createRouter } from "@tanstack/react-router";
import { routeTree } from "./routeTree.gen";

const LazyRouteError = lazy(() => import("./components/StatusPage").then((module) => ({ default: module.RouteError })));

function RouteErrorFallback() {
  return (
    <Suspense fallback={null}>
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
