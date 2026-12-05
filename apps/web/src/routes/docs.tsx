import { Outlet, createFileRoute } from "@tanstack/react-router";
import { DocsShell } from "../docs/DocsShell";

export const Route = createFileRoute("/docs")({
  component: DocsLayout,
});

function DocsLayout() {
  return (
    <DocsShell>
      <Outlet />
    </DocsShell>
  );
}
