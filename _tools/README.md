# IWS Knowledge Graph Tools

## Environment and dependencies

- Rust edition 2024. The project’s Windows toolchain is MSVC; install Rust
  through rustup and the Visual Studio Build Tools Desktop C++ workload if
  they are not already available.
- No Conda environment, Python package, API credential, external SQLite
  installation, or runtime network service is required. `rusqlite` bundles
  SQLite.
- The shared IWS environment record is in
  [`IWS_Aresenal/_python_env/README.md`](../../_python_env/README.md); it
  explicitly records that this Rust-only arsenal has no Python/Conda setup.
- The crate reuses `IWS_SI\SI_core` (`iws-si`) for the current database
  opener/schema and `IWS_SI\SI_Utility_module\local_map_tools`
  (`si-local-map`) for CommonMark local-map parsing. Those are read-only
  dependencies; this arsenal does not change their source.
- Cargo needs access to its crate cache or registry during the first build.
  The executable itself reads only the explicitly supplied corpus path.

## Build and test

Run directly from this folder:

```powershell
cargo test
cargo build --release
cargo run --release -- --help
```

The package has its own Cargo workspace boundary and lockfile, so it can be
built with `--manifest-path` without editing the IWS root workspace manifest.

## Commands

All commands that read or write SI data require `--database`:

```powershell
$db = '..\..\..\IWS_SI\SI_construct\_CFA\L1_V1\corpus.sqlite'
cargo run -- info --database $db
cargo run -- list --database $db --limit 20
cargo run -- search --database $db 'growth'
cargo run -- read --database $db --id '<full-SI_ID-or-unique-prefix>'
cargo run -- graph --database $db --anchor '<SI_ID-or-exact-title>' --depth 3 --direction both --kind all
cargo run -- validate --database $db
cargo run -- serve --database $db --bind 127.0.0.1:8765
```

Use `link` or `unlink` only for an explicitly authorized SI edit:

```powershell
cargo run -- link --database $db --source '<source-SI_ID>' --target '<target-SI_ID>' --kind content --write
cargo run -- unlink --database $db --source '<source-SI_ID>' --target '<target-SI_ID>' --kind content --write
```

`search` uses SQLite FTS5 syntax from `documents_fts`. The browser UI is
read-only and loopback-only. CLI output is JSON for agent/tool consumption.

The browser starts in a local graph at depth one, anchored on a content
document. Use the Global/Local controls, depth, direction, and map-kind filters
to change the view. Selecting a node only
opens its SI record; **Center selected** explicitly rebuilds and centers the
local neighborhood around it. SVG mode supports force settling, node dragging,
pan/zoom, fit, hover details, and SVG download; Interactive mode reheats the
force layout. Mermaid mode exposes offline relationship source for download.
The UI performs no corpus writes and makes no external script/network requests.
It reuses an in-memory graph snapshot while serving; restart the server after
an authorized CLI `link` or `unlink` operation to load changed map sections.

