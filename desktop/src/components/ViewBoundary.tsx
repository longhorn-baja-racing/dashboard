import { Component, type ReactNode } from "react";

/** Keeps one broken view from blanking the whole window: shows the error
 *  and lets the user retry; switching tabs resets it (keyed by tab). */
export class ViewBoundary extends Component<{ children: ReactNode }, { error: Error | null }> {
  state = { error: null as Error | null };

  static getDerivedStateFromError(error: Error) {
    return { error };
  }

  componentDidCatch(error: Error) {
    console.error("view failed", error);
  }

  render() {
    if (!this.state.error) return this.props.children;
    return (
      <div className="panel-empty">
        <p>This view hit an error and was stopped; the rest of the app is fine.</p>
        <pre className="mono small">{String(this.state.error.message || this.state.error)}</pre>
        <button className="btn" onClick={() => this.setState({ error: null })}>
          Try again
        </button>
      </div>
    );
  }
}
