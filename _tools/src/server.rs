use std::path::PathBuf;
use std::{net::SocketAddr, sync::Arc};

use anyhow::{Context, Result, ensure};
use axum::{
    Json, Router,
    extract::{Path as RoutePath, Query, State},
    http::{HeaderValue, StatusCode, header},
    response::{Html, IntoResponse, Response},
    routing::get,
};
use serde::Deserialize;
use tokio::net::TcpListener;

use crate::{
    database::{self, DatabaseInfo, DocumentRecord, SearchHit},
    graph::{GraphView, KnowledgeGraph, MapKindFilter, TraversalDirection},
};

const INDEX_HTML: &str = include_str!("../../_representations/index.html");
const APP_JS: &str = include_str!("../../_representations/app.js");
const STYLE_CSS: &str = include_str!("../../_representations/style.css");

#[derive(Clone)]
struct AppState {
    database: PathBuf,
    graph: Arc<KnowledgeGraph>,
}

#[derive(Debug)]
struct ApiError {
    status: StatusCode,
    message: String,
}

impl ApiError {
    fn bad_request(message: impl Into<String>) -> Self {
        Self {
            status: StatusCode::BAD_REQUEST,
            message: message.into(),
        }
    }

    fn not_found(message: impl Into<String>) -> Self {
        Self {
            status: StatusCode::NOT_FOUND,
            message: message.into(),
        }
    }
}

impl From<anyhow::Error> for ApiError {
    fn from(error: anyhow::Error) -> Self {
        Self {
            status: StatusCode::INTERNAL_SERVER_ERROR,
            message: error.to_string(),
        }
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        (
            self.status,
            Json(serde_json::json!({ "error": self.message })),
        )
            .into_response()
    }
}

#[derive(Debug, Deserialize)]
struct GraphQuery {
    #[serde(default = "default_scope")]
    scope: GraphScope,
    anchor: Option<String>,
    #[serde(default = "default_depth")]
    depth: u8,
    #[serde(default = "default_direction")]
    direction: TraversalDirection,
    #[serde(default = "default_kind")]
    kind: MapKindFilter,
}

#[derive(Debug, Clone, Copy, Eq, PartialEq, Deserialize)]
#[serde(rename_all = "snake_case")]
enum GraphScope {
    Global,
    Local,
}

fn default_scope() -> GraphScope {
    GraphScope::Local
}

#[derive(Debug, Deserialize)]
struct SearchQuery {
    q: String,
    #[serde(default = "default_limit")]
    limit: u32,
}

fn default_depth() -> u8 {
    3
}

fn default_direction() -> TraversalDirection {
    TraversalDirection::Both
}

fn default_kind() -> MapKindFilter {
    MapKindFilter::All
}

fn default_limit() -> u32 {
    30
}

pub async fn serve(database_path: PathBuf, bind: SocketAddr) -> Result<()> {
    ensure!(
        bind.ip().is_loopback(),
        "The IWS graph UI binds to loopback only; use 127.0.0.1 or ::1"
    );
    let connection = database::open_database(&database_path, false)?;
    let graph_snapshot = Arc::new(KnowledgeGraph::from_connection(&connection)?);

    let app = Router::new()
        .route("/", get(index))
        .route("/app.js", get(app_js))
        .route("/style.css", get(style_css))
        .route("/api/overview", get(overview))
        .route("/api/search", get(search))
        .route("/api/graph", get(graph))
        .route("/api/document/{si_id}", get(document))
        .with_state(AppState {
            database: database_path,
            graph: graph_snapshot,
        });
    let listener = TcpListener::bind(bind)
        .await
        .with_context(|| format!("Bind IWS graph UI to {bind}"))?;
    eprintln!("IWS SI Knowledge Graph UI: http://{bind}/");
    axum::serve(listener, app)
        .await
        .context("IWS graph UI server stopped unexpectedly")
}

async fn index() -> Html<&'static str> {
    Html(INDEX_HTML)
}

async fn app_js() -> Response {
    asset("text/javascript; charset=utf-8", APP_JS)
}

async fn style_css() -> Response {
    asset("text/css; charset=utf-8", STYLE_CSS)
}

fn asset(content_type: &'static str, body: &'static str) -> Response {
    (
        [(header::CONTENT_TYPE, HeaderValue::from_static(content_type))],
        body,
    )
        .into_response()
}

