# Construction record: IWS Knowledge Graph Arsenal

This is the internal engineering record for the Arsenal. The public overview
and usage guide is [`README.md`](README.md).

**Prepared:** 2026-11-28, from the working files reviewed for this document.
**Scope:** the `knowledge_graph` Arsenal only. The IWS SI corpus and the
inspected GraphRAG source were read-only inputs; neither is copied into or
modified by this Arsenal.

## Purpose and construction approach

The Arsenal adapts a bounded set of GraphRAG graph and interface ideas to the
IWS Arsenal structure. It is designed to inspect the directed local maps
already authored in one SI corpus, not to infer semantic relations or recreate
the full GraphRAG application.

The implementation was organized using the Arsenal's tools, methodology,
representation, source-inventory, and formal-instructions boundaries:

- The Rust crate in `_tools/` reads the existing SI SQLite schema and builds an
  in-memory graph for each selected corpus.
- `_methodologies/` records how declarations are parsed, resolved, traversed,
  validated, and safely edited.
- `_representations/` provides a self-contained IWS browser interface served
  by the Rust crate.
- `_source/README.md` records which GraphRAG behavior and IWS compatibility
  sources were inspected.
- [`knowledge_graph_arsenal.md`](knowledge_graph_arsenal.md) defines the
  operator procedure and safety boundaries.

No GraphRAG source files or GraphRAG graph/note stores are part of the runtime.
This is a selective adaptation, not a line-by-line port or a claim of feature
parity.

## Source-to-IWS adaptation

The source inventory identifies the inspected GraphRAG graph behavior
(`general_tools/graph.py`) and UI references (`ui/visuals.py`, `ui/server.py`,
and the static UI assets). The adaptation translates those concepts into IWS
records and local-map evidence:

| GraphRAG-side concept | IWS implementation | Boundary |
| --- | --- | --- |
| Typed directed nodes and edges | Nodes use SI `SI_ID` as identity and preserve `id_i` as the SQLite row key. Edges are built from local-map declarations in SI Sections 1.4 and 1.5. | No graph is inferred from titles, abstracts, or text similarity. |
| Lookup and depth-k neighborhoods | `KnowledgeGraph` resolves SI IDs, unique ID prefixes, or exact titles, then traverses one to three hops. | A view is limited to one selected corpus. |
| Edge evidence and graph diagnostics | Each coalesced directed edge retains map kind, declaration direction, label, destination, and source line. Unresolved declarations and missing reciprocal entries are reported. | Validation is diagnostic; it never repairs data automatically. |
| Graph measures | The graph exposes degrees, weakly connected components, undirected-view density, and PageRank calculated over an undirected adjacency. | These are structural summaries, not semantic-quality scores. |
| Graph UI | Axum serves embedded HTML/JavaScript/CSS; the browser uses native SVG, an in-page force layout, filters, SI detail panels, and Mermaid source export. | No GraphRAG/PyVis runtime, CDN asset, external renderer, or remote service is required. |
| GraphRAG storage/search | The SI database is authoritative; search uses the existing `documents_fts` table. | No GraphRAG JSON graph store, Markdown note store, embeddings, vector index, or LLM pipeline is ported. |

The Rust crate reuses the `iws-si` storage/schema package and
`si-local-map` CommonMark parser through local Cargo path dependencies. It
does not read SI Markdown files from disk. For graph construction, the current
`SI_Section_1_4` and `SI_Section_1_5` database values are authoritative;
`original_markdown` is a preserved snapshot that may not reflect later section
edits.

## Architecture and data flow

1. A CLI operation or `serve` receives an explicit `--database` path. The
   database opener canonicalizes it, uses `iws_si::storage::open`, checks the
   `SL_V3.0.9` protocol and required schema columns, and requires the FTS index.
2. The database layer reads SI identifiers, row keys, titles, abstracts, and
   the two current local-map sections. `search` queries `documents_fts`;
   `read` returns the SI text sections.
3. The graph layer parses each map section with `si-local-map`, retaining
   declaration direction, kind, label, destination, and line. Outgoing A → B
   and incoming-in-B references to A resolve to the same directed edge.
