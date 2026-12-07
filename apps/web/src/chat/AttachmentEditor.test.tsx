// @vitest-environment happy-dom
import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, expect, test, vi } from "vitest";
import AttachmentEditor from "./AttachmentEditor.tsx";

const roots: Array<{ unmount: () => void; host: HTMLElement }> = [];

afterEach(() => {
  for (const item of roots.splice(0)) {
    act(() => item.unmount());
    item.host.remove();
  }
});

function mount(initialTool: "draw" | null) {
  const onCancel = vi.fn();
  const host = document.createElement("div");
  document.body.appendChild(host);
  const root = createRoot(host);
  roots.push({ unmount: () => root.unmount(), host });
  const file = new File([new Uint8Array([1, 2, 3])], "clip.png", { type: "image/png" });
  act(() => {
    root.render(
      <AttachmentEditor
        file={file}
        name="clip.png"
        kind="image"
        tool={initialTool}
        onSave={() => {}}
        onCancel={onCancel}
      />,
    );
  });
  const stage = document.querySelector<HTMLElement>(".chat-editor-stage");
  expect(stage).not.toBeNull();
  return { stage: stage!, onCancel };
}

test("clicking outside the media closes the editor only when no tool is active", () => {
  const viewing = mount(null);
  act(() => {
    viewing.stage.dispatchEvent(new PointerEvent("pointerdown", { bubbles: true }));
    viewing.stage.dispatchEvent(new MouseEvent("click", { bubbles: true }));
  });
  expect(viewing.onCancel).toHaveBeenCalledTimes(1);

  const drawing = mount("draw");
  act(() => {
    drawing.stage.dispatchEvent(new PointerEvent("pointerdown", { bubbles: true }));
    drawing.stage.dispatchEvent(new MouseEvent("click", { bubbles: true }));
  });
  expect(drawing.onCancel).not.toHaveBeenCalled();
});

test("releasing a pointer on the stage after pressing inside a child does not close the editor", () => {
  const viewing = mount(null);
  const child = viewing.stage.firstElementChild as HTMLElement | null;
  expect(child).not.toBeNull();
  act(() => {
    child!.dispatchEvent(new PointerEvent("pointerdown", { bubbles: true }));
    viewing.stage.dispatchEvent(new MouseEvent("click", { bubbles: true }));
  });
  expect(viewing.onCancel).not.toHaveBeenCalled();
});
