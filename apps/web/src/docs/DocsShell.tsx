import { Link, useRouterState } from "@tanstack/react-router";
import {
  ArrowUpRight,
  BookOpen,
  Braces,
  Check,
  ChevronDown,
  ChevronRight,
  Copy,
  FileText,
  Gauge,
  Hash,
  Menu,
  Moon,
  Search,
  Shield,
  SlidersHorizontal,
  Sun,
  X,
  type LucideIcon,
} from "lucide-react";
import { useEffect, useState, type MouseEvent, type ReactNode } from "react";
import Wordmark from "../components/Wordmark";
import { loadSavedTheme, selectPresetTheme, subscribeTheme } from "../theme/themes";
import { apiSections } from "./api";
import "./docs.css";

const REPOSITORY_URL = "https://github.com/joswayski/caper";

interface NavItem {
  label: string;
  to: string;
  icon: LucideIcon;
  external?: boolean;
}

interface NavGroup {
  heading: string;
  items: NavItem[];
}

const REFERENCE_ITEMS: NavItem[] = [
  { label: "Limits & quotas", to: "/docs/limits", icon: SlidersHorizontal },
  { label: "Permissions", to: "/docs/permissions", icon: Shield },
  { label: "Search & CaperQL", to: "/docs/search", icon: Search },
];

const RESOURCE_GROUP: NavGroup = {
  heading: "Resources",
  items: [
    { label: "Stats", to: "/stats", icon: Gauge },
    { label: "Privacy", to: "/privacy", icon: Shield },
    { label: "Terms", to: "/terms", icon: FileText },
    { label: "GitHub", to: REPOSITORY_URL, icon: ArrowUpRight, external: true },
  ],
};

export interface TocItem {
  id: string;
  label: string;
}

export interface PagerLink {
  to: string;
  label: string;
}

function SidebarNav({ pathname, onNavigate }: { pathname: string; onNavigate?: () => void }) {
  const normalized = pathname.endsWith("/") && pathname.length > 1 ? pathname.slice(0, -1) : pathname;
  const inApi = normalized === "/docs/api" || normalized.startsWith("/docs/api/");
  const [apiOpen, setApiOpen] = useState(inApi);

  useEffect(() => {
    if (inApi) setApiOpen(true);
  }, [inApi]);

  return (
    <nav aria-label="Documentation">
      <div className="docs-sidebar-group">
        <p className="docs-sidebar-heading">Getting started</p>
        <ul className="docs-sidebar-list">
          <li>
            <Link
              className="docs-sidebar-item"
              to="/docs"
              data-active={normalized === "/docs"}
              aria-current={normalized === "/docs" ? "page" : undefined}
              onClick={onNavigate}
            >
              <span className="docs-sidebar-item-left">
                <BookOpen className="docs-sidebar-icon" aria-hidden="true" />
                <span>Overview</span>
              </span>
            </Link>
          </li>
        </ul>
      </div>

      <div className="docs-sidebar-group">
        <p className="docs-sidebar-heading">Reference</p>
        <ul className="docs-sidebar-list">
          {REFERENCE_ITEMS.map((item) => {
            const Icon = item.icon;
            const active = normalized === item.to;
            return (
              <li key={item.to}>
                <Link
                  className="docs-sidebar-item"
                  to={item.to}
                  data-active={active}
                  aria-current={active ? "page" : undefined}
                  onClick={onNavigate}
                >
                  <span className="docs-sidebar-item-left">
                    <Icon className="docs-sidebar-icon" aria-hidden="true" />
                    <span>{item.label}</span>
                  </span>
                </Link>
              </li>
            );
          })}

          <li className="docs-sidebar-dropdown">
            <div className="docs-sidebar-dropdown-row" data-active={normalized === "/docs/api"}>
              <Link
                className="docs-sidebar-item docs-sidebar-dropdown-link"
                to="/docs/api"
                data-active={normalized === "/docs/api"}
                aria-current={normalized === "/docs/api" ? "page" : undefined}
                onClick={() => {
                  setApiOpen(true);
                  onNavigate?.();
                }}
              >
                <span className="docs-sidebar-item-left">
                  <Braces className="docs-sidebar-icon" aria-hidden="true" />
                  <span>API</span>
                </span>
              </Link>
              <button
                type="button"
                className="docs-sidebar-caret"
                aria-expanded={apiOpen}
                aria-controls="docs-api-sidebar-tree"
                aria-label={apiOpen ? "Collapse API endpoints" : "Expand API endpoints"}
                onClick={() => setApiOpen((open) => !open)}
              >
                {apiOpen ? <ChevronDown size={14} aria-hidden="true" /> : <ChevronRight size={14} aria-hidden="true" />}
              </button>
            </div>

            {apiOpen && (
              <div className="docs-api-tree" id="docs-api-sidebar-tree">
                {apiSections.map((section) => (
                  <div className="docs-api-tree-group" data-tone={section.tone} key={section.id}>
                    <div className="docs-api-tree-heading">
                      <span className="docs-api-tone-dot" aria-hidden="true" />
                      <span>{section.title}</span>
                    </div>
                    <ul className="docs-api-tree-list">
                      {section.endpoints.map((endpoint) => {
                        const target = `/docs/api/${endpoint.slug}`;
                        const active = normalized === target;
                        return (
                          <li key={endpoint.slug}>
                            <Link
                              className="docs-api-tree-item"
                              to="/docs/api/$endpoint"
                              params={{ endpoint: endpoint.slug }}
                              data-active={active}
                              aria-current={active ? "page" : undefined}
                              title={`${endpoint.method} ${endpoint.path}`}
                              onClick={onNavigate}
                            >
                              <span className="docs-api-tree-method">{endpoint.method}</span>
                              <span className="docs-api-tree-label">{endpoint.label}</span>
                            </Link>
                          </li>
                        );
                      })}
                    </ul>
                  </div>
                ))}
              </div>
            )}
          </li>
        </ul>
      </div>

      <div className="docs-sidebar-group">
        <p className="docs-sidebar-heading">{RESOURCE_GROUP.heading}</p>
        <ul className="docs-sidebar-list">
          {RESOURCE_GROUP.items.map((item) => {
            const Icon = item.icon;
            if (item.external) {
              return (
                <li key={item.to}>
                  <a className="docs-sidebar-item" href={item.to} target="_blank" rel="noreferrer" onClick={onNavigate}>
                    <span className="docs-sidebar-item-left">
                      <Icon className="docs-sidebar-icon" aria-hidden="true" />
                      <span>{item.label}</span>
                    </span>
                    <ArrowUpRight className="docs-sidebar-ext" aria-hidden="true" />
                  </a>
                </li>
              );
            }
            const active = normalized === item.to;
            return (
              <li key={item.to}>
                <Link
                  className="docs-sidebar-item"
                  to={item.to}
                  data-active={active}
                  aria-current={active ? "page" : undefined}
                  onClick={onNavigate}
                >
                  <span className="docs-sidebar-item-left">
                    <Icon className="docs-sidebar-icon" aria-hidden="true" />
                    <span>{item.label}</span>
                  </span>
                </Link>
              </li>
            );
          })}
        </ul>
      </div>
    </nav>
  );
}