4. Destinations resolve only against documents in the selected corpus. A
   reference that is external, unsupported, ambiguous, missing, or a
   self-reference is retained as unresolved evidence rather than turned into
   a placeholder node. Duplicate declarations for the same directed pair are
   coalesced without discarding evidence.
5. The graph is held in memory. The CLI returns JSON for corpus info, listing,
   search, record reads, a local graph, or validation. The browser starts with
   a global view and requests local views as filters/anchors change.
6. `serve` embeds the three `_representations/` assets at compile time and
   exposes read-only GET routes for the overview, search, graph, document,
   JavaScript, and CSS. It rejects non-loopback bind addresses. The graph
   snapshot is loaded at startup, so a server restart is needed after a
   separately authorized map edit.
7. `provider.rs` implements four read-only `iws-agent-tools` calls for info,
   search, view, and document reading. The module is not registered in an IWS
   Agent capability manifest in this Arsenal; it is not an agent or LLM
   orchestration layer.

The local view uses breadth-first search in the requested discovery direction
and depth (1–3), optionally filtered by map kind. After discovering nodes, it
includes all selected-kind edges induced among them, including shortcuts and
cycles. Displayed arrows always preserve authored SI direction. `validate`
reports unresolved references and an in-corpus edge whose map-kind declaration
lacks a matching declaration at the other endpoint.

## Folder responsibilities

| Path | Responsibility |
| --- | --- |
| [`README.md`](README.md) | GitHub-facing project overview, requirements, build/run commands, and usage limits. |
| [`knowledge_graph_arsenal.md`](knowledge_graph_arsenal.md) | Formal operator instructions and safety boundary. |
| [`CHANGELOG.md`](CHANGELOG.md) | Dated implementation history. |
| [`.gitignore`](.gitignore) | Excludes local build output and local/private files only; leaves `Cargo.lock` tracked. |
| [`_tools/Cargo.toml`](_tools/Cargo.toml), [`_tools/Cargo.lock`](_tools/Cargo.lock) | Rust 2024 package, local IWS path dependencies, and locked dependency versions. |
| [`_tools/src/main.rs`](_tools/src/main.rs) | CLI argument definitions, command dispatch, JSON output, and `--write` confirmation. |
| [`_tools/src/database.rs`](_tools/src/database.rs) | Explicit-path database opening, schema checks, record/list/search reads. |
| [`_tools/src/graph.rs`](_tools/src/graph.rs) | Map parsing/resolution, graph assembly, BFS views, evidence, statistics, and validation. |
| [`_tools/src/mutations.rs`](_tools/src/mutations.rs) | Transactional `link`/`unlink` logic and narrow local-map writes. |
| [`_tools/src/server.rs`](_tools/src/server.rs) | Loopback Axum server, read-only API, and compile-time embedded UI assets. |
| [`_tools/src/provider.rs`](_tools/src/provider.rs) | Read-only IWS agent-tool provider adapter; not capability-manifest registration. |
| [`_methodologies/knowledge_graph_methodology.md`](_methodologies/knowledge_graph_methodology.md) | Construction, traversal, validation, and authorized mutation procedure. |
| [`_representations/index.html`](_representations/index.html), [`app.js`](_representations/app.js), [`style.css`](_representations/style.css) | Offline IWS-styled browser view and interaction code. |
| [`_source/README.md`](_source/README.md) | Inspected-source inventory and compatibility-source notes. |

## Storage and safety invariants

- Every data command receives an explicit database path. The tool does not
  select a default corpus or combine multiple books.
- Read-only CLI, provider, and browser operations open the corpus read-only.
  The browser server binds only to IPv4/IPv6 loopback and exposes no write API.
- The only corpus-changing CLI operations are `link` and `unlink`; the CLI
  refuses either operation unless `--write` is supplied.
- A link operation updates the source's outgoing and target's incoming local
  map. An unlink removes only the requested map kind and refuses a
  non-canonical or multi-link line rather than deleting surrounding content.
- Each operation runs in an immediate SQLite transaction. For each changed
  section, the previous value is appended to `section_history` and
  `updated_at` is updated.
- Writes are limited to `SI_Section_1_4`, `SI_Section_1_5`,
  `section_history`, and `updated_at`. The tool does not rewrite
  `original_markdown`, `source_sha256`, facsimile BLOBs, or unrelated SI
  sections.
