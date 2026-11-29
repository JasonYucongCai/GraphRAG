# IWS Knowledge Graph Arsenal

A Rust CLI and local browser for exploring directed relationships recorded in
one Scientific Infrastructure (SI) `corpus.sqlite`. The graph is derived from
the corpus's current local-map sections; SQLite remains the source of truth,
and no second graph database is written.

This Arsenal adapts selected graph traversal and visualization ideas from
GraphRAG. It is not a complete GraphRAG port, an LLM/RAG pipeline, or a semantic
relationship extractor. The crate includes a read-only IWS `ToolProvider`
adapter, but does not register it in an IWS Agent capability manifest.

## Capabilities

- Inspect corpus metadata and SI records; list documents and search the
  existing SQLite FTS5 index.
- Build an anchor-centered, one-to-three-hop directed neighborhood in the CLI.
- View the complete corpus graph or a local neighborhood in the browser, with
  Source Map, Content Map, and legacy unspecified-map filters.
- Inspect SI sections, map declaration direction/kind/line evidence, and
  unresolved references; validate unresolved and missing-reciprocal
  declarations without automatically changing them.
- Export the current browser graph as SVG or as offline Mermaid relationship
  source (`.mmd`).
- Edit a local map only through the separate `link` and `unlink` CLI commands,
  which require `--write`.

## Requirements and corpus location

- Rust stable with Rust 2024 edition support. On Windows, use the MSVC Rust
  toolchain and install Visual Studio Build Tools with the Desktop C++
  workload.
- Build from the full IWS checkout. `_tools/Cargo.toml` uses local path
  dependencies on `IWS_Agent/IWS_IPP_Agent_basic_tools`,
  `IWS_SI/SI_core`, and `IWS_SI/SI_Utility_module/local_map_tools`, relative
  to `_tools`; this folder alone is not a self-contained Cargo checkout.
- No Conda/Python environment, API credential, or separately installed SQLite
  is required. Cargo may need registry access the first time it downloads
  dependencies; the running application uses the explicitly selected local
  corpus and loopback UI.
- The Knowledge Graph crate does not embed a default corpus. Supply
  `--database` explicitly for every command that reads or changes corpus data.
  The IWS_SI checkout includes constructed CFA/CFT corpora. The expected format is `SL_V3.0.9`
  (schema version `1`) with the SI section columns and `documents_fts` index.
  The tool does not discover a default database.

## Build and run

From the Arsenal directory in PowerShell:

```powershell
Set-Location .\_tools
cargo test
cargo build --release
cargo run --release -- --help
```

From `_tools`, set `$db` to the intended per-book corpus. This relative example
assumes the full IWS directory layout; substitute an absolute path if your
checkout or corpus is elsewhere.

```powershell
$db = '..\..\..\IWS_SI\SI_construct\_CFA\L1_V1\corpus.sqlite'

cargo run --release -- info --database $db
cargo run --release -- list --database $db --limit 20
cargo run --release -- search --database $db 'growth'
cargo run --release -- read --database $db --id '<full-SI_ID-or-unique-prefix>'
cargo run --release -- graph --database $db --anchor '<SI_ID-prefix-or-exact-title>' --depth 3 --direction both --kind all
cargo run --release -- validate --database $db
```

`search` accepts SQLite FTS5 query syntax and returns JSON. `list` and `search`
have configurable limits from 1 to 1,000 (default 20). The CLI `graph` command
is local/anchor-based; the browser provides the global graph.

### Read-only browser

Start the browser service from `_tools`:

```powershell
cargo run --release -- serve --database $db
```

Open [http://127.0.0.1:8765/](http://127.0.0.1:8765/) and stop the service with
Ctrl+C. The default bind is loopback-only; a custom `--bind` must be a loopback
address such as `127.0.0.1` or `::1`. The browser opens in Local scope at depth
one with a content document as its initial anchor. Use the Global/Local controls
to change scope and select another anchor, depth, traversal direction, or map kind.

The IWS Arsenal embed is backed by the constructed corpus at
`IWS_SI/SI_construct/_CFA/L1_V1/corpus.sqlite` and exposes bounded local graph
views. It omits Global scope because the IWS capability bridge routes selected
anchor queries rather than unbounded whole-corpus results.
Selecting a node reads its SI record; **Center selected** is the explicit
action that rebuilds the local view around that document.

The UI uses a native SVG force layout with drag, pan, zoom, fit, and hover
inspection. Interactive mode reheats the force simulation. Mermaid mode shows
the generated relationship source and downloads `.mmd`; it does not include a
remote Mermaid renderer. The server embeds the local HTML, JavaScript, and CSS;
the browser loads no third-party scripts or assets, and all API traffic stays
on the loopback server. The UI is read-only and holds an in-memory graph
snapshot; restart `serve` after an authorized CLI edit to load changed map
sections.

### Explicitly authorized local-map edits

Only `link` and `unlink` write to the corpus, and both require `--write`:

```powershell
cargo run --release -- link --database $db --source '<source-SI_ID>' --target '<target-SI_ID>' --kind content --write
cargo run --release -- unlink --database $db --source '<source-SI_ID>' --target '<target-SI_ID>' --kind content --write
```

These commands update the matching outgoing and incoming map sections in one
SQLite transaction and record previous values in `section_history`. They do
not rewrite `original_markdown`, `source_sha256`, facsimile data, or unrelated
SI sections. `unlink` refuses to remove a non-canonical or multi-link line.
Review the selected corpus and back it up before authorizing a write.

## Graph and data boundaries

- `SI_ID` is the graph identity; `id_i` is retained as the SQLite row key.
- Edges come only from the current `documents.SI_Section_1_4` and
  `documents.SI_Section_1_5` values, parsed by the existing
  `si-local-map` CommonMark parser. `original_markdown` is a preserved source
  snapshot, not the graph input.
- An outgoing declaration in A naming B means A → B. An incoming declaration
  in B naming A means the same edge. Matching declarations are coalesced while
  preserving each declaration as evidence; the tool does not invent a
  reciprocal entry.
- Only targets that resolve to documents in the selected corpus become graph
  nodes. External, unsupported, ambiguous, missing/cross-corpus, and
  self-referencing destinations remain unresolved evidence.
- In local mode, direction and map kind control breadth-first discovery. The
  result then includes all selected-kind edges between discovered nodes, so
  shortcuts and cycles are expected; hop depth is not a hierarchy assertion.
- Graph statistics and PageRank describe the selected corpus snapshot. They do
  not establish semantic correctness or information quality.

## Documentation

- [Construction and maintenance record](project_readme.md)
- [Arsenal operating instructions](knowledge_graph_arsenal.md)
- [Graph methodology](_methodologies/knowledge_graph_methodology.md)
- [Inspected-source inventory](_source/README.md)
- [Crate environment and command reference](_tools/README.md)
- [Change log](CHANGELOG.md)