export function DocsShell({ children }: { children: ReactNode }) {
  const pathname = useRouterState({ select: (state) => state.location.pathname });
  const [drawerOpen, setDrawerOpen] = useState(false);
  const [appearance, setAppearance] = useState<"dark" | "light">("dark");

  useEffect(() => {
    setAppearance(loadSavedTheme().appearance);
    return subscribeTheme(() => setAppearance(loadSavedTheme().appearance));
  }, []);

  useEffect(() => {
    setDrawerOpen(false);
    if (window.location.hash) {
      const target = document.getElementById(window.location.hash.slice(1));
      if (target) {
        target.scrollIntoView({ behavior: "auto", block: "start" });
        return;
      }
    }
    window.scrollTo(0, 0);
  }, [pathname]);

  useEffect(() => {
    if (!drawerOpen) return;
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key === "Escape") setDrawerOpen(false);
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [drawerOpen]);

  const toggleTheme = () => {
    selectPresetTheme(appearance === "dark" ? "paper" : "obsidian");
  };

  return (
    <div className="docs-root">
      <header className="docs-topbar">
        <div className="docs-topbar-inner">
          <div className="docs-topbar-left">
            <button
              type="button"
              className="docs-menu-btn"
              aria-label={drawerOpen ? "Close navigation menu" : "Open navigation menu"}
              aria-expanded={drawerOpen}
              onClick={() => setDrawerOpen((open) => !open)}
            >
              {drawerOpen ? <X size={17} aria-hidden="true" /> : <Menu size={17} aria-hidden="true" />}
            </button>
            <Wordmark />
            <span className="docs-topbar-sep" aria-hidden="true">
              /
            </span>
            <Link className="docs-badge" to="/docs">
              Docs
            </Link>
          </div>
          <div className="docs-topbar-right">
            <Link className="docs-nav-link docs-nav-hide-sm" to="/docs/limits">
              Limits
            </Link>
            <Link className="docs-nav-link docs-nav-hide-sm" to="/docs/permissions">
              Permissions
            </Link>
            <Link className="docs-nav-link docs-nav-hide-sm" to="/docs/api">
              API
            </Link>
            <a className="docs-nav-link docs-nav-hide-sm" href={REPOSITORY_URL} target="_blank" rel="noreferrer">
              GitHub
            </a>
            <button
              type="button"
              className="docs-theme-btn"
              onClick={toggleTheme}
              aria-label={appearance === "dark" ? "Switch to light theme" : "Switch to dark theme"}
              title={appearance === "dark" ? "Switch to Light theme" : "Switch to Dark theme"}
            >
              {appearance === "dark" ? <Sun size={16} aria-hidden="true" /> : <Moon size={16} aria-hidden="true" />}
            </button>
            <Link className="docs-nav-cta" to="/spaces">
              Open Caper
            </Link>
          </div>
        </div>
      </header>

      {drawerOpen && (
        <>
          <div className="docs-drawer-backdrop" onClick={() => setDrawerOpen(false)} aria-hidden="true" />
          <div className="docs-drawer" role="dialog" aria-label="Documentation navigation">
            <SidebarNav pathname={pathname} onNavigate={() => setDrawerOpen(false)} />
          </div>
        </>
      )}

      <div className="docs-frame">
        <aside className="docs-sidebar">
          <SidebarNav pathname={pathname} />
        </aside>
        <main>{children}</main>
      </div>
    </div>
  );
}

