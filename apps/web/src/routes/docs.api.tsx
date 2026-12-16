import { Outlet, createFileRoute } from "@tanstack/react-router";

export const Route = createFileRoute("/docs/api")({
  component: ApiLayout,
});

function ApiLayout() {
  return <Outlet />;
}
