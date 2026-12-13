import { expect, test } from "vitest";
import { render } from "@solidjs/web";
import { createSignal, flush, onCleanup } from "solid-js";

test("mounts and updates the same DOM node and disposes its owner", () => {
  const host = document.createElement("div");
  let disposed = false;
  const dispose = render(() => {
    const [count, setCount] = createSignal(0);
    onCleanup(() => { disposed = true; });
    return <button onClick={() => setCount(n => n + 1)}>{count()}</button>;
  }, host);
  document.body.append(host);
  try {
    const button = host.querySelector("button")!;
    button.click();
    flush();
    expect(host.firstChild).toBe(button);
    expect(button.textContent).toBe("1");
  } finally {
    dispose();
    host.remove();
  }
  expect(disposed).toBe(true);
});
