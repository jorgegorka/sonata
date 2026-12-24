// @vitest-environment happy-dom
import { afterEach, describe, expect, it } from "vitest";
import { SolidFlow, type NodeProps } from "@dschz/solid-flow";
import { render } from "@solidjs/web";
import { createSignal, flush } from "solid-js";
import { canvasRows } from "./WorkflowMap";

type Data = Record<string, unknown>;
interface Row {
  id: string;
  type?: string;
  position: { x: number; y: number };
  data: Data;
}

let dispose: (() => void) | undefined;
afterEach(() => {
  dispose?.();
  dispose = undefined;
  document.body.replaceChildren();
});

describe("canvasRows", () => {
  // The real canvas, not a mock: the box went stale only in the library's own handling of the rows.
  it("a box shows its new data when the same edit adds an arrow", async () => {
    const box = (id: string, who: string): Row => ({ id, type: "step", position: { x: 0, y: 0 }, data: { who } });
    const there = { id: "a:0", source: "a", target: "b" };
    const back = { id: "a:1", source: "a", target: "b" };
    const [flow, setFlow] = createSignal({ nodes: [box("a", "@editor"), box("b", "@web")], edges: [there] });
    const Step = (props: NodeProps) => <i>{String(props.data.who)}</i>;
    const host = document.body.appendChild(document.createElement("div"));
    dispose = render(() => {
      const nodes = canvasRows(() => flow().nodes);
      const edges = canvasRows(() => flow().edges);
      return <SolidFlow width={800} height={600} nodes={nodes} edges={edges} nodeTypes={{ step: Step }} />;
    }, host);
    flush();
    expect(host.querySelector("i")?.textContent).toBe("@editor");

    setFlow({ nodes: [box("a", "You approve"), box("b", "@web")], edges: [there, back] });
    flush();
    expect(host.querySelector("i")?.textContent).toBe("You approve");
  });

  it("drops data the next row no longer has, and never writes into the caller's objects", () => {
    const first: Row = { id: "a", position: { x: 1, y: 2 }, data: { name: "Write", visits: 2 } };
    const second: Row = { id: "a", position: { x: 5, y: 6 }, data: { name: "Edit" } };
    const third: Row = { id: "a", position: { x: 7, y: 8 }, data: { name: "Ship" } };
    const [source, setSource] = createSignal([first]);
    let rows: Row[] = [];
    dispose = render(() => {
      rows = canvasRows(source);
      return null;
    }, document.createElement("div"));
    flush();
    setSource([second]);
    flush();
    expect(rows[0].data).toEqual({ name: "Edit" });
    setSource([third]);
    flush();
    expect(rows[0]).toEqual(third);
    expect(first).toEqual({ id: "a", position: { x: 1, y: 2 }, data: { name: "Write", visits: 2 } });
    expect(second).toEqual({ id: "a", position: { x: 5, y: 6 }, data: { name: "Edit" } });
  });
});
