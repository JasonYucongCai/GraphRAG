# Change log

## Unreleased — 2026-11-27

- Added global corpus graph scope and an explicit `scope=global` API mode while
  preserving the existing default-anchor local behavior.
- Replaced the static radial SVG with a Barnes–Hut force-directed graph,
  pan/zoom/fit, draggable/focusable nodes, hover inspection, and explicit
  center-and-reanchor behavior.
- Added global node filtering, SI document/section inspection, directed map
  declaration evidence, unresolved-reference inspection, and offline Mermaid
  plus SVG download.
- Kept browser interaction read-only and free of external scripts/network
  dependencies.

## 0.1.0 — 2026-11-26

- Added the Rust `iws-knowledge-graph` CLI using the existing `iws-si`
  SQLite opener and v3.0.9 section schema.
- Built directed graph edges from the current outgoing and incoming SI local
  maps using the existing IWS CommonMark parser.
- Added SQL-backed SI search, document inspection, local graph traversal,
  reciprocal-map diagnostics, and explicit transactional `link`/`unlink`
  commands.
- Added the read-only, loopback-only browser UI in IWS SI terminology and
  layout.
- Documented setup, usage, methodology, source provenance, and this release.
