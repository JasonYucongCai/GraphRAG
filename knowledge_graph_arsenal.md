# Knowledge Graph Arsenal Instructions

## Purpose

Use the Rust knowledge-graph tool to search, inspect, validate, and visualize
local-map relationships in an existing SL v3.0.9 SI SQLite corpus. The SI
database is authoritative; graph output is derived for a request and is not
stored as a second graph database.

## Operating procedure

1. Select the intended per-book `corpus.sqlite` and run `info`. Stop if the
   tool rejects its schema version or SI protocol version.
2. Use `search`, `list`, or `read` to identify documents by their `SI_ID`,
   title, and `id_i`. Do not treat `id_i` as a replacement for `SI_ID`.
3. Use `graph` with a known anchor and a level from 1 through 3. Choose
   `outgoing`, `incoming`, or `both` for discovery, and choose a map kind when
   the task needs to distinguish Source Map, Content Map, and legacy
   unspecified declarations.
4. Review the returned declaration evidence and unresolved targets. Do not
   infer an edge from a title, abstract, or an unverified external reference.
   The graph tool does not invent missing reciprocals.
5. Use `validate` to inspect unresolved declarations and map reciprocity
   differences. These are review findings, not automatic permission to repair
   or delete SI content.
6. Use the browser representation through `serve` for interactive inspection.
   It binds to loopback and performs no database writes.
7. Change a local map only when explicitly authorized. Run `link` or `unlink`
   with `--write`; these commands edit both endpoint map entries in a
   transaction and append the previous values to `section_history`.

## Boundaries

- Provide the exact `--database` path for every command; never assume an active
  corpus or modify the SI file map.
- A graph is limited to one selected corpus. Cross-corpus or absent SI targets
  remain unresolved until the relevant corpus is selected.
- Traversal depth is a hop count, not a textbook hierarchy assertion.
- Read-only operations never mutate the corpus. Write operations change only
  `SI_Section_1_4`, `SI_Section_1_5`, `section_history`, and `updated_at`.
- Python/Conda setup is not required. The Rust/MSVC build requirements are
  recorded in the sibling [IWS environment register](../_python_env/README.md).
- Treat database content as untrusted display data. The UI uses text-only DOM
  insertion and makes no external script or network requests.
- The tool is not integrated into an IWS Agent capability manifest; this
  arsenal remains independently runnable within the requested folder scope.
