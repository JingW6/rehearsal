import { expect, test } from "vitest";
import { layoutGraph } from "../src/screens/World";
import type { Graph } from "../src/view";

const graph: Graph = {
  description: "Two reviews and a supplier",
  nodes: ["cedar", "mill", "maya", "delay", "lee"].map((id, i) =>
    ({ id, label: id, kind: "example", scored: false, col: i % 4, row: Math.floor(i / 4) })),
  edges: [
    { from: "mill", to: "delay", label: "Adds delay" },
    { from: "maya", to: "cedar", label: "Reviews" },
  ],
};

test("disjoint links have adjacent ends on desktop and phone, without losing an isolated node", () => {
  for (const phone of [false, true]) {
    const nodes = layoutGraph(graph, phone);
    expect(nodes.map(n => n.id)).toEqual(["mill", "delay", "maya", "cedar", "lee"]);
    for (const { from, to } of graph.edges) {
      const a = nodes.find(n => n.id === from)!;
      const b = nodes.find(n => n.id === to)!;
      expect([b.col - a.col, b.row - a.row]).toEqual(phone ? [0, 1] : [1, 0]);
    }
  }
});

test("a shared endpoint appears once and every node retains a distinct position", () => {
  const nodes = layoutGraph({ ...graph, edges: [...graph.edges, { from: "lee", to: "cedar", label: "Reviews" }] }, false);
  expect(nodes).toHaveLength(5);
  expect(new Set(nodes.map(n => n.id)).size).toBe(5);
  expect(new Set(nodes.map(n => [n.col, n.row].join(","))).size).toBe(5);
});
