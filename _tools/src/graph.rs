use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};
use std::path::Path;

use anyhow::{Result, bail, ensure};
use clap::ValueEnum;
use percent_encoding::percent_decode_str;
use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use si_local_map::{Direction as ParsedDirection, MapKind as ParsedMapKind, parse_markdown};

use crate::database::{self, GraphDocument};

#[derive(Debug, Clone, Copy, Eq, PartialEq, Ord, PartialOrd, Serialize, Deserialize, ValueEnum)]
#[serde(rename_all = "snake_case")]
#[clap(rename_all = "snake_case")]
pub enum TraversalDirection {
    Outgoing,
    Incoming,
    Both,
}

#[derive(Debug, Clone, Copy, Eq, PartialEq, Ord, PartialOrd, Serialize, Deserialize, ValueEnum)]
#[serde(rename_all = "snake_case")]
#[clap(rename_all = "snake_case")]
pub enum MapKindFilter {
    All,
    Source,
    Content,
    Unspecified,
}

#[derive(Debug, Clone, Serialize)]
pub struct MapEvidence {
    pub declared_in_si_id: String,
    pub direction: TraversalDirection,
    pub kind: MapKindFilter,
    pub label: String,
    pub destination: String,
    pub line: usize,
}

#[derive(Debug, Clone, Serialize)]
pub struct GraphNode {
    pub id_i: i64,
    pub si_id: String,
    pub title: String,
    pub abstract_text: String,
    pub is_book_index: bool,
    pub level: usize,
    pub discovery_parent: Option<String>,
    pub in_degree: usize,
    pub out_degree: usize,
    pub pagerank: f64,
}

#[derive(Debug, Clone, Serialize)]
pub struct GraphEdge {
    pub edge_id: String,
    pub source_si_id: String,
    pub target_si_id: String,
    pub map_kinds: Vec<MapKindFilter>,
    pub declarations: Vec<MapEvidence>,
}

