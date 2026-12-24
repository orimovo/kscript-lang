# Graphs

`kscript/graph` holds points (nodes) joined by lines (edges). Use it to find routes, see what is connected and order jobs that depend on each other. It is plain KScript with no permissions.

```sh
kscript lib add kscript/graph
```

## A first route

A `graph` block has one node or edge per line. `--` is a two-way edge and `->` is one-way. A number in brackets is the cost. The import alias must match the block label.

````kscript
import "kscript/graph" as graph

let roads: graph.Graph = ```graph
London -- Oxford (57)
Oxford -- Bath (70)
London -- Reading (40)
Reading -- Bath (73)
Whitby // no roads
```
let route = graph.path(roads, from: "London", to: "Bath")
echo route?.cost     // 113
echo route?.nodes    // [London, Reading, Bath]
echo graph.path(roads, "London", "Whitby")   // null
````

A route has `nodes`, `edges`, `steps` and `cost`. When there is no route you get `null`.

## Write a graph

| Rule | Detail |
| --- | --- |
| Operators | Use `--` or `->` throughout one block, not both |
| Weights | A number that is zero or more, such as `(57)`. The default is 1 |
| Names | Quote names with spaces or punctuation: `'New York' -- Boston` |
| Numbers | An unquoted `1` is a number node. `'1'` is text and a different node |
| Lone node | A line with only a name adds a node with no edges |
| Repeats | A repeated edge replaces the earlier weight |

## Build from data

Use `fromEdges` when the edges are already in a list. Each row is `[node]`, `[from, to]`, `[from, to, weight]` or `[from, [to, ...]]`. Add the `directed` flag for one-way edges.

```kscript
import "kscript/graph" as graph

var rows = [["a", "b", 2], ["b", "c"]]
rows->push(["c", "a", 5])
let g = graph.fromEdges(rows)
echo g.nodes                      // [a, b, c]
echo graph.neighbours(g, "a")     // [b, c]
echo graph.edge(g, "b", "c")?.weight   // 1
```

## Ask about connections

```kscript
import "kscript/graph" as graph

let links = graph.fromEdges([["a", "b"], ["b", "c"], ["d", "e"]])
echo graph.walk(links, "a")             // [a, b, c]
echo graph.reachable(links, "a", "e")   // false
echo graph.components(links)            // [[a, b, c], [d, e]]
echo graph.distances(links, "a")        // {a: 0, b: 1, c: 2}
```

`walk` visits the closest nodes first. `components(g, strong)` on a one-way graph keeps only groups where each node can reach every other. A component with more than one node in that form is a loop.

## Route options

`path` normally finds the cheapest route. The `fewest` flag counts every edge as 1. `avoid` leaves nodes out.

```kscript
import "kscript/graph" as graph

let g = graph.fromEdges([["a", "b", 1], ["b", "c", 1], ["a", "c", 9]])
echo graph.path(g, "a", "c")?.nodes                 // [a, b, c]
echo graph.path(g, "a", "c", fewest)?.nodes         // [a, c]
echo graph.path(g, "a", "c", avoid: ["b"])?.cost    // 9
```

## Order jobs

In a one-way graph, `a -> b` means `a` comes before `b`. `order` throws `GraphError` on a loop. `topologicalOrder` returns `null` instead, which is easier when a loop is expected.

```kscript
import "kscript/graph" as graph

let jobs = graph.fromEdges([["build", "test"], ["test", "deploy"]], directed)
echo graph.order(jobs)               // [build, test, deploy]

let loop = graph.fromEdges([["a", "b"], ["b", "a"]], directed)
echo graph.topologicalOrder(loop)    // null
```

## Errors and limits

Bad text, mixed arrows, an unknown node or ordering a two-way graph throws `GraphError`. Catch it with `catch GraphError`.

```kscript
import "kscript/graph" as graph

let g = graph.fromEdges([["a", "b"]])
echo graph.walk(g, "zz") catch GraphError => "No such node"
```

| Item | Maximum |
| --- | --- |
| Block text | 8,192 characters |
| Rows | 1,024 |
| Edges | 1,024 |
| Nodes | 512 |
| Node name | 256 characters |

Weights cannot be negative, and edges hold only a weight. Spanning trees, graph drawing and graphs made from grids are not provided.

Full list of calls: [graph library page](https://kscript.orimovo.co.uk/docs/lib/graph/).
