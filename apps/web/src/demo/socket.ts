/**
 * A WebSocket stand-in that speaks the gateway's wire protocol (hello,
 * subscribe/subscribed, event, command/result, heartbeat) against the demo
 * server, so the app's real gateway client runs unchanged.
 */
import type { DemoServer } from "./server";

type Handler = (event: Event | MessageEvent) => void;

export class DemoSocket {
  private readonly handlers = new Map<string, Set<Handler>>();
  private readonly subscriptions = new Map<string, () => void>();
  private closed = false;
  private readonly server: DemoServer;

  constructor(server: DemoServer) {
    this.server = server;
    queueMicrotask(() => {
      this.dispatch("open", new Event("open"));
      this.frame({ type: "hello", idleTimeoutSeconds: 600, serverTime: Date.now() });
    });
  }

  addEventListener(type: string, listener: Handler) {
    let set = this.handlers.get(type);
    if (!set) this.handlers.set(type, (set = new Set()));
    set.add(listener);
  }

  send(data: string) {
    if (this.closed) return;
    const frame = JSON.parse(data) as Record<string, unknown> & { type: string; id?: string };
    if (frame.type === "heartbeat") {
      this.frame({ type: "heartbeat" });
    } else if (frame.type === "subscribe" && frame.id) {
      const id = frame.id;
      const result = this.server.subscribe(frame as never, (event) => this.frame({ type: "event", id, event }));
      if ("error" in result && result.error) {
        this.frame({ type: "error", id, ...result.error });
        return;
      }
      if (!("initial" in result)) return;
      this.subscriptions.set(id, result.unsubscribe);
      this.frame({ type: "subscribed", id });
      for (const event of result.initial) this.frame({ type: "event", id, event });
    } else if (frame.type === "unsubscribe" && frame.id) {
      this.subscriptions.get(frame.id)?.();
      this.subscriptions.delete(frame.id);
    } else if (frame.type === "command" && frame.id) {
      const { status, body } = this.server.command(String(frame.method));
      this.frame({ type: "result", id: frame.id, status, body });
    }
  }

  close() {
    if (this.closed) return;
    this.closed = true;
    for (const unsubscribe of this.subscriptions.values()) unsubscribe();
    this.subscriptions.clear();
  }

  private frame(value: object) {
    // Asynchronous like a real socket, so callers never see re-entrant events.
    queueMicrotask(() => {
      if (!this.closed) this.dispatch("message", new MessageEvent("message", { data: JSON.stringify(value) }));
    });
  }

  private dispatch(type: string, event: Event) {
    for (const handler of this.handlers.get(type) ?? []) handler(event);
  }
}
