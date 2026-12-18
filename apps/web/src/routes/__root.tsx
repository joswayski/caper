import { HeadContent, Outlet, Scripts, createRootRoute } from "@tanstack/react-router";
import { Suspense, lazy, useEffect, type ReactNode } from "react";
import DailyIconProvider from "../components/DailyIconProvider";
import HoverTips from "../components/HoverTips";
import { membersWidthScript, sidebarWidthScript } from "../layout-scripts";
import { applyTheme, loadSavedTheme, themeInitScript } from "../theme/themes";
import { labelApiRequests } from "../client-label";
import { observeMobileViewport } from "../mobile-viewport";
import "../index.css";

if (typeof window !== "undefined") labelApiRequests();

export const Route = createRootRoute({
  head: () => ({
    meta: [
      { charSet: "utf-8" },
      {
        name: "viewport",
        content: "width=device-width, initial-scale=1.0, viewport-fit=cover, interactive-widget=resizes-content",
      },
      {
        name: "description",
        content: "Chat, voice calls, and screen sharing for your people.",
      },
      { property: "og:site_name", content: "Caper" },
      { property: "og:type", content: "website" },
      { property: "og:url", content: "https://caper.chat" },
      { property: "og:title", content: "Caper — A place for your people" },
      {
        property: "og:description",
        content: "Chat, voice calls, and screen sharing for your people.",
      },
      { name: "twitter:card", content: "summary" },
      { name: "theme-color", content: "#0b0b0c" },
      { name: "color-scheme", content: "dark" },
      { title: "Caper — A place for your people" },
    ],
    links: [
      {
        id: "caper-favicon-32",
        rel: "icon",
        type: "image/png",
        sizes: "32x32",
        href: "/icons/caper-main-v5-32.png",
      },
      {
        id: "caper-favicon-192",
        rel: "icon",
        type: "image/png",
        sizes: "192x192",
        href: "/icons/caper-main-v5-192.png",
      },
      {
        id: "caper-favicon-svg",
        rel: "icon",
        type: "image/svg+xml",
        sizes: "any",
        href: "/caper-face.svg?v=4",
      },
      {
        rel: "apple-touch-icon",
        sizes: "180x180",
        href: "/icons/caper-main-v5-180.png",
      },
      { rel: "manifest", href: "/site.webmanifest" },
      {
        rel: "preload",
        href: "/fonts/caper/Figtree.latin.woff2",
        as: "font",
        type: "font/woff2",
        crossOrigin: "anonymous",
      },
      {
        rel: "preload",
        href: "/fonts/caper/Nunito.latin.woff2",
        as: "font",
        type: "font/woff2",
        crossOrigin: "anonymous",
      },
    ],
  }),
  component: RootComponent,
  notFoundComponent: NotFound,
});

function RootComponent() {
  useEffect(() => {
    applyTheme(loadSavedTheme());
  }, []);
  useEffect(() => observeMobileViewport(), []);
  return (
    <RootDocument>
      <Outlet />
    </RootDocument>
  );
}

function FallbackStatusPage({
  className,
  title,
  children,
}: {
  className?: string;
  title?: string;
  children: ReactNode;
}) {
  return (
    <main className={className ? `status-page ${className}` : "status-page"}>
      <section className="status-page-card">
        {title && <h1>{title}</h1>}
        {children}
      </section>
    </main>
  );
}

const StatusPage = lazy(() => import("../components/StatusPage").catch(() => ({ default: FallbackStatusPage })));

function NotFound() {
  const body = (
    <>
      <p>This page doesn’t exist or may have moved.</p>
      <div className="status-page-actions">
        <a href="/">Back to home</a>
      </div>
    </>
  );
  return (
    <Suspense fallback={<FallbackStatusPage title="Page not found">{body}</FallbackStatusPage>}>
      <StatusPage title="Page not found">{body}</StatusPage>
    </Suspense>
  );
}

function RootDocument({ children }: Readonly<{ children: ReactNode }>) {
  return (
    <html lang="en" suppressHydrationWarning>
      <head>
        <HeadContent />
        <style>{"html,body{background:var(--blackout,#0b0b0c)}"}</style>
        <script dangerouslySetInnerHTML={{ __html: themeInitScript }} />
        <script dangerouslySetInnerHTML={{ __html: sidebarWidthScript }} />
        <script dangerouslySetInnerHTML={{ __html: membersWidthScript }} />
      </head>
      <body>
        <DailyIconProvider>{children}</DailyIconProvider>
        <HoverTips />
        <Scripts />
      </body>
    </html>
  );
}
