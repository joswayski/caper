import { Component, Suspense, type ReactNode } from "react";

interface LazyBoundaryProps {
  children: ReactNode;
  fallback?: ReactNode;
  /** Shown when a lazy chunk fails to load (for example after a web deploy). */
  errorFallback?: ReactNode;
  /** Changing this value clears a prior chunk-load error so the view can try again. */
  resetKey?: unknown;
}

interface LazyBoundaryState {
  failed: boolean;
}

const DEFAULT_ERROR_FALLBACK = (
  <p role="alert" className="lazy-panel-error">
    This view could not be loaded because Caper was updated or you are offline. Close it and reload when you are ready.
  </p>
);

/**
 * Isolates React.lazy() chunk load failures (such as opening a secondary dialog
 * after a web deploy replaces hashed assets) so they never bubble to the route
 * error boundary and unmount an active voice call.
 */
export class LazyBoundary extends Component<LazyBoundaryProps, LazyBoundaryState> {
  state: LazyBoundaryState = { failed: false };

  static getDerivedStateFromError(): LazyBoundaryState {
    return { failed: true };
  }

  componentDidUpdate(previous: LazyBoundaryProps) {
    if (this.state.failed && previous.resetKey !== this.props.resetKey) {
      this.setState({ failed: false });
    }
  }

  render() {
    if (this.state.failed) return this.props.errorFallback ?? DEFAULT_ERROR_FALLBACK;
    return <Suspense fallback={this.props.fallback ?? null}>{this.props.children}</Suspense>;
  }
}
