use std::path::PathBuf;

use async_trait::async_trait;
use iws_agent_tools::{ReplayPolicy, ToolDescriptor, ToolFault, ToolProvider};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::{
    database,
    graph::{KnowledgeGraph, MapKindFilter, TraversalDirection},
};

pub const SEARCH_TOOL_ID: &str = "knowledge_graph.search";
pub const VIEW_TOOL_ID: &str = "knowledge_graph.view";
pub const INFO_TOOL_ID: &str = "knowledge_graph.info";
pub const READ_DOCUMENT_TOOL_ID: &str = "knowledge_graph.read_document";

const MAX_INPUT_BYTES: usize = 4096;
const MAX_RESULT_BYTES: usize = 512 * 1024;
const MAX_SEARCH_LIMIT: u32 = 50;

pub struct KnowledgeGraphTools {
    database_path: PathBuf,
    descriptors: Vec<ToolDescriptor>,
}

impl KnowledgeGraphTools {
    pub fn new(database_path: PathBuf) -> Self {
        Self {
            database_path,
            descriptors: vec![
                ToolDescriptor {
                    tool_id: INFO_TOOL_ID.to_owned(),
                    version: "1".to_owned(),
                    description: "Read summary information for the configured SI corpus."
                        .to_owned(),
                    request_schema: json!({"type":"object","properties":{},"additionalProperties":false}),
                    result_schema: json!({"type":"object"}),
                    authority_scope: "knowledge_graph:read".to_owned(),
                    replay_policy: ReplayPolicy::Idempotent,
                },
                ToolDescriptor {
                    tool_id: READ_DOCUMENT_TOOL_ID.to_owned(),
                    version: "1".to_owned(),
                    description: "Read one SI document from the configured corpus.".to_owned(),
                    request_schema: json!({"type":"object","required":["selector"],"properties":{"selector":{"type":"string","minLength":1,"maxLength":256}},"additionalProperties":false}),
                    result_schema: json!({"type":"object"}),
                    authority_scope: "knowledge_graph:read".to_owned(),
                    replay_policy: ReplayPolicy::Idempotent,
                },
                ToolDescriptor {
                    tool_id: SEARCH_TOOL_ID.to_owned(),
                    version: "1".to_owned(),
                    description: "Search the configured read-only SL v3.0.9 SI corpus.".to_owned(),
                    request_schema: json!({
                        "type":"object",
                        "required":["query"],
                        "properties":{
                            "query":{"type":"string","minLength":1,"maxLength":512},
                            "limit":{"type":"integer","minimum":1,"maximum":MAX_SEARCH_LIMIT}
                        },
                        "additionalProperties":false
                    }),
                    result_schema: json!({"type":"object","required":["count","results"]}),
                    authority_scope: "knowledge_graph:read".to_owned(),
                    replay_policy: ReplayPolicy::Idempotent,
                },
                ToolDescriptor {
                    tool_id: VIEW_TOOL_ID.to_owned(),
                    version: "1".to_owned(),
                    description:
                        "Read a bounded neighborhood from the configured SI knowledge graph."
                            .to_owned(),
                    request_schema: json!({
                        "type":"object",
                        "required":["anchor"],
                        "properties":{
                            "anchor":{"type":"string","minLength":1,"maxLength":256},
                            "depth":{"type":"integer","minimum":1,"maximum":3},
                            "direction":{"enum":["outgoing","incoming","both"]},
                            "kind":{"enum":["all","source","content","unspecified"]}
                        },
                        "additionalProperties":false
                    }),
                    result_schema: json!({"type":"object"}),
                    authority_scope: "knowledge_graph:read".to_owned(),
                    replay_policy: ReplayPolicy::Idempotent,
                },
            ],
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SearchRequest {
    query: String,
    #[serde(default)]
    limit: Option<u32>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ViewRequest {
    anchor: String,
    #[serde(default)]
    depth: Option<u8>,
    #[serde(default)]
    direction: Option<TraversalDirection>,
    #[serde(default)]
    kind: Option<MapKindFilter>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ReadDocumentRequest {
    selector: String,
}

#[async_trait]
impl ToolProvider for KnowledgeGraphTools {
    fn descriptors(&self) -> &[ToolDescriptor] {
        &self.descriptors
    }

    async fn invoke(&self, tool_id: &str, request: Value) -> Result<Value, ToolFault> {
        let encoded = serde_json::to_vec(&request).map_err(|_| ToolFault::InvalidRequest)?;
        if encoded.len() > MAX_INPUT_BYTES {
            return Err(ToolFault::LimitExceeded);
        }
        let result = match tool_id {
            INFO_TOOL_ID => {
                if !request.as_object().is_some_and(serde_json::Map::is_empty) {
                    return Err(ToolFault::InvalidRequest);
                }
                let connection = database::open_database(&self.database_path, false)
                    .map_err(|_| ToolFault::ReadFailed)?;
                let info = database::database_info(&connection, &self.database_path)
                    .map_err(|_| ToolFault::ReadFailed)?;
                serde_json::to_value(info).map_err(|_| ToolFault::InvalidResult)?
            }
            READ_DOCUMENT_TOOL_ID => {
                let request: ReadDocumentRequest =
                    serde_json::from_value(request).map_err(|_| ToolFault::InvalidRequest)?;
                if request.selector.trim().is_empty() || request.selector.len() > 256 {
                    return Err(ToolFault::InvalidRequest);
                }
                let connection = database::open_database(&self.database_path, false)
                    .map_err(|_| ToolFault::ReadFailed)?;
                let record = database::read_document(&connection, &request.selector)
                    .map_err(|_| ToolFault::InvalidRequest)?;
                serde_json::to_value(record).map_err(|_| ToolFault::InvalidResult)?
            }
            SEARCH_TOOL_ID => {
                let request: SearchRequest =
                    serde_json::from_value(request).map_err(|_| ToolFault::InvalidRequest)?;
                if request.query.trim().is_empty() || request.query.len() > 512 {
                    return Err(ToolFault::InvalidRequest);
                }
                let limit = request.limit.unwrap_or(20);
                if !(1..=MAX_SEARCH_LIMIT).contains(&limit) {
                    return Err(ToolFault::InvalidRequest);
                }
                let connection = database::open_database(&self.database_path, false)
                    .map_err(|_| ToolFault::ReadFailed)?;
                let results = database::search_documents(&connection, &request.query, limit)
                    .map_err(|_| ToolFault::InvalidRequest)?;
                json!({"count":results.len(),"results":results})
            }
            VIEW_TOOL_ID => {
                let request: ViewRequest =
                    serde_json::from_value(request).map_err(|_| ToolFault::InvalidRequest)?;
                if request.anchor.trim().is_empty() || request.anchor.len() > 256 {
                    return Err(ToolFault::InvalidRequest);
                }
                let depth = request.depth.unwrap_or(2);
                if !(1..=3).contains(&depth) {
                    return Err(ToolFault::InvalidRequest);
                }
                let connection = database::open_database(&self.database_path, false)
                    .map_err(|_| ToolFault::ReadFailed)?;
                let graph = KnowledgeGraph::from_connection(&connection)
                    .map_err(|_| ToolFault::ReadFailed)?;
                let anchor = graph
                    .resolve_anchor(&request.anchor)
                    .map_err(|_| ToolFault::InvalidRequest)?;
                let view = graph
                    .local_view(
                        &anchor,
                        depth,
                        request.direction.unwrap_or(TraversalDirection::Both),
                        request.kind.unwrap_or(MapKindFilter::All),
                    )
                    .map_err(|_| ToolFault::InvalidRequest)?;
                serde_json::to_value(view).map_err(|_| ToolFault::InvalidResult)?
            }
            _ => return Err(ToolFault::NotFound),
        };
        if serde_json::to_vec(&result)
            .map_err(|_| ToolFault::InvalidResult)?
            .len()
            > MAX_RESULT_BYTES
        {
            return Err(ToolFault::LimitExceeded);
        }
        Ok(result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn rejects_invalid_queries_before_opening_the_database() {
        let tools = KnowledgeGraphTools::new(PathBuf::from("missing-corpus.sqlite"));
        assert_eq!(
            tools.invoke(SEARCH_TOOL_ID, json!({})).await,
            Err(ToolFault::InvalidRequest)
        );
        assert_eq!(
            tools
                .invoke(VIEW_TOOL_ID, json!({"anchor":"x","depth":4}))
                .await,
            Err(ToolFault::InvalidRequest)
        );
        assert_eq!(
            tools
                .invoke(SEARCH_TOOL_ID, json!({"query":"growth","limit":51}))
                .await,
            Err(ToolFault::InvalidRequest)
        );
        assert_eq!(
            tools.invoke(INFO_TOOL_ID, json!({"unexpected":true})).await,
            Err(ToolFault::InvalidRequest)
        );
        assert_eq!(
            tools.invoke(READ_DOCUMENT_TOOL_ID, json!({})).await,
            Err(ToolFault::InvalidRequest)
        );
    }
}