- Database text is untrusted display data. The browser creates text nodes
  rather than inserting corpus text as HTML, and loads no external scripts or
  assets.
- GraphRAG source and the shared SI implementation are dependencies/references,
  not files owned or modified by this Arsenal.

## Build, test, and verification

Build from `_tools` in the full IWS directory layout. The Cargo manifest uses
these sibling source trees relative to `_tools`:

- `../../../IWS_Agent/IWS_IPP_Agent_basic_tools`
- `../../../IWS_SI/SI_core`
- `../../../IWS_SI/SI_Utility_module/local_map_tools`

The documented baseline commands are:

```powershell
cargo test
cargo build --release
cargo run --release -- --help
```

The existing Rust tests cover map declaration coalescing and evidence,
depth/direction/kind traversal, induced shortcut edges, unresolved external
references, FTS search, transactional/idempotent local-map edits, refusal of
multi-link removal, embedded UI assets, explicit global scope, and invalid
provider inputs. Their presence is visible in the source; it is not evidence
that a particular test run passed.

**Verification record for this document:** the commands, relative dependency
paths, and feature claims were checked against the manifest, CLI definitions,
server, graph/mutation modules, tool README, methodology, source inventory, and
representation on 2026-11-28. This documentation/configuration-only update did
not run `cargo test` or build the crate, and it did not change tool code.

## Historical record and source-version caveat

The [change log](CHANGELOG.md) records the initial Rust/SI graph CLI and
loopback UI as `0.1.0` on 2026-11-26, and the global/local force-layout UI
enhancements as unreleased work dated 2026-11-27. These dates describe the
existing project log; they are not a build result or a claim that the current
tests were run on those dates.

The [source inventory](_source/README.md) records GraphRAG files inspected but
does not record a remote repository URL, tag, or commit SHA for that source.
Consequently, this document describes the recorded adaptation and current
working files; it cannot establish a pinned upstream version or complete
GraphRAG parity.

## Maintenance procedure

1. Keep `Cargo.lock` under version control. The local path dependencies and
   the current `SL_V3.0.9` schema are part of the build contract.
2. When SI schema or map semantics change, review the `iws-si` opener and
   `si-local-map` parser before changing this crate. Update the methodology,
   source inventory, and focused tests together.
3. When changing the browser, keep `_representations/index.html`, `app.js`,
   and `style.css` aligned with routes and response shapes in `server.rs`.
   These assets are embedded at compile time, so rebuild before testing UI
   changes.
4. Run `cargo test` and `cargo build --release` from `_tools` in the complete
   IWS checkout. Smoke-test CLI commands with a deliberately selected
   `corpus.sqlite`; use the browser only on loopback.
5. Before any authorized `link` or `unlink`, verify the exact per-book
   database and preserve a backup. Review the returned changed sections and
   validation report; restart a running UI to reload its graph snapshot.
6. If the upstream GraphRAG comparison is revisited, add its repository URL,
   immutable revision, inspection date, and files compared to
   `_source/README.md`. Do not describe the adaptation as complete parity
   without a scoped, version-pinned comparison.

## Known differences and gaps

- The only graph source is the current outgoing/incoming SI local map in one
  selected corpus; there is no cross-corpus merge or inferred relationship
  generation.
- References outside that corpus do not become nodes. They remain unresolved
  for review.
- GraphRAG's Python application, note/JSON graph storage, retrieval and
  embedding pipeline, and LLM/agent orchestration are not included. The
  read-only `ToolProvider` adapter is not registered as an IWS Agent
  capability here.
- The browser is an offline IWS representation, not the original GraphRAG
  visualization stack. Mermaid mode exports source; a renderer is not bundled.
- The upstream comparison is not tied to an immutable GraphRAG revision and
  no complete feature-parity or performance benchmark is recorded.

## Related documentation

- [GitHub-facing README](README.md)
- [Arsenal instructions](knowledge_graph_arsenal.md)
- [Methodology](_methodologies/knowledge_graph_methodology.md)
- [Source inventory](_source/README.md)
- [Tool environment and command reference](_tools/README.md)
- [Change log](CHANGELOG.md)