#[derive(Debug, Clone, Serialize)]
pub struct UnresolvedMapReference {
    pub declared_in_si_id: String,
    pub direction: TraversalDirection,
    pub kind: MapKindFilter,
    pub label: String,
    pub destination: String,
    pub line: usize,
    pub reason: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct GraphStats {
    pub node_count: usize,
    pub edge_count: usize,
    pub unresolved_reference_count: usize,
    pub weak_component_count: usize,
    pub undirected_density: f64,
}

#[derive(Debug, Clone, Serialize)]
pub struct GraphView {
    pub anchor_si_id: Option<String>,
    pub depth: u8,
    pub direction: TraversalDirection,
    pub kind: MapKindFilter,
    pub nodes: Vec<GraphNode>,
    pub edges: Vec<GraphEdge>,
    pub unresolved: Vec<UnresolvedMapReference>,
    pub stats: GraphStats,
    pub truncated: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct ReciprocalMapIssue {
    pub source_si_id: String,
    pub target_si_id: String,
    pub kind: MapKindFilter,
    pub missing_declaration: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct ValidationReport {
    pub status: String,
    pub document_count: usize,
    pub declaration_count: usize,
    pub resolved_edge_count: usize,
    pub unresolved: Vec<UnresolvedMapReference>,
    pub reciprocal_map_issues: Vec<ReciprocalMapIssue>,
}

#[derive(Debug)]
pub struct KnowledgeGraph {
    nodes: BTreeMap<String, GraphDocument>,
    edges: Vec<GraphEdge>,
    unresolved: Vec<UnresolvedMapReference>,
    outgoing: HashMap<String, Vec<usize>>,
    incoming: HashMap<String, Vec<usize>>,
    in_degree: HashMap<String, usize>,
    out_degree: HashMap<String, usize>,
    pagerank: HashMap<String, f64>,
}

impl KnowledgeGraph {
    pub fn from_connection(connection: &Connection) -> Result<Self> {
        let documents = database::load_graph_documents(connection)?;
        let nodes: BTreeMap<_, _> = documents
            .into_iter()
            .map(|document| (document.si_id.clone(), document))
            .collect();

        let mut source_paths: HashMap<String, Vec<String>> = HashMap::new();
        let mut basenames: HashMap<String, Vec<String>> = HashMap::new();
        for document in nodes.values() {
            source_paths
                .entry(normalize_path(&document.source_path))
                .or_default()
                .push(document.si_id.clone());
            if let Some(basename) = Path::new(&document.source_path)
                .file_name()
                .and_then(|value| value.to_str())
            {
                basenames
                    .entry(basename.to_ascii_lowercase())
                    .or_default()
                    .push(document.si_id.clone());
            }
        }

        let mut edge_map: BTreeMap<(String, String), GraphEdge> = BTreeMap::new();
        let mut unresolved = Vec::new();
        for document in nodes.values() {
            for reference in document_map_references(document) {
                let resolved =
                    resolve_map_target(&reference.destination, &nodes, &source_paths, &basenames);
                let target = match resolved {
                    Ok(target) => target,
                    Err(reason) => {
                        unresolved.push(UnresolvedMapReference {
                            declared_in_si_id: document.si_id.clone(),
                            direction: reference.direction,
                            kind: reference.kind,
                            label: reference.label,
                            destination: reference.destination,
                            line: reference.line,
                            reason: reason.to_owned(),
                        });
                        continue;
                    }
                };

                let (source, target) = match reference.direction {
                    TraversalDirection::Outgoing => (document.si_id.clone(), target),
                    TraversalDirection::Incoming => (target, document.si_id.clone()),
                    TraversalDirection::Both => {
                        unresolved.push(UnresolvedMapReference {
                            declared_in_si_id: document.si_id.clone(),
                            direction: reference.direction,
                            kind: reference.kind,
                            label: reference.label,
                            destination: reference.destination,
                            line: reference.line,
                            reason: "invalid_direction".to_owned(),
                        });
                        continue;
                    }
                };

                if source == target {
                    unresolved.push(UnresolvedMapReference {
                        declared_in_si_id: document.si_id.clone(),
                        direction: reference.direction,
                        kind: reference.kind,
                        label: reference.label,
                        destination: reference.destination,
                        line: reference.line,
                        reason: "self_reference".to_owned(),
                    });
                    continue;
                }

                let key = (source.clone(), target.clone());
                let edge = edge_map.entry(key).or_insert_with(|| GraphEdge {
                    edge_id: format!("{source}->{target}"),
                    source_si_id: source,
                    target_si_id: target,
                    map_kinds: Vec::new(),
                    declarations: Vec::new(),
                });
                if !edge.map_kinds.contains(&reference.kind) {
                    edge.map_kinds.push(reference.kind);
                    edge.map_kinds.sort();
                }
                edge.declarations.push(MapEvidence {
                    declared_in_si_id: document.si_id.clone(),
                    direction: reference.direction,
                    kind: reference.kind,
                    label: reference.label,
                    destination: reference.destination,
                    line: reference.line,
                });
            }
        }

        let edges: Vec<_> = edge_map.into_values().collect();
        let mut graph = Self {
            nodes,
            edges,
            unresolved,
            outgoing: HashMap::new(),
            incoming: HashMap::new(),
            in_degree: HashMap::new(),
            out_degree: HashMap::new(),
            pagerank: HashMap::new(),
        };
        graph.build_indexes();
        graph.pagerank = graph.compute_pagerank();
        Ok(graph)
    }

    pub fn document_count(&self) -> usize {
        self.nodes.len()
    }

    pub fn default_anchor(&self) -> Option<String> {
        self.nodes
            .values()
            .find(|document| !document.is_book_index)
            .or_else(|| self.nodes.values().find(|document| document.is_book_index))
            .or_else(|| self.nodes.values().next())
            .map(|document| document.si_id.clone())
    }

    pub fn resolve_anchor(&self, selector: &str) -> Result<String> {
        let selector = selector.trim();
        ensure!(!selector.is_empty(), "Graph anchor must not be empty");
        if self.nodes.contains_key(selector) {
            return Ok(selector.to_owned());
        }

        if selector.len() >= 8 {
            let matches: Vec<_> = self
                .nodes
                .keys()
                .filter(|si_id| si_id.starts_with(selector))
                .collect();
            match matches.as_slice() {
                [si_id] => return Ok((*si_id).clone()),
                [] => {}
                _ => bail!("Ambiguous SI_ID prefix; use a longer prefix or full SI_ID"),
            }
        }

        let matches: Vec<_> = self
            .nodes
            .values()
            .filter(|document| document.title.eq_ignore_ascii_case(selector))
            .map(|document| document.si_id.clone())
            .collect();
        match matches.as_slice() {
            [si_id] => Ok(si_id.clone()),
            [] => bail!("Graph anchor not found: {selector}"),
            _ => bail!("Ambiguous document title; use its full SI_ID"),
        }
    }

    pub fn local_view(
        &self,
        anchor_si_id: &str,
        depth: u8,
        direction: TraversalDirection,
        kind: MapKindFilter,
    ) -> Result<GraphView> {
        ensure!((1..=3).contains(&depth), "Depth must be 1, 2, or 3");
        ensure!(
            self.nodes.contains_key(anchor_si_id),
            "Graph anchor not found: {anchor_si_id}"
        );

        let mut levels = BTreeMap::new();
        let mut parents = HashMap::new();
        let mut queue = VecDeque::new();
        levels.insert(anchor_si_id.to_owned(), 0usize);
        queue.push_back(anchor_si_id.to_owned());

        while let Some(current) = queue.pop_front() {
            let level = levels[&current];
            if level >= usize::from(depth) {
                continue;
            }
            for neighbor in self.neighbors(&current, direction, kind) {
                if !levels.contains_key(&neighbor) {
                    levels.insert(neighbor.clone(), level + 1);
                    parents.insert(neighbor.clone(), current.clone());
                    queue.push_back(neighbor);
                }
            }
        }

        let included: BTreeSet<_> = levels.keys().cloned().collect();
        let mut nodes: Vec<_> = included
            .iter()
            .filter_map(|si_id| {
                let document = self.nodes.get(si_id)?;
                Some(GraphNode {
                    id_i: document.id_i,
                    si_id: document.si_id.clone(),
                    title: document.title.clone(),
                    abstract_text: document.abstract_text.clone(),
                    is_book_index: document.is_book_index,
                    level: levels[si_id],
                    discovery_parent: parents.get(si_id).cloned(),
                    in_degree: *self.in_degree.get(si_id).unwrap_or(&0),
                    out_degree: *self.out_degree.get(si_id).unwrap_or(&0),
                    pagerank: *self.pagerank.get(si_id).unwrap_or(&0.0),
                })
            })
            .collect();
        nodes.sort_by(|left, right| {
            left.level
                .cmp(&right.level)
                .then_with(|| left.si_id.cmp(&right.si_id))
        });

        let edges = self
            .edges
            .iter()
            .filter(|edge| {
                included.contains(&edge.source_si_id)
                    && included.contains(&edge.target_si_id)
                    && edge_matches_kind(edge, kind)
            })
            .map(|edge| filtered_edge(edge, kind))
            .collect::<Vec<_>>();

        let unresolved = self
            .unresolved
            .iter()
            .filter(|reference| {
                included.contains(&reference.declared_in_si_id)
                    && direction_matches(reference.direction, direction)
                    && kind_matches(reference.kind, kind)
            })
            .cloned()
            .collect::<Vec<_>>();

        let stats = graph_stats(&included, &edges, unresolved.len());
        Ok(GraphView {
            anchor_si_id: Some(anchor_si_id.to_owned()),
            depth,
            direction,
            kind,
            nodes,
            edges,
            unresolved,
            stats,
            truncated: false,
        })
    }

    pub fn global_view(&self, kind: MapKindFilter) -> GraphView {
        let included: BTreeSet<_> = self.nodes.keys().cloned().collect();
        let nodes = self
            .nodes
            .values()
            .map(|document| GraphNode {
                id_i: document.id_i,
                si_id: document.si_id.clone(),
                title: document.title.clone(),
                abstract_text: document.abstract_text.clone(),
                is_book_index: document.is_book_index,
                level: 0,
                discovery_parent: None,
                in_degree: *self.in_degree.get(&document.si_id).unwrap_or(&0),
                out_degree: *self.out_degree.get(&document.si_id).unwrap_or(&0),
                pagerank: *self.pagerank.get(&document.si_id).unwrap_or(&0.0),
            })
            .collect::<Vec<_>>();
        let edges = self
            .edges
            .iter()
            .filter(|edge| edge_matches_kind(edge, kind))
            .map(|edge| filtered_edge(edge, kind))
            .collect::<Vec<_>>();
        let unresolved = self
            .unresolved
            .iter()
            .filter(|reference| kind_matches(reference.kind, kind))
            .cloned()
            .collect::<Vec<_>>();
        let stats = graph_stats(&included, &edges, unresolved.len());
        GraphView {
            anchor_si_id: None,
            depth: 0,
            direction: TraversalDirection::Both,
            kind,
            nodes,
            edges,
            unresolved,
            stats,
            truncated: false,
        }
    }

    pub fn validation_report(&self) -> ValidationReport {
        let mut reciprocal_map_issues = Vec::new();
        for edge in &self.edges {
            let outgoing_kinds: BTreeSet<_> = edge
                .declarations
                .iter()
                .filter(|declaration| declaration.direction == TraversalDirection::Outgoing)
                .map(|declaration| declaration.kind)
                .collect();
            let incoming_kinds: BTreeSet<_> = edge
                .declarations
                .iter()
                .filter(|declaration| declaration.direction == TraversalDirection::Incoming)
                .map(|declaration| declaration.kind)
                .collect();

            for kind in outgoing_kinds.difference(&incoming_kinds) {
                reciprocal_map_issues.push(ReciprocalMapIssue {
                    source_si_id: edge.source_si_id.clone(),
                    target_si_id: edge.target_si_id.clone(),
                    kind: *kind,
                    missing_declaration: "incoming".to_owned(),
                });
            }
            for kind in incoming_kinds.difference(&outgoing_kinds) {
                reciprocal_map_issues.push(ReciprocalMapIssue {
                    source_si_id: edge.source_si_id.clone(),
                    target_si_id: edge.target_si_id.clone(),
                    kind: *kind,
                    missing_declaration: "outgoing".to_owned(),
                });
            }
        }

        let declaration_count = self
            .edges
            .iter()
            .map(|edge| edge.declarations.len())
            .sum::<usize>()
            + self.unresolved.len();
        let status = if self.unresolved.is_empty() && reciprocal_map_issues.is_empty() {
            "ok"
        } else {
            "review"
        };
        ValidationReport {
            status: status.to_owned(),
            document_count: self.nodes.len(),
            declaration_count,
            resolved_edge_count: self.edges.len(),
            unresolved: self.unresolved.clone(),
            reciprocal_map_issues,
        }
    }

    fn build_indexes(&mut self) {
        for (index, edge) in self.edges.iter().enumerate() {
            self.outgoing
                .entry(edge.source_si_id.clone())
                .or_default()
                .push(index);
            self.incoming
                .entry(edge.target_si_id.clone())
                .or_default()
                .push(index);
            *self
                .out_degree
                .entry(edge.source_si_id.clone())
                .or_default() += 1;
            *self.in_degree.entry(edge.target_si_id.clone()).or_default() += 1;
        }
    }

    fn neighbors(
        &self,
        si_id: &str,
        direction: TraversalDirection,
        kind: MapKindFilter,
    ) -> Vec<String> {
        let mut neighbors = Vec::new();
        if matches!(
            direction,
            TraversalDirection::Outgoing | TraversalDirection::Both
        ) {
            for edge_index in self.outgoing.get(si_id).into_iter().flatten() {
                let edge = &self.edges[*edge_index];
                if edge_matches_kind(edge, kind) {
                    neighbors.push(edge.target_si_id.clone());
                }
            }
        }
        if matches!(
            direction,
            TraversalDirection::Incoming | TraversalDirection::Both
        ) {
            for edge_index in self.incoming.get(si_id).into_iter().flatten() {
                let edge = &self.edges[*edge_index];
                if edge_matches_kind(edge, kind) {
                    neighbors.push(edge.source_si_id.clone());
                }
            }
        }
        neighbors.sort();
        neighbors.dedup();
        neighbors
    }

    fn compute_pagerank(&self) -> HashMap<String, f64> {
        let node_ids: Vec<_> = self.nodes.keys().cloned().collect();
        let count = node_ids.len();
        if count == 0 {
            return HashMap::new();
        }

        let damping = 0.85_f64;
        let mut adjacency: HashMap<String, BTreeSet<String>> = node_ids
            .iter()
            .map(|node| (node.clone(), BTreeSet::new()))
            .collect();
        for edge in &self.edges {
            adjacency
                .entry(edge.source_si_id.clone())
                .or_default()
                .insert(edge.target_si_id.clone());
            adjacency
                .entry(edge.target_si_id.clone())
                .or_default()
                .insert(edge.source_si_id.clone());
        }

        let mut scores: HashMap<_, _> = node_ids
            .iter()
            .map(|node| (node.clone(), 1.0 / count as f64))
            .collect();
        for _ in 0..50 {
            let dangling_mass: f64 = node_ids
                .iter()
                .filter(|node| adjacency.get(*node).is_none_or(BTreeSet::is_empty))
                .map(|node| scores[node])
                .sum();
            let base = (1.0 - damping) / count as f64 + damping * dangling_mass / count as f64;
            let mut next: HashMap<_, _> =
                node_ids.iter().map(|node| (node.clone(), base)).collect();

            for node in &node_ids {
                let Some(neighbors) = adjacency.get(node) else {
                    continue;
                };
                if neighbors.is_empty() {
                    continue;
                }
                let contribution = damping * scores[node] / neighbors.len() as f64;
                for neighbor in neighbors {
                    *next.entry(neighbor.clone()).or_default() += contribution;
                }
            }

            let difference = node_ids
                .iter()
                .map(|node| (next[node] - scores[node]).abs())
                .sum::<f64>();
            scores = next;
            if difference < 1e-6 {
                break;
            }
        }
        scores
    }
}

pub fn parse_map_field(
    field: &str,
    direction: TraversalDirection,
) -> Vec<(MapKindFilter, String, String, usize)> {
    let heading = match direction {
        TraversalDirection::Outgoing => "## 1.4. Outgoing Local Map",
        TraversalDirection::Incoming => "## 1.5. Incoming Local Map",
        TraversalDirection::Both => return Vec::new(),
    };
    let markdown = format!("{heading}\n{field}");
    let parsed = parse_markdown("sqlite-si-entry.md".to_owned(), &markdown);
    parsed
        .maps
        .into_iter()
        .map(|reference| {
            let kind = match reference.kind {
                ParsedMapKind::Source => MapKindFilter::Source,
                ParsedMapKind::Content => MapKindFilter::Content,
                ParsedMapKind::Unspecified => MapKindFilter::Unspecified,
            };
            (
                kind,
                reference.label,
                reference.href,
                reference.line.saturating_sub(1),
            )
        })
        .filter(|(_, _, _, line)| *line > 0)
        .collect()
}

pub fn map_kind_for_direction(field: &str, direction: TraversalDirection) -> Vec<MapReferenceView> {
    let heading = match direction {
        TraversalDirection::Outgoing => "## 1.4. Outgoing Local Map",
        TraversalDirection::Incoming => "## 1.5. Incoming Local Map",
        TraversalDirection::Both => return Vec::new(),
    };
    let markdown = format!("{heading}\n{field}");
    parse_markdown("sqlite-si-entry.md".to_owned(), &markdown)
        .maps
        .into_iter()
        .map(|reference| MapReferenceView {
            direction: match reference.direction {
                ParsedDirection::Outgoing => TraversalDirection::Outgoing,
                ParsedDirection::Incoming => TraversalDirection::Incoming,
            },
            kind: match reference.kind {
                ParsedMapKind::Source => MapKindFilter::Source,
                ParsedMapKind::Content => MapKindFilter::Content,
                ParsedMapKind::Unspecified => MapKindFilter::Unspecified,
            },
            label: reference.label,
            destination: reference.href,
            line: reference.line.saturating_sub(1),
        })
        .filter(|reference| reference.line > 0)
        .collect()
}

#[derive(Debug, Clone)]
pub struct MapReferenceView {
    pub direction: TraversalDirection,
    pub kind: MapKindFilter,
    pub label: String,
    pub destination: String,
    pub line: usize,
}

fn document_map_references(document: &GraphDocument) -> Vec<MapReferenceView> {
    let mut references =
        map_kind_for_direction(&document.outgoing_map, TraversalDirection::Outgoing);
    references.extend(map_kind_for_direction(
        &document.incoming_map,
        TraversalDirection::Incoming,
    ));
    references
}

fn resolve_map_target(
    destination: &str,
    nodes: &BTreeMap<String, GraphDocument>,
    source_paths: &HashMap<String, Vec<String>>,
    basenames: &HashMap<String, Vec<String>>,
) -> std::result::Result<String, &'static str> {
    let path_part = destination.split('#').next().unwrap_or(destination);
    if path_part.is_empty() {
        return Err("anchor_only");
    }
    if path_part.contains('?') {
        return Err("query_destination_unsupported");
    }
    if path_part.starts_with("//") || has_uri_scheme(path_part) {
        return Err("external_destination");
    }
    let decoded = percent_decode_str(path_part)
        .decode_utf8()
        .map_err(|_| "invalid_percent_encoding")?;
    let normalized = decoded.replace('\\', "/");
    if normalized.starts_with('/') || Path::new(&normalized).is_absolute() {
        return Err("absolute_destination_unsupported");
    }

    let filename = normalized.rsplit('/').next().unwrap_or(&normalized);
    let candidate = filename
        .strip_suffix(".md")
        .or_else(|| filename.strip_suffix(".MD"))
        .unwrap_or(filename);
    if nodes.contains_key(candidate) {
        return Ok(candidate.to_owned());
    }

    let case_matches: Vec<_> = nodes
        .keys()
        .filter(|si_id| si_id.eq_ignore_ascii_case(candidate))
        .collect();
    match case_matches.as_slice() {
        [si_id] => return Ok((*si_id).clone()),
        [] => {}
        _ => return Err("ambiguous_si_id"),
    }

    let normalized_path = normalize_path(&normalized);
    if let Some(matches) = source_paths.get(&normalized_path) {
        match matches.as_slice() {
            [si_id] => return Ok(si_id.clone()),
            [] => {}
            _ => return Err("ambiguous_source_path"),
        }
    }
    if let Some(matches) = basenames.get(&filename.to_ascii_lowercase()) {
        match matches.as_slice() {
            [si_id] => return Ok(si_id.clone()),
            [] => {}
            _ => return Err("ambiguous_filename"),
        }
    }
    Err("target_not_in_this_corpus")
}

fn has_uri_scheme(value: &str) -> bool {
    let Some((scheme, _)) = value.split_once(':') else {
        return false;
    };
    !scheme.is_empty()
        && scheme.chars().all(|character| {
            character.is_ascii_alphanumeric() || matches!(character, '+' | '-' | '.')
        })
        && scheme
            .chars()
            .next()
            .is_some_and(|character| character.is_ascii_alphabetic())
}

fn normalize_path(path: &str) -> String {
    path.replace('\\', "/").trim_start_matches("./").to_owned()
}

fn edge_matches_kind(edge: &GraphEdge, kind: MapKindFilter) -> bool {
    kind == MapKindFilter::All || edge.map_kinds.contains(&kind)
}

fn kind_matches(candidate: MapKindFilter, filter: MapKindFilter) -> bool {
    filter == MapKindFilter::All || candidate == filter
}

fn direction_matches(candidate: TraversalDirection, filter: TraversalDirection) -> bool {
    filter == TraversalDirection::Both || candidate == filter
}

fn filtered_edge(edge: &GraphEdge, kind: MapKindFilter) -> GraphEdge {
    if kind == MapKindFilter::All {
        return edge.clone();
    }
    let declarations: Vec<_> = edge
        .declarations
        .iter()
        .filter(|declaration| declaration.kind == kind)
        .cloned()
        .collect();
    let map_kinds = declarations
        .iter()
        .map(|declaration| declaration.kind)
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    GraphEdge {
        edge_id: edge.edge_id.clone(),
        source_si_id: edge.source_si_id.clone(),
        target_si_id: edge.target_si_id.clone(),
        map_kinds,
        declarations,
    }
}

fn graph_stats(
    included: &BTreeSet<String>,
    edges: &[GraphEdge],
    unresolved_reference_count: usize,
) -> GraphStats {
    let mut adjacency: HashMap<String, BTreeSet<String>> = included
        .iter()
        .map(|si_id| (si_id.clone(), BTreeSet::new()))
        .collect();
    for edge in edges {
        adjacency
            .entry(edge.source_si_id.clone())
            .or_default()
            .insert(edge.target_si_id.clone());
        adjacency
            .entry(edge.target_si_id.clone())
            .or_default()
            .insert(edge.source_si_id.clone());
    }

    let mut seen = BTreeSet::new();
    let mut weak_component_count = 0usize;
    for start in included {
        if seen.contains(start) {
            continue;
        }
        weak_component_count += 1;
        let mut queue = VecDeque::from([start.clone()]);
        seen.insert(start.clone());
        while let Some(current) = queue.pop_front() {
            for neighbor in adjacency.get(&current).into_iter().flatten() {
                if seen.insert(neighbor.clone()) {
                    queue.push_back(neighbor.clone());
                }
            }
        }
    }

    let node_count = included.len();
    let edge_count = edges.len();
    let undirected_density = if node_count > 1 {
        (2.0 * edge_count as f64) / (node_count * (node_count - 1)) as f64
    } else {
        0.0
    };
    GraphStats {
        node_count,
        edge_count,
        unresolved_reference_count,
        weak_component_count,
        undirected_density,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rusqlite::params;

    const A: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa-ISBN123-a";
    const B: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb-ISBN123-b";
    const C: &str = "cccccccccccccccccccccccccccccccc-ISBN123-c";

    fn database() -> Result<Connection> {
        let connection = Connection::open_in_memory()?;
        connection.execute_batch(iws_si::storage::SCHEMA)?;
        Ok(connection)
    }

    fn insert_document(
        connection: &Connection,
        si_id: &str,
        title: &str,
        outgoing: &str,
        incoming: &str,
        is_book_index: bool,
    ) -> Result<()> {
        connection.execute(
            "INSERT INTO documents
                (SI_ID, SI_Section_1_1, SI_Section_1_3, SI_Section_1_4,
                 SI_Section_1_5, source_path, source_sha256, original_markdown,
                 is_book_index)
             VALUES (?1, ?2, '', ?3, ?4, ?5, '', '', ?6)",
            params![
                si_id,
                title,
                outgoing,
                incoming,
                format!("{si_id}.md"),
                is_book_index
            ],
        )?;
        Ok(())
    }

    #[test]
    fn outgoing_and_incoming_maps_coalesce_with_directional_evidence() -> Result<()> {
        let connection = database()?;
        insert_document(
            &connection,
            A,
            "Alpha",
            &format!("### 1.4.1. Source Map\n- [Beta]({B}.md)"),
            "",
            true,
        )?;
        insert_document(
            &connection,
            B,
            "Beta",
            "",
            &format!("### 1.5.1. Source Map\n- [Alpha]({A}.md)"),
            false,
        )?;

        let graph = KnowledgeGraph::from_connection(&connection)?;
        assert_eq!(graph.edges.len(), 1);
        assert_eq!(graph.edges[0].source_si_id, A);
        assert_eq!(graph.edges[0].target_si_id, B);
        assert_eq!(graph.edges[0].declarations.len(), 2);
        assert_eq!(graph.edges[0].map_kinds, vec![MapKindFilter::Source]);

        let anchor = graph.resolve_anchor("Alpha")?;
        let view = graph.local_view(&anchor, 1, TraversalDirection::Both, MapKindFilter::All)?;
        assert_eq!(view.nodes.len(), 2);
        assert_eq!(view.edges.len(), 1);
        assert_eq!(view.stats.weak_component_count, 1);
        Ok(())
    }

    #[test]
    fn traversal_honors_depth_direction_and_map_kind() -> Result<()> {
        let connection = database()?;
        insert_document(
            &connection,
            A,
            "Alpha",
            &format!("### 1.4.2. Content Map\n- [Beta]({B}.md)"),
            "",
            false,
        )?;
        insert_document(
            &connection,
            B,
            "Beta",
            &format!("### 1.4.2. Content Map\n- [Gamma]({C}.md)"),
            "",
            false,
        )?;
        insert_document(&connection, C, "Gamma", "", "", false)?;

        let graph = KnowledgeGraph::from_connection(&connection)?;
        let one_hop =
            graph.local_view(A, 1, TraversalDirection::Outgoing, MapKindFilter::Content)?;
        assert_eq!(one_hop.nodes.len(), 2);
        assert_eq!(one_hop.nodes[1].si_id, B);

        let two_hop =
            graph.local_view(A, 2, TraversalDirection::Outgoing, MapKindFilter::Content)?;
        assert_eq!(two_hop.nodes.len(), 3);
        assert!(two_hop.nodes.iter().any(|node| node.si_id == C));

        let incoming =
            graph.local_view(C, 1, TraversalDirection::Incoming, MapKindFilter::Content)?;
        assert_eq!(incoming.nodes.len(), 2);
        assert!(incoming.nodes.iter().any(|node| node.si_id == B));
        Ok(())
    }

    #[test]
    fn local_view_keeps_selected_kind_shortcuts_between_discovered_nodes() -> Result<()> {
        let connection = database()?;
        insert_document(
            &connection,
            A,
            "Alpha",
            &format!("### 1.4.2. Content Map\n- [Beta]({B}.md)\n- [Gamma]({C}.md)"),
            "",
            false,
        )?;
        insert_document(
            &connection,
            B,
            "Beta",
            &format!("### 1.4.2. Content Map\n- [Gamma]({C}.md)"),
            "",
            false,
        )?;
        insert_document(&connection, C, "Gamma", "", "", false)?;

        let graph = KnowledgeGraph::from_connection(&connection)?;
        let view = graph.local_view(A, 1, TraversalDirection::Outgoing, MapKindFilter::Content)?;

        assert_eq!(view.nodes.len(), 3);
        assert_eq!(view.edges.len(), 3);
        assert!(view.edges.iter().any(|edge| {
            edge.source_si_id == B
                && edge.target_si_id == C
                && edge.map_kinds == vec![MapKindFilter::Content]
        }));
        Ok(())
    }

    #[test]
    fn external_references_are_reported_without_creating_phantom_nodes() -> Result<()> {
        let connection = database()?;
        insert_document(
            &connection,
            A,
            "Alpha",
            "### 1.4.2. Content Map\n- [External](https://example.org/source)",
            "",
            false,
        )?;

        let graph = KnowledgeGraph::from_connection(&connection)?;
        let view = graph.local_view(A, 1, TraversalDirection::Both, MapKindFilter::All)?;
        assert_eq!(view.nodes.len(), 1);
        assert_eq!(view.unresolved.len(), 1);
        assert_eq!(view.unresolved[0].reason, "external_destination");
        Ok(())
    }

    #[test]
    fn search_index_remains_the_si_documents_fts_table() -> Result<()> {
        let connection = database()?;
        insert_document(&connection, A, "Alpha growth", "", "", false)?;

        let hits = database::search_documents(&connection, "growth", 10)?;
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].si_id, A);
        Ok(())
    }
}
