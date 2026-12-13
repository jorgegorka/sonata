import dagre from "@dagrejs/dagre";
import { Controls, MarkerType, SolidFlow } from "@dschz/solid-flow";
import { t } from "../i18n";
import { createMemo, Show } from "solid-js";
import { flowLabels } from "../WorkflowMap";

interface Item {
  id: string;
  label: string;
  dependencies: string[];
  done: boolean;
}
export default function Graph(props: { items: Item[]; select: (id: string) => void }) {
  const layout = createMemo(() => {
    const items = props.items;
    const graph = new dagre.graphlib.Graph()
      .setGraph({ rankdir: "TB", nodesep: 28, ranksep: 50 })
      .setDefaultEdgeLabel(() => ({}));
    for (const item of items) graph.setNode(item.id, { width: 176, height: 64 });
    const edges = items.flatMap((item) =>
      item.dependencies
        .filter((id) => graph.hasNode(id))
        .map((source) => {
          graph.setEdge(source, item.id);
          return {
            id: source + "→" + item.id,
            source,
            target: item.id,
            markerEnd: { type: MarkerType.ArrowClosed, color: "var(--muted)" },
            style: { stroke: "var(--muted)" },
          };
        }),
    );
    dagre.layout(graph);
    const nodes = items.map(({ id, label, done }) => {
      const { x, y } = graph.node(id);
      return {
        id,
        position: { x: x - 88, y: y - 32 },
        data: { label: (done ? "✓ " : "") + label },
        style: {
          width: "176px",
          height: "64px",
          background: "var(--bg)",
          color: "var(--text)",
          "border-color": done ? "var(--ok)" : "var(--border)",
        },
      };
    });
    return { nodes, edges };
  });
  return (
    <Show keyed when={props.items.length > 0 && layout()}>
      {(graph) => (
        <div class="hub-graph wf-flow">
          <SolidFlow
            defaultNodes={graph.nodes}
            defaultEdges={graph.edges}
            onNodeClick={({ node }) => props.select(node.id)}
            nodesDraggable={false}
            nodesConnectable={false}
            ariaLabelConfig={flowLabels(t)}
            fitView
            minZoom={0.05}
          >
            <Controls showLock={false} />
          </SolidFlow>
        </div>
      )}
    </Show>
  );
}
