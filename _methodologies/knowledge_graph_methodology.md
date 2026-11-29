# Knowledge Graph Methodology

## 1. Scope and source of truth

Read one explicitly selected SL v3.0.9 `corpus.sqlite` directly. Use
`documents.SI_ID` as the graph identity and preserve `id_i` as a separate
SQLite row key. Use the current `SI_Section_1_4` and `SI_Section_1_5` values
for graph construction. `original_markdown` is a preserved source snapshot,
not the current editable section state.

## 2. Local-map interpretation

Parse each map section with the IWS `si-local-map` CommonMark parser. Keep the
declaration's direction, map kind, label, destination, and source line.

- A link in document A's Outgoing Local Map naming B means A → B.
- A link in document B's Incoming Local Map naming A also means A → B.
- Source and Content Map links retain their kinds. Legacy links without either
  subsection remain `unspecified`.
- Coalesce declarations for the same directed pair while retaining each
  declaration as evidence.

Resolve destinations only against records in the selected corpus. External,
fragment-only, unsupported, ambiguous, missing, and self-referencing links are
reported as unresolved; they do not create placeholder graph nodes.

## 3. Local graph construction

Use cycle-safe breadth-first search from an SI_ID or exact title. Supported
levels are one, two, and three hops. The `direction` option selects which
declared edges may discover the next node. The map-kind option filters those
edges. Once nodes are discovered, include all selected-kind directed edges
between them, including shortcuts and cycles.

Report the local node/edge counts, unresolved map references, weakly connected
components, and undirected-view density. Include global in/out degree and
undirected-view PageRank for each returned document. These analytics describe
the selected corpus snapshot; they do not establish information correctness,
semantic equivalence, or a strict tree hierarchy.

## 4. Browser graph inspection

Use the global view to inspect all corpus documents, then use an anchor-based
local view to examine a bounded hop neighborhood. Depth and map-kind filters
constrain discovery; direction chooses outgoing, incoming, or both directions
for breadth-first discovery. The rendered arrows retain authored direction,
and local views include selected-kind edges induced between discovered nodes,
including shortcut edges and cycles.

Selecting a node is read-only and does not change the active graph. The
explicit **Center selected** action rebuilds the local view around that SI_ID
and centers/pins the anchor. Inspect the document record, local-map sections,
edge declaration direction/kind/line evidence, and unresolved references in
the detail panels. SVG and Interactive modes use the native local force layout;
Mermaid mode offers an offline text export. Routine UI actions never write the
SQLite corpus.

## 5. Validation and edits

Validation reports unresolved references and cases where an in-corpus edge
lacks a matching declaration in the other endpoint's corresponding map and
kind. A missing reciprocal is a review item, not an automatic repair request.

For an authorized link edit, add an outgoing map entry at the source and an
incoming map entry at the target. For an unlink, remove only matching
single-link lines of the requested kind; refuse non-canonical or multi-link
lines rather than deleting surrounding content. Apply both endpoint changes
within one immediate SQLite transaction, record each previous map section in
`section_history`, and update `updated_at`. Preserve all unrelated SI entries,
the source snapshot, and facsimile storage.