export function DocsArticle({
  toc,
  previous,
  next,
  children,
}: {
  toc: TocItem[];
  previous?: PagerLink;
  next?: PagerLink;
  children: ReactNode;
}) {
  const [activeId, setActiveId] = useState<string>(toc[0]?.id ?? "");

  useEffect(() => {
    setActiveId(toc[0]?.id ?? "");
    if (toc.length === 0 || typeof IntersectionObserver === "undefined") return;
    const elements = toc
      .map((item) => document.getElementById(item.id))
      .filter((element): element is HTMLElement => element !== null);
    if (elements.length === 0) return;

    const visible = new Set<string>();
    const observer = new IntersectionObserver(
      (entries) => {
        for (const entry of entries) {
          if (entry.isIntersecting) visible.add(entry.target.id);
          else visible.delete(entry.target.id);
        }
        const firstVisible = toc.find((item) => visible.has(item.id));
        if (firstVisible) setActiveId(firstVisible.id);
      },
      { rootMargin: "-72px 0px -65% 0px", threshold: 0 },
    );
    for (const element of elements) observer.observe(element);
    return () => observer.disconnect();
  }, [toc]);

  return (
    <div className="docs-article-grid">
      <article className="docs-article">
        {children}
        {(previous || next) && (
          <nav className="docs-pager" aria-label="Documentation pagination">
            {previous && (
              <Link className="docs-pager-link" to={previous.to}>
                <span className="docs-pager-kicker">Previous</span>
                <span className="docs-pager-label">{previous.label}</span>
              </Link>
            )}
            {next && (
              <Link className="docs-pager-link docs-pager-next" to={next.to}>
                <span className="docs-pager-kicker">Next</span>
                <span className="docs-pager-label">{next.label}</span>
              </Link>
            )}
          </nav>
        )}
      </article>

      {toc.length > 0 && (
        <aside className="docs-toc" aria-label="On this page">
          <p className="docs-toc-heading">On this page</p>
          <ul className="docs-toc-list">
            {toc.map((item) => (
              <li key={item.id}>
                <a className="docs-toc-link" href={`#${item.id}`} data-active={activeId === item.id}>
                  {item.label}
                </a>
              </li>
            ))}
          </ul>
        </aside>
      )}
    </div>
  );
}

export function DocsSectionHeading({ id, children }: { id: string; children: ReactNode }) {
  const [copied, setCopied] = useState(false);

  useEffect(() => {
    if (!copied) return;
    const timer = window.setTimeout(() => setCopied(false), 1800);
    return () => window.clearTimeout(timer);
  }, [copied]);

  const onAnchorClick = async (event: MouseEvent<HTMLAnchorElement>) => {
    if (event.metaKey || event.ctrlKey || event.shiftKey || event.altKey || event.button !== 0) return;
    const url = `${window.location.origin}${window.location.pathname}#${id}`;
    window.history.replaceState(null, "", `#${id}`);
    document.getElementById(id)?.scrollIntoView({ behavior: "auto", block: "start" });
    event.preventDefault();
    try {
      await navigator.clipboard.writeText(url);
      setCopied(true);
    } catch {
      setCopied(false);
    }
  };

  return (
    <h2 className="docs-section-title">
      <a
        className="docs-section-anchor"
        href={`#${id}`}
        data-copied={copied}
        title={copied ? "Copied link" : "Copy link to section"}
        onClick={onAnchorClick}
      >
        <span>{children}</span>
        <span className="docs-anchor-icon" aria-hidden="true">
          {copied ? <Check size={14} /> : <Hash size={14} />}
        </span>
      </a>
    </h2>
  );
}

export function CopyButton({ text, label = "Copy" }: { text: string; label?: string }) {
  const [copied, setCopied] = useState(false);

  useEffect(() => {
    if (!copied) return;
    const timer = window.setTimeout(() => setCopied(false), 1800);
    return () => window.clearTimeout(timer);
  }, [copied]);

  const onCopy = async () => {
    try {
      await navigator.clipboard.writeText(text);
      setCopied(true);
    } catch {
      setCopied(false);
    }
  };

  return (
    <button type="button" className="docs-copy-btn" onClick={onCopy}>
      {copied ? <Check size={13} aria-hidden="true" /> : <Copy size={13} aria-hidden="true" />}
      <span>{copied ? "Copied" : label}</span>
    </button>
  );
}
