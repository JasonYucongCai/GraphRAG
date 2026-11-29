# Source Inventory

## Behavioral source read

The GraphRAG project at
`D:\Deepin\Programming\20260720 GraphRAG` was inspected read-only. The graph
behavior reference was `general_tools\graph.py` (typed directed nodes/edges,
lookup, induced depth-k neighborhoods, degrees, weak components, and PageRank).
The representation references were `ui\visuals.py`, `ui\server.py`, and
`ui\static\index.html`, `app.js`, and `style.css` (global/local scope, SVG
force layout, selection versus explicit center/re-anchor, details, zoom/pan,
depth selection, and Mermaid mode).

This arsenal ports graph/traversal behavior, not GraphRAG JSON graph storage,
Markdown note store, Python implementation, or GraphRAG UI. No files in the
GraphRAG project were modified or copied. The IWS browser implementation is
Rust-served, dependency-free native SVG/DOM, uses SI_ID and `id_i`, exposes
SI local-map direction/kind evidence, and does not load GraphRAG/PyVis/CDN
assets.

## IWS SI compatibility sources read

- `IWS_SI\SI_core\src\storage.rs` and `document.rs`: v3.0.9 SQLite schema,
  `documents` entries, and `TEXT_SECTIONS`.
- `IWS_SI\SI_core\src\runtime.rs`: path-explicit corpus reads and FTS search.
- `IWS_SI\SI_Utility_module\local_map_tools\src\lib.rs`: CommonMark map
  parsing and the outgoing/incoming direction semantics.
- `IWS_Kernel\SI_protocol\SL_V3.0.9_protocol.md`: SI document and local graph
  requirements.

The Rust crate depends on the existing `iws-si` and `si-local-map` packages by
path. It reads current map section columns directly from SQLite and writes no
source files outside this arsenal.