async fn overview(State(state): State<AppState>) -> Result<Json<DatabaseInfo>, ApiError> {
    let connection = database::open_database(&state.database, false)?;
    Ok(Json(database::database_info(&connection, &state.database)?))
}

async fn search(
    State(state): State<AppState>,
    Query(query): Query<SearchQuery>,
) -> Result<Json<Vec<SearchHit>>, ApiError> {
    if !(1..=1000).contains(&query.limit) {
        return Err(ApiError::bad_request("Limit must be between 1 and 1000"));
    }
    let connection = database::open_database(&state.database, false)?;
    let hits = database::search_documents(&connection, &query.q, query.limit)
        .map_err(|error| ApiError::bad_request(error.to_string()))?;
    Ok(Json(hits))
}

async fn graph(
    State(state): State<AppState>,
    Query(query): Query<GraphQuery>,
) -> Result<Json<GraphView>, ApiError> {
    Ok(Json(graph_view_for(&state.graph, query)?))
}

fn graph_view_for(
    graph: &KnowledgeGraph,
    query: GraphQuery,
) -> std::result::Result<GraphView, ApiError> {
    if !(1..=3).contains(&query.depth) {
        return Err(ApiError::bad_request("Depth must be 1, 2, or 3"));
    }
    if query.scope == GraphScope::Global {
        return Ok(graph.global_view(query.kind));
    }
    let Some(anchor) = query.anchor.or_else(|| graph.default_anchor()) else {
        return Ok(graph.global_view(query.kind));
    };
    let anchor = graph
        .resolve_anchor(&anchor)
        .map_err(|error| ApiError::not_found(error.to_string()))?;
    graph
        .local_view(&anchor, query.depth, query.direction, query.kind)
        .map_err(|error| ApiError::bad_request(error.to_string()))
}

async fn document(
    State(state): State<AppState>,
    RoutePath(si_id): RoutePath<String>,
) -> Result<Json<DocumentRecord>, ApiError> {
    let connection = database::open_database(&state.database, false)?;
    let resolved = database::resolve_document_id(&connection, &si_id)
        .map_err(|error| ApiError::not_found(error.to_string()))?;
    Ok(Json(database::read_document(&connection, &resolved)?))
}

#[cfg(test)]
mod tests {
    use super::*;
    use rusqlite::{Connection, params};

    fn graph_fixture() -> anyhow::Result<KnowledgeGraph> {
        let connection = Connection::open_in_memory()?;
        connection.execute_batch(iws_si::storage::SCHEMA)?;
        connection.execute(
            "INSERT INTO documents
                (SI_ID, SI_Section_1_1, source_path, source_sha256, original_markdown)
             VALUES (?1, ?2, ?3, '', '')",
            params![
                "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa-ISBN123-a",
                "Alpha",
                "alpha.md"
            ],
        )?;
        KnowledgeGraph::from_connection(&connection)
    }

    #[test]
    fn ui_assets_are_embedded_and_use_no_remote_script_sources() {
        assert!(INDEX_HTML.contains("SL_V3.0.9"));
        assert!(APP_JS.contains("/api/graph"));
        assert!(INDEX_HTML.contains("scope-global"));
        assert!(APP_JS.contains("function forceStep()"));
        assert!(APP_JS.contains("function centerSelectedNode"));
        assert!(APP_JS.contains("function makeMermaidSource"));
        assert!(!APP_JS.contains("innerHTML"));
        assert!(STYLE_CSS.contains("--iws-"));
        assert!(!INDEX_HTML.contains("https://"));
    }

    #[test]
    fn explicit_global_scope_does_not_fall_back_to_the_default_anchor() -> anyhow::Result<()> {
        let graph = graph_fixture()?;
        let query: GraphQuery = serde_json::from_value(serde_json::json!({
            "scope": "global",
            "anchor": "not-an-si-id"
        }))?;
        let view = graph_view_for(&graph, query).expect("global graph view should be available");
        assert_eq!(view.anchor_si_id, None);
        assert_eq!(view.nodes.len(), 1);
        assert_eq!(view.depth, 0);

        let local_query: GraphQuery = serde_json::from_value(serde_json::json!({
            "scope": "local",
            "anchor": "Alpha"
        }))?;
        let local =
            graph_view_for(&graph, local_query).expect("local graph view should be available");
        assert_eq!(
            local.anchor_si_id.as_deref(),
            Some("aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa-ISBN123-a")
        );
        Ok(())
    }
}
