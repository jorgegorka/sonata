import dagre from "@dagrejs/dagre";
import { Controls, MarkerType, ReactFlow } from "@xyflow/react";
import { useTranslation } from "react-i18next";
import { flowLabels } from "../components/WorkflowMap";

interface Item {
  id: string;
  label: string;
  dependencies: string[];
  done: boolean;
}
export default function Graph({ items, select }: { items: Item[]; select: (id: string) => void }) {
  const { t } = useTranslation();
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
        width: 176,
        height: 64,
        background: "var(--bg)",
        color: "var(--text)",
        borderColor: done ? "var(--ok)" : "var(--border)",
      },
    };
  });
  return items.length ? (
    <div className="hub-graph wf-flow">
      <ReactFlow
        key={items.map((i) => i.id).join()}
        nodes={nodes}
        edges={edges}
        onNodeClick={(_, node) => select(node.id)}
        nodesDraggable={false}
        nodesConnectable={false}
        ariaLabelConfig={flowLabels(t)}
        fitView
        minZoom={0.05}
      >
        <Controls showInteractive={false} />
      </ReactFlow>
    </div>
  ) : null;
}
