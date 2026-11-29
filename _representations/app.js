"use strict";

const svgNamespace = "http://www.w3.org/2000/svg";
const mapKinds = new Set(["source", "content", "unspecified"]);
const state = {
  overview: null,
  graph: null,
  globalGraph: null,
  selected: null,
  anchor: null,
  scope: "local",
  depth: 1,
  direction: "both",
  kind: "all",
  visualization: "svg",
  nodes: [],
  edges: [],
  nodeById: new Map(),
  nodeElements: new Map(),
  edgeElements: [],
  world: { width: 1200, height: 800 },
  viewport: { width: 0, height: 0 },
  transform: { scale: 1, x: 0, y: 0 },
  pinnedId: null,
  activeEdgeId: null,
  drag: null,
  suppressClickUntil: 0,
  simulationFrame: 0,
  simulationGeneration: 0,
  simulationTick: 0,
  simulationTicks: 0,
  simulationAlpha: 0,
  lastSimulationFrame: 0,
  autoFitAfterSimulation: false,
  graphRequest: 0,
  selectionRequest: 0,
};

const $ = (selector) => document.querySelector(selector);

function makeElement(tag, className, text) {
  const element = document.createElement(tag);
  if (className) element.className = className;
  if (text !== undefined) element.textContent = text;
  return element;
}

function makeSvgElement(tag, attributes = {}) {
  const element = document.createElementNS(svgNamespace, tag);
  for (const [name, value] of Object.entries(attributes)) {
    element.setAttribute(name, String(value));
  }
  return element;
}

function showNotice(message) {
  const notice = $("#notice");
  notice.textContent = message;
  notice.hidden = false;
  window.clearTimeout(showNotice.timeout);
  showNotice.timeout = window.setTimeout(() => {
    notice.hidden = true;
  }, 6500);
}

async function requestJson(path) {
  const response = await fetch(path, {
    headers: { Accept: "application/json" },
  });
  let payload;
  try {
    payload = await response.json();
  } catch {
    throw new Error(`The IWS service returned HTTP ${response.status}.`);
  }
  if (!response.ok) {
    throw new Error(payload.error || `The IWS service returned HTTP ${response.status}.`);
  }
  return payload;
}

function kindLabel(kind) {
  if (kind === "source") return "Source Map";
  if (kind === "content") return "Content Map";
  if (kind === "unspecified") return "Unspecified";
  return "All map kinds";
}

function directionLabel(direction) {
  if (direction === "outgoing") return "outgoing";
  if (direction === "incoming") return "incoming";
  return "incoming + outgoing";
}

function setScopeControls(scope) {
  for (const [id, value] of [["scope-global", "global"], ["scope-local", "local"]]) {
    const button = $(`#${id}`);
    const active = scope === value;
    button.classList.toggle("active", active);
    button.setAttribute("aria-pressed", String(active));
  }
  $("#depth").disabled = scope === "global";
  $("#direction").disabled = scope === "global";
}

function setVisualizationControls(mode) {
  for (const [id, value] of [
    ["viz-svg", "svg"],
    ["viz-interactive", "interactive"],
    ["viz-mermaid", "mermaid"],
  ]) {
    const button = $(`#${id}`);
    const active = mode === value;
    button.classList.toggle("active", active);
    button.setAttribute("aria-pressed", String(active));
  }
  $("#graph-stage").hidden = mode === "mermaid";
  $("#mermaid-panel").hidden = mode !== "mermaid";
  $("#btn-download-mermaid").hidden = mode !== "mermaid";
}

function computeStats(nodes, edges, unresolvedCount) {
  const adjacency = new Map(nodes.map((node) => [node.si_id, new Set()]));
  for (const edge of edges) {
    adjacency.get(edge.source_si_id)?.add(edge.target_si_id);
    adjacency.get(edge.target_si_id)?.add(edge.source_si_id);
  }

  const visited = new Set();
  let components = 0;
  for (const start of adjacency.keys()) {
    if (visited.has(start)) continue;
    components += 1;
    const queue = [start];
    visited.add(start);
    while (queue.length) {
      const current = queue.pop();
      for (const neighbor of adjacency.get(current) || []) {
        if (!visited.has(neighbor)) {
          visited.add(neighbor);
          queue.push(neighbor);
        }
      }
    }
  }

  const count = nodes.length;
  return {
    node_count: count,
    edge_count: edges.length,
    unresolved_reference_count: unresolvedCount,
    weak_component_count: components,
    undirected_density: count > 1 ? (2 * edges.length) / (count * (count - 1)) : 0,
  };
}

function filterGraphByKind(graph, kind) {
  if (!graph) return null;
  if (kind === "all") return graph;
  const edges = graph.edges.filter((edge) => edge.map_kinds.includes(kind));
  const unresolved = graph.unresolved.filter((entry) => entry.kind === kind);
  return {
    ...graph,
    kind,
    edges,
    unresolved,
    stats: computeStats(graph.nodes, edges, unresolved.length),
  };
}

async function loadOverview() {
  try {
    state.overview = await requestJson("/api/overview");
    $("#connection-status").textContent = "SQLite corpus connected";
    $("#connection-status").classList.add("connected");
    $("#corpus-count").textContent =
      `${state.overview.document_count.toLocaleString()} SI documents`;
    $("#graph-title").textContent = "Local SI graph";
    $("#graph-summary").textContent =
      `${state.overview.protocol} · ${state.overview.search_index_count.toLocaleString()} indexed records`;

    if (state.overview.default_anchor) {
      $("#anchor-id").value = state.overview.default_anchor;
    }
    await loadGraph({
      scope: "local",
      anchor: state.overview.default_anchor,
      force: true,
      reseed: true,
    });
  } catch (error) {
    $("#connection-status").textContent = "SQLite corpus unavailable";
    showNotice(error.message);
    $("#simulation-status").textContent = "Corpus unavailable";
    $("#graph-summary").textContent = "Could not read the SI corpus.";
  }
}

async function loadGraph(options = {}) {
  const scope = options.scope || state.scope;
  const requestId = ++state.graphRequest;
  const previousScope = state.scope;
  $("#simulation-status").textContent = "Loading graph data…";
  $("#graph-summary").textContent = "Reading current SI local-map declarations…";

  try {
    let view;
    if (scope === "global") {
      if (options.force || !state.globalGraph) {
        const params = new URLSearchParams({ scope: "global", kind: "all" });
        state.globalGraph = await requestJson(`/api/graph?${params.toString()}`);
      }
      view = filterGraphByKind(state.globalGraph, state.kind);
    } else {
      const anchor =
        options.anchor ||
        $("#anchor-id").value.trim() ||
        state.anchor ||
        state.overview?.default_anchor ||
        "";
      if (!anchor) {
        showNotice("Enter an SI_ID or exact SI title to build a local graph.");
        $("#simulation-status").textContent = "Choose a local-map anchor";
        return false;
      }
      const params = new URLSearchParams({
        scope: "local",
        anchor,
        depth: String(state.depth),
        direction: state.direction,
        kind: state.kind,
      });
      view = await requestJson(`/api/graph?${params.toString()}`);
      if (requestId === state.graphRequest) {
        state.anchor = view.anchor_si_id;
        $("#anchor-id").value = view.anchor_si_id || anchor;
      }
    }

    if (requestId !== state.graphRequest) return false;

    const anchorChanged = state.graph?.anchor_si_id !== view.anchor_si_id;
    const reseed =
      options.reseed !== undefined
        ? options.reseed
        : !state.graph || previousScope !== scope || (scope === "local" && anchorChanged);
    const focusId =
      options.focusId ??
      (scope === "local" && state.pinnedId === view.anchor_si_id ? state.pinnedId : null);
    state.scope = scope;
    setScopeControls(scope);
    renderGraph(view, {
      reseed,
      focusId,
      autoFit: options.autoFit !== false,
    });
    renderNodeList();
    renderEdgeEvidence();
    renderUnresolved();
    return true;
  } catch (error) {
    if (requestId === state.graphRequest) {
      state.scope = previousScope;
      setScopeControls(previousScope);
      $("#simulation-status").textContent = "Graph request failed";
      showNotice(error.message);
    }
    return false;
  }
}

function nodeWorldSize(count) {
  const width = Math.max(1100, Math.sqrt(Math.max(1, count)) * 72);
  const ratio = state.viewport.height / Math.max(1, state.viewport.width);
  return {
    width,
    height: Math.max(760, width * Math.max(0.48, Math.min(1.2, ratio || 0.7))),
  };
}

function hashString(value) {
  let hash = 2166136261;
  for (let index = 0; index < value.length; index += 1) {
    hash ^= value.charCodeAt(index);
    hash = Math.imul(hash, 16777619);
  }
  return hash >>> 0;
}

function seedPositions(nodes, anchorId) {
  const width = state.world.width;
  const height = state.world.height;
  const centerX = width / 2;
  const centerY = height / 2;
  const local = state.scope === "local";

  if (local) {
    const levels = new Map();
    for (const node of nodes) {
      if (node.si_id === anchorId) continue;
      const level = Math.max(1, node.level || 1);
      if (!levels.has(level)) levels.set(level, []);
      levels.get(level).push(node);
    }
    for (const [level, group] of levels) {
      const maxRadius = Math.min(width, height) * 0.43;
      const radius = Math.min(maxRadius, level * Math.max(80, Math.sqrt(nodes.length) * 9));
      group.forEach((node, index) => {
        const angle =
          (index / Math.max(1, group.length)) * Math.PI * 2 -
          Math.PI / 2 +
          ((hashString(node.si_id) % 1000) / 1000 - 0.5) * 0.12;
        node.x = centerX + Math.cos(angle) * radius;
        node.y = centerY + Math.sin(angle) * radius;
      });
    }
  } else {
    const radius = Math.min(width, height) * 0.43;
    const goldenAngle = Math.PI * (3 - Math.sqrt(5));
    nodes.forEach((node, index) => {
      const angle = index * goldenAngle + (hashString(node.si_id) % 1000) / 1000;
      const distance = radius * Math.sqrt((index + 0.5) / Math.max(1, nodes.length));
      node.x = centerX + Math.cos(angle) * distance;
      node.y = centerY + Math.sin(angle) * distance;
    });
  }

  const anchor = nodes.find((node) => node.si_id === anchorId);
  if (anchor) {
    anchor.x = centerX;
    anchor.y = centerY;
  }
  for (const node of nodes) {
    if (!Number.isFinite(node.x) || !Number.isFinite(node.y)) {
      const angle = (hashString(node.si_id) % 6283) / 1000;
      node.x = centerX + Math.cos(angle) * 12;
      node.y = centerY + Math.sin(angle) * 12;
    }
    node.vx = 0;
    node.vy = 0;
  }
}

function renderGraph(view, options = {}) {
  stopSimulation(false);
  const oldWorld = { ...state.world };
  const oldPositions = new Map(
    state.nodes.map((node) => [node.si_id, { x: node.x, y: node.y, vx: node.vx, vy: node.vy }]),
  );
  state.graph = view;
  state.edges = view.edges || [];
  state.world = nodeWorldSize(view.nodes.length);
  state.nodes = view.nodes.map((node) => {
    const prior = !options.reseed ? oldPositions.get(node.si_id) : null;
    if (!prior) return { ...node, x: Number.NaN, y: Number.NaN, vx: 0, vy: 0 };
    return {
      ...node,
      x: (prior.x / oldWorld.width) * state.world.width,
      y: (prior.y / oldWorld.height) * state.world.height,
      vx: prior.vx || 0,
      vy: prior.vy || 0,
    };
  });
  state.nodeById = new Map(state.nodes.map((node) => [node.si_id, node]));
  state.pinnedId = options.focusId && state.nodeById.has(options.focusId) ? options.focusId : null;
  state.activeEdgeId = null;
  seedMissingPositions(options.reseed, view.anchor_si_id);
  if (state.pinnedId) {
    const pinned = state.nodeById.get(state.pinnedId);
    pinned.x = state.world.width / 2;
    pinned.y = state.world.height / 2;
    pinned.vx = 0;
    pinned.vy = 0;
  }

  $("#graph-empty").hidden = state.nodes.length > 0;
  $("#graph-svg").setAttribute("viewBox", `0 0 ${state.viewport.width} ${state.viewport.height}`);
  $("#graph-svg").setAttribute("preserveAspectRatio", "xMidYMid meet");
  buildGraphElements();
  updateGraphSummary();
  updateNodeSelection();
  fitGraph();
  updateGraphVisuals();

  if (state.visualization === "mermaid") {
    renderMermaid();
    $("#simulation-status").textContent = "Mermaid source ready";
  } else {
    startSimulation(1, options.autoFit !== false);
  }
}

function seedMissingPositions(reseed, anchorId) {
  if (reseed) {
    seedPositions(state.nodes, anchorId);
    return;
  }
  const needsSeed = state.nodes.some((node) => !Number.isFinite(node.x) || !Number.isFinite(node.y));
  if (needsSeed) {
    const positioned = state.nodes.filter((node) => Number.isFinite(node.x));
    const missing = state.nodes.filter((node) => !Number.isFinite(node.x));
    seedPositions(missing, anchorId);
    if (positioned.length && state.scope === "local") {
      const anchor = state.nodeById.get(anchorId);
      const center = anchor || positioned[0];
      missing.forEach((node, index) => {
        const angle = (index / Math.max(1, missing.length)) * Math.PI * 2;
        const radius = 70 + (node.level || 1) * 32;
        node.x = center.x + Math.cos(angle) * radius;
        node.y = center.y + Math.sin(angle) * radius;
      });
    }
  }
}

function buildGraphElements() {
  const edgeLayer = $("#edge-layer");
  const nodeLayer = $("#node-layer");
  edgeLayer.replaceChildren();
  nodeLayer.replaceChildren();
  state.nodeElements = new Map();
  state.edgeElements = [];

  const directedPairs = new Set(
    state.edges.map((edge) => `${edge.source_si_id}\u0000${edge.target_si_id}`),
  );
  state.edges.forEach((edge, index) => {
    const path = makeSvgElement("path", {
      class: "graph-edge",
      "data-edge-index": index,
      fill: "none",
      "marker-end": "url(#arrowhead)",
      "vector-effect": "non-scaling-stroke",
      tabindex: "-1",
      "aria-label": `${edge.source_si_id} to ${edge.target_si_id}; ${(edge.map_kinds || []).map(kindLabel).join(", ")}`,
    });
    for (const kind of edge.map_kinds || []) {
      if (mapKinds.has(kind)) path.classList.add(`kind-${kind}`);
    }
    if ((edge.map_kinds || []).length > 1) path.classList.add("multi-kind");
    path.dataset.reverse =
      directedPairs.has(`${edge.target_si_id}\u0000${edge.source_si_id}`) ? "true" : "false";
    edgeLayer.append(path);
    state.edgeElements.push(path);
  });

  const createAllLabels = state.nodes.length <= 1200;
  state.nodes.forEach((node, index) => {
    const group = makeSvgElement("g", {
      class: "graph-node",
      "data-node-id": node.si_id,
      tabindex: index === 0 ? "0" : "-1",
      role: "button",
      "aria-pressed": String(node.si_id === state.selected),
      "aria-label": `${node.title || "(Untitled SI document)"}, SI_ID ${node.si_id}, id_i ${node.id_i}`,
    });
    if (node.is_book_index) group.classList.add("index-node");
    const circle = makeSvgElement("circle", {
      class: "node-dot",
      r: node.is_book_index ? 8 : 5,
    });
    group.append(circle);
    if (createAllLabels || node.si_id === state.graph?.anchor_si_id) {
      appendNodeLabel(group, node);
    }
    nodeLayer.append(group);
    state.nodeElements.set(node.si_id, group);
  });
}

function appendNodeLabel(group, node) {
  if (group.querySelector(".graph-node-label")) return;
  const label = makeSvgElement("text", {
    class: "graph-node-label",
    y: -11,
    "text-anchor": "middle",
    "aria-hidden": "true",
  });
  label.textContent = truncate(node.title || node.si_id, 28);
  group.append(label);
}

function truncate(value, limit) {
  const text = String(value || "").replace(/\s+/g, " ").trim();
  return text.length > limit ? `${text.slice(0, limit - 1)}…` : text;
}

function updateGraphSummary() {
  const view = state.graph;
  if (!view) return;
  const stats = view.stats || {};
  const unresolved = stats.unresolved_reference_count || 0;
  if (state.scope === "global") {
    $("#graph-title").textContent = "Global SI graph";
    $("#graph-summary").textContent =
      `${stats.node_count ?? state.nodes.length} documents · ${stats.edge_count ?? state.edges.length} directed edges · ${unresolved} unresolved · ${stats.weak_component_count ?? 0} components · ${kindLabel(state.kind)}`;
  } else {
    const anchor = state.nodeById.get(view.anchor_si_id);
    const anchorName = anchor ? anchor.title : view.anchor_si_id;
    $("#graph-title").textContent = `Local graph · ${truncate(anchorName || "", 44)}`;
    $("#graph-summary").textContent =
      `${view.depth}-hop neighborhood · ${directionLabel(state.direction)} discovery · ${stats.node_count ?? state.nodes.length} documents · ${stats.edge_count ?? state.edges.length} directed edges · ${unresolved} unresolved · ${kindLabel(state.kind)}`;
  }
}

function renderNodeList() {
  const list = $("#node-list");
  const count = $("#node-count");
  list.replaceChildren();
  const nodes = (state.scope === "local" ? state.graph?.nodes : state.globalGraph?.nodes) || [];
  const query = $("#node-filter").value.trim().toLocaleLowerCase();
  const matching = query
    ? nodes.filter((node) =>
        `${node.title} ${node.si_id} ${node.id_i}`.toLocaleLowerCase().includes(query),
      )
    : nodes;
  const shown = matching.slice(0, 100);
  count.textContent = query
    ? `Showing ${shown.length} of ${matching.length.toLocaleString()} matches`
    : `Showing first ${shown.length} of ${nodes.length.toLocaleString()} · filter to locate`;

  if (!shown.length) {
    list.append(makeElement("p", "hint", query ? "No node matches this filter." : "No SI documents."));
    return;
  }
  for (const node of shown) {
    const button = makeElement("button", "node-list-item");
    button.type = "button";
    button.setAttribute("role", "option");
    button.setAttribute("aria-selected", String(node.si_id === state.selected));
    button.classList.toggle("selected", node.si_id === state.selected);
    const title = makeElement("strong", "", node.title || "(Untitled SI document)");
    const id = makeElement("span", "", `id_i ${node.id_i} · ${node.si_id}`);
    button.append(title, id);
    button.addEventListener("click", () => selectNode(node.si_id));
    list.append(button);
  }
}

function documentNode(siId) {
  return state.globalGraph?.nodes.find((node) => node.si_id === siId) ||
    state.graph?.nodes.find((node) => node.si_id === siId) ||
    null;
}

function selectNode(siId) {
  if (!siId) return;
  state.selected = siId;
  state.activeEdgeId = null;
  state.selectionRequest += 1;
  const requestId = state.selectionRequest;
  updateNodeSelection();
  renderNodeList();
  renderEdgeEvidence();

  const node = documentNode(siId);
  if (node) renderDocumentSummary(node);
  else {
    const detail = $("#document-detail");
    detail.replaceChildren(makeElement("p", "hint", "Loading SI document…"));
  }

  requestJson(`/api/document/${encodeURIComponent(siId)}`)
    .then((record) => {
      if (requestId === state.selectionRequest && state.selected === siId) {
        renderDocument(record, node);
      }
    })
    .catch((error) => {
      if (requestId === state.selectionRequest) showNotice(error.message);
    });
}

function renderDocumentSummary(node) {
  const detail = $("#document-detail");
  detail.replaceChildren();
  detail.append(makeElement("h3", "detail-title", node.title || "(Untitled SI document)"));
  detail.append(makeElement("div", "si-id", node.si_id));
  const meta = makeElement("div", "record-meta");
  meta.append(makeElement("span", "meta-chip", `id_i: ${node.id_i}`));
  meta.append(makeElement("span", "meta-chip", `${node.in_degree || 0} incoming · ${node.out_degree || 0} outgoing`));
  detail.append(meta);
  detail.append(
    makeElement(
      "p",
      "detail-abstract",
      node.abstract_text || "No abstract is stored in SI_Section_1_3.",
    ),
  );
  detail.append(makeElement("p", "hint", "Loading the complete SI section record…"));
  appendCenterButton(detail, node.si_id);
}

function renderDocument(record, graphNode) {
  const detail = $("#document-detail");
  detail.replaceChildren();
  detail.append(
    makeElement(
      "h3",
      "detail-title",
      record.sections?.SI_Section_1_1 || graphNode?.title || "(Untitled SI document)",
    ),
  );
  detail.append(makeElement("div", "si-id", record.si_id));
  const meta = makeElement("div", "record-meta");
  meta.append(makeElement("span", "meta-chip", `id_i: ${record.id_i}`));
  meta.append(makeElement("span", "meta-chip", record.is_book_index ? "Book Structure index" : "SI document"));
  meta.append(makeElement("span", "meta-chip", record.source_path));
  detail.append(meta);

  const preferred = new Set([
    "SI_Section_1_3",
    "SI_Section_1_4",
    "SI_Section_1_5",
    "SI_Section_1_6",
    "SI_Section_1_7",
  ]);
  const sections = Object.entries(record.sections || {});
  sections.sort(([left], [right]) => {
    const leftPreferred = preferred.has(left) ? 0 : 1;
    const rightPreferred = preferred.has(right) ? 0 : 1;
    return leftPreferred - rightPreferred || left.localeCompare(right);
  });
  for (const [section, text] of sections) {
    if (!text || !text.trim()) continue;
    appendSection(detail, sectionHeading(section), text, preferred.has(section));
  }
  appendCenterButton(detail, record.si_id);
}

function sectionHeading(section) {
  const labels = {
    SI_Section_1_1: "1.1 Title",
    SI_Section_1_3: "1.3 Abstract",
    SI_Section_1_4: "1.4 Outgoing Local Map",
    SI_Section_1_5: "1.5 Incoming Local Map",
    SI_Section_1_6: "1.6 References",
    SI_Section_1_7: "1.7 Key Data and Equations",
  };
  return labels[section] || section.replaceAll("_", " ");
}

function appendSection(container, headingText, value, expanded) {
  const block = makeElement("details", "detail-block");
  block.open = expanded;
  const heading = makeElement("summary", "", headingText);
  const content = makeElement("pre", "", value);
  block.append(heading, content);
  container.append(block);
}

function appendCenterButton(container, siId) {
  const button = makeElement("button", "secondary-button", "◎ Center local graph here");
  button.type = "button";
  button.addEventListener("click", () => centerSelectedNode(siId));
  container.append(button);
}

function renderEdgeEvidence() {
  const list = $("#edge-list");
  list.replaceChildren();
  let edges;
  if (state.activeEdgeId) {
    edges = (state.globalGraph?.edges || []).filter((edge) => edge.edge_id === state.activeEdgeId);
    $("#edge-context-title").textContent = "Selected relationship";
  } else if (state.selected) {
    edges = (state.globalGraph?.edges || []).filter(
      (edge) => edge.source_si_id === state.selected || edge.target_si_id === state.selected,
    );
    $("#edge-context-title").textContent = "Relationships for selected SI document";
  } else {
    edges = state.graph?.edges || [];
    $("#edge-context-title").textContent =
      state.scope === "global" ? "Global relationships" : "Local relationships";
  }

  if (!edges.length) {
    list.append(
      makeElement(
        "p",
        "hint",
        state.selected
          ? "No resolved local-map declarations are recorded for this SI document."
          : "No resolved local-map edges are visible in this graph.",
      ),
    );
    return;
  }

  const shown = edges.slice(0, 100);
  for (const edge of shown) list.append(makeEdgeRow(edge));
  if (edges.length > shown.length) {
    list.append(makeElement("p", "hint", `Showing 100 of ${edges.length.toLocaleString()} relationships.`));
  }
}

function makeEdgeRow(edge) {
  const row = makeElement("article", "edge-row");
  const endpoints = makeElement("div", "edge-endpoints");
  const source = documentNode(edge.source_si_id);
  const target = documentNode(edge.target_si_id);
  const sourceButton = makeElement("button", "edge-endpoint", source?.title || edge.source_si_id);
  sourceButton.type = "button";
  sourceButton.title = edge.source_si_id;
  sourceButton.addEventListener("click", () => selectNode(edge.source_si_id));
  const arrow = makeElement("span", "edge-arrow", "→");
  const targetButton = makeElement("button", "edge-endpoint", target?.title || edge.target_si_id);
  targetButton.type = "button";
  targetButton.title = edge.target_si_id;
  targetButton.addEventListener("click", () => selectNode(edge.target_si_id));
  endpoints.append(sourceButton, arrow, targetButton);
  row.append(endpoints);

  const kinds = makeElement("div", "edge-kinds");
  for (const kind of edge.map_kinds || []) {
    const badge = makeElement("span", "kind-badge", kindLabel(kind));
    if (mapKinds.has(kind)) badge.classList.add(`kind-${kind}`);
    kinds.append(badge);
  }
  row.append(kinds);

  const declarations = edge.declarations || [];
  if (declarations.length) {
    const details = makeElement("details", "edge-declarations");
    details.append(makeElement("summary", "", `Evidence · ${declarations.length} declaration${declarations.length === 1 ? "" : "s"}`));
    const list = makeElement("ul", "");
    for (const declaration of declarations) {
      list.append(
        makeElement(
          "li",
          "",
          `${kindLabel(declaration.kind)} · ${directionLabel(declaration.direction)} · declared in ${declaration.declared_in_si_id} · line ${declaration.line} · ${declaration.label || declaration.destination}`,
        ),
      );
    }
    details.append(list);
    row.append(details);
  }
  return row;
}

function renderUnresolved() {
  const list = $("#unresolved-list");
  const entries = state.graph?.unresolved || [];
  list.replaceChildren();
  $("#unresolved-count").textContent = entries.length.toLocaleString();
  if (!entries.length) {
    list.append(makeElement("p", "hint", "No unresolved declarations in this view."));
    return;
  }
  for (const entry of entries.slice(0, 60)) {
    const row = makeElement("div", "unresolved-row");
    row.append(
      makeElement(
        "strong",
        "",
        `${entry.declared_in_si_id} · ${kindLabel(entry.kind)} · ${directionLabel(entry.direction)}`,
      ),
    );
    row.append(makeElement("span", "", `${entry.label || entry.destination} · line ${entry.line}`));
    row.append(makeElement("small", "", `${entry.destination} · ${entry.reason}`));
    list.append(row);
  }
  if (entries.length > 60) {
    list.append(makeElement("p", "hint", `Showing 60 of ${entries.length.toLocaleString()} unresolved declarations.`));
  }
}

function updateNodeSelection() {
  for (const [siId, element] of state.nodeElements) {
    const selected = siId === state.selected;
    const anchor = siId === state.graph?.anchor_si_id;
    element.classList.toggle("selected", selected);
    element.classList.toggle("anchor", anchor);
    element.setAttribute("aria-pressed", String(selected));
    if (selected || anchor) {
      element.setAttribute("tabindex", "0");
      const node = state.nodeById.get(siId);
      if (node) appendNodeLabel(element, node);
    } else if (element.getAttribute("tabindex") !== "-1") {
      element.setAttribute("tabindex", "-1");
    }
  }
  $("#btn-center-selected").disabled = !state.selected;
  updateGraphVisuals();
}

function updateGraphVisuals() {
  const { scale, x, y } = state.transform;
  const world = $("#graph-world");
  if (!world) return;
  world.setAttribute("transform", `translate(${x.toFixed(2)} ${y.toFixed(2)}) scale(${scale.toFixed(4)})`);

  const largeGraph = state.nodes.length > 1200;
  const labelLimit = largeGraph ? 180 : Number.POSITIVE_INFINITY;
  let visibleLabels = 0;
  for (const node of state.nodes) {
    const element = state.nodeElements.get(node.si_id);
    if (!element) continue;
    element.setAttribute("transform", `translate(${node.x.toFixed(2)} ${node.y.toFixed(2)})`);
    const focused = node.si_id === state.selected || node.si_id === state.graph?.anchor_si_id;
    const screenX = node.x * scale + x;
    const screenY = node.y * scale + y;
    const inViewport =
      screenX >= -40 &&
      screenX <= state.viewport.width + 40 &&
      screenY >= -30 &&
      screenY <= state.viewport.height + 30;
    const showLabel =
      focused ||
      (!largeGraph && scale >= 0.42) ||
      (largeGraph && scale >= 0.58 && inViewport && visibleLabels < labelLimit);
    let label = element.querySelector(".graph-node-label");
    if (showLabel && !label) {
      appendNodeLabel(element, node);
      label = element.querySelector(".graph-node-label");
    }
    if (label) {
      label.setAttribute("visibility", showLabel ? "visible" : "hidden");
      if (largeGraph && !showLabel) label.remove();
    }
    if (largeGraph && showLabel && !focused) {
      visibleLabels += 1;
    }
  }
  for (let index = 0; index < state.edges.length; index += 1) {
    const path = state.edgeElements[index];
    if (path) path.setAttribute("d", edgePath(state.edges[index], path.dataset.reverse === "true"));
  }
}

function edgePath(edge, reverse) {
  const source = state.nodeById.get(edge.source_si_id);
  const target = state.nodeById.get(edge.target_si_id);
  if (!source || !target) return "";
  let dx = target.x - source.x;
  let dy = target.y - source.y;
  const distance = Math.hypot(dx, dy) || 1;
  const ux = dx / distance;
  const uy = dy / distance;
  const sourceRadius = source.is_book_index ? 9 : 6;
  const targetRadius = target.is_book_index ? 10 : 7;
  const startX = source.x + ux * sourceRadius;
  const startY = source.y + uy * sourceRadius;
  const endX = target.x - ux * targetRadius;
  const endY = target.y - uy * targetRadius;
  if (!reverse) {
    return `M${startX.toFixed(2)},${startY.toFixed(2)} L${endX.toFixed(2)},${endY.toFixed(2)}`;
  }
  const sign = edge.source_si_id.localeCompare(edge.target_si_id) < 0 ? 1 : -1;
  const offset = Math.min(34, Math.max(16, distance * 0.12)) * sign;
  const controlX = (startX + endX) / 2 - uy * offset;
  const controlY = (startY + endY) / 2 + ux * offset;
  return `M${startX.toFixed(2)},${startY.toFixed(2)} Q${controlX.toFixed(2)},${controlY.toFixed(2)} ${endX.toFixed(2)},${endY.toFixed(2)}`;
}

function fitGraph() {
  if (!state.nodes.length || state.viewport.width <= 0 || state.viewport.height <= 0) return;
  const focus = state.pinnedId ? state.nodeById.get(state.pinnedId) : null;
  let centerX = focus?.x;
  let centerY = focus?.y;
  if (centerX === undefined || centerY === undefined) {
    let minX = Infinity;
    let minY = Infinity;
    let maxX = -Infinity;
    let maxY = -Infinity;
    for (const node of state.nodes) {
      minX = Math.min(minX, node.x);
      minY = Math.min(minY, node.y);
      maxX = Math.max(maxX, node.x);
      maxY = Math.max(maxY, node.y);
    }
    centerX = (minX + maxX) / 2;
    centerY = (minY + maxY) / 2;
  }
  let halfWidth = 80;
  let halfHeight = 80;
  for (const node of state.nodes) {
    halfWidth = Math.max(halfWidth, Math.abs(node.x - centerX));
    halfHeight = Math.max(halfHeight, Math.abs(node.y - centerY));
  }
  const padding = 54;
  const scale = Math.max(
    0.025,
    Math.min(
      2.4,
      (state.viewport.width - padding * 2) / (halfWidth * 2),
      (state.viewport.height - padding * 2) / (halfHeight * 2),
    ),
  );
  state.transform = {
    scale,
    x: state.viewport.width / 2 - centerX * scale,
    y: state.viewport.height / 2 - centerY * scale,
  };
  state.autoFitAfterSimulation = false;
  updateGraphVisuals();
}

function zoomAt(screenX, screenY, factor) {
  const previous = state.transform.scale;
  const next = Math.max(0.025, Math.min(4, previous * factor));
  state.transform.x = screenX - ((screenX - state.transform.x) / previous) * next;
  state.transform.y = screenY - ((screenY - state.transform.y) / previous) * next;
  state.transform.scale = next;
  state.autoFitAfterSimulation = false;
  updateGraphVisuals();
}

function screenPoint(event) {
  const rect = $("#graph-stage").getBoundingClientRect();
  return { x: event.clientX - rect.left, y: event.clientY - rect.top };
}

function worldPoint(point) {
  return {
    x: (point.x - state.transform.x) / state.transform.scale,
    y: (point.y - state.transform.y) / state.transform.scale,
  };
}

function startDrag(event) {
  if (event.button !== 0) return;
  const svg = $("#graph-svg");
  const nodeElement = event.target.closest?.(".graph-node");
  const point = screenPoint(event);
  if (nodeElement) {
    const siId = nodeElement.dataset.nodeId;
    const node = state.nodeById.get(siId);
    if (!node) return;
    if (state.pinnedId === siId) state.pinnedId = null;
    state.drag = {
      mode: "node",
      siId,
      pointerId: event.pointerId,
      start: point,
      origin: { x: node.x, y: node.y },
      moved: false,
    };
  } else {
    state.drag = {
      mode: "pan",
      pointerId: event.pointerId,
      start: point,
      origin: { x: state.transform.x, y: state.transform.y },
      moved: false,
    };
  }
  svg.classList.add("dragging");
  if (event.isTrusted) svg.setPointerCapture?.(event.pointerId);
  event.preventDefault();
}

function movePointer(event) {
  if (!state.drag) {
    updateTooltipPosition(event);
    return;
  }
  const point = screenPoint(event);
  const drag = state.drag;
  const dx = point.x - drag.start.x;
  const dy = point.y - drag.start.y;
  if (Math.abs(dx) + Math.abs(dy) > 2) drag.moved = true;
  if (drag.mode === "node") {
    const node = state.nodeById.get(drag.siId);
    if (!node) return;
    const next = worldPoint(point);
    node.x = next.x;
    node.y = next.y;
    node.vx = 0;
    node.vy = 0;
  } else {
    state.transform.x = drag.origin.x + dx;
    state.transform.y = drag.origin.y + dy;
    state.autoFitAfterSimulation = false;
  }
  updateGraphVisuals();
}

function endDrag(event) {
  if (!state.drag) return;
  const drag = state.drag;
  state.drag = null;
  $("#graph-svg").classList.remove("dragging");
  if (drag.moved) {
    state.suppressClickUntil = performance.now() + 100;
    state.autoFitAfterSimulation = false;
    if (drag.mode === "node" && state.visualization === "interactive") {
      startSimulation(0.36, false);
    }
  }
  if ($("#graph-svg").hasPointerCapture?.(event.pointerId)) {
    $("#graph-svg").releasePointerCapture(event.pointerId);
  }
}

function handleGraphClick(event) {
  if (performance.now() < state.suppressClickUntil) return;
  const nodeElement = event.target.closest?.(".graph-node");
  if (nodeElement) {
    selectNode(nodeElement.dataset.nodeId);
    return;
  }
  const edgeElement = event.target.closest?.(".graph-edge");
  if (edgeElement) {
    const edge = state.edges[Number(edgeElement.dataset.edgeIndex)];
    state.activeEdgeId = edge?.edge_id || null;
    renderEdgeEvidence();
  }
}

function handleGraphDoubleClick(event) {
  const nodeElement = event.target.closest?.(".graph-node");
  if (nodeElement) {
    const siId = nodeElement.dataset.nodeId;
    selectNode(siId);
    const node = state.nodeById.get(siId);
    if (node) {
      const next = Math.max(0.75, Math.min(2.4, state.transform.scale * 1.45));
      const center = { x: state.viewport.width / 2, y: state.viewport.height / 2 };
      state.transform.scale = next;
      state.transform.x = center.x - node.x * next;
      state.transform.y = center.y - node.y * next;
      updateGraphVisuals();
    }
  } else {
    fitGraph();
  }
  event.preventDefault();
}

function handleGraphWheel(event) {
  event.preventDefault();
  const point = screenPoint(event);
  zoomAt(point.x, point.y, event.deltaY < 0 ? 1.12 : 1 / 1.12);
}

function handleGraphKeyboard(event) {
  const current = event.target.closest?.(".graph-node");
  if (!current) return;
  const keys = ["ArrowRight", "ArrowDown", "ArrowLeft", "ArrowUp"];
  if (keys.includes(event.key)) {
    event.preventDefault();
    const nodes = state.nodes;
    const index = nodes.findIndex((node) => node.si_id === current.dataset.nodeId);
    const direction = event.key === "ArrowRight" || event.key === "ArrowDown" ? 1 : -1;
    const next = nodes[(index + direction + nodes.length) % nodes.length];
    state.nodeElements.get(next.si_id)?.focus();
    return;
  }
  if (event.key === "Enter" || event.key === " ") {
    event.preventDefault();
    selectNode(current.dataset.nodeId);
  }
}

function showNodeTooltip(node, event) {
  const tooltip = $("#node-tooltip");
  tooltip.replaceChildren();
  tooltip.append(makeElement("strong", "", node.title || "(Untitled SI document)"));
  tooltip.append(makeElement("span", "tooltip-id", `${node.si_id} · id_i ${node.id_i}`));
  const description = node.abstract_text || "No abstract is stored in SI_Section_1_3.";
  tooltip.append(makeElement("p", "", truncate(description, 360)));
  tooltip.append(
    makeElement(
      "small",
      "",
      `${node.in_degree || 0} incoming · ${node.out_degree || 0} outgoing · PageRank ${(node.pagerank || 0).toFixed(4)}`,
    ),
  );
  tooltip.hidden = false;
  updateTooltipPosition(event);
}

function showEdgeTooltip(edge, event) {
  const tooltip = $("#node-tooltip");
  const source = documentNode(edge.source_si_id);
  const target = documentNode(edge.target_si_id);
  tooltip.replaceChildren();
  tooltip.append(makeElement("strong", "", `${source?.title || edge.source_si_id} → ${target?.title || edge.target_si_id}`));
  tooltip.append(makeElement("span", "tooltip-id", `${edge.source_si_id} → ${edge.target_si_id}`));
  tooltip.append(
    makeElement("p", "", (edge.map_kinds || []).map(kindLabel).join(" · ") || "Unspecified map evidence"),
  );
  tooltip.append(
    makeElement(
      "small",
      "",
      (edge.declarations || [])
        .slice(0, 4)
        .map((declaration) => `${declaration.direction} line ${declaration.line} in ${declaration.declared_in_si_id}`)
        .join(" · "),
    ),
  );
  tooltip.hidden = false;
  updateTooltipPosition(event);
}

function updateTooltipPosition(event) {
  const tooltip = $("#node-tooltip");
  if (tooltip.hidden || !event) return;
  const stage = $("#graph-stage");
  const stageRect = stage.getBoundingClientRect();
  const tooltipRect = tooltip.getBoundingClientRect();
  const hasPointer = Number.isFinite(event.clientX) && Number.isFinite(event.clientY);
  const targetRect = hasPointer ? null : event.target?.getBoundingClientRect?.();
  const pointerX = hasPointer
    ? event.clientX - stageRect.left
    : (targetRect?.left || stageRect.left) + (targetRect?.width || 0) / 2 - stageRect.left;
  const pointerY = hasPointer
    ? event.clientY - stageRect.top
    : (targetRect?.top || stageRect.top) + (targetRect?.height || 0) / 2 - stageRect.top;
  const left =
    pointerX + tooltipRect.width + 18 > stageRect.width
      ? Math.max(8, pointerX - tooltipRect.width - 14)
      : Math.max(8, pointerX + 14);
  const top =
    pointerY + tooltipRect.height + 16 > stageRect.height
      ? Math.max(8, pointerY - tooltipRect.height - 12)
      : Math.max(8, pointerY + 12);
  tooltip.style.left = `${left}px`;
  tooltip.style.top = `${top}px`;
}

function handleGraphHover(event) {
  const nodeElement = event.target.closest?.(".graph-node");
  if (nodeElement) {
    const node = state.nodeById.get(nodeElement.dataset.nodeId);
    if (node) showNodeTooltip(node, event);
    return;
  }
  const edgeElement = event.target.closest?.(".graph-edge");
  if (edgeElement) {
    const edge = state.edges[Number(edgeElement.dataset.edgeIndex)];
    if (edge) showEdgeTooltip(edge, event);
  } else {
    $("#node-tooltip").hidden = true;
  }
}

function makeQuad(x, y, size) {
  return { x, y, size, items: [], children: null, mass: 0, cx: 0, cy: 0 };
}

function insertQuad(quad, body, depth = 0) {
  if (depth >= 18 || quad.size < 0.5) {
    quad.items.push(body);
    return;
  }
  if (!quad.children && quad.items.length === 0) {
    quad.items.push(body);
    return;
  }
  if (!quad.children) {
    const existing = quad.items;
    quad.items = [];
    quad.children = Array.from({ length: 4 }, (_, index) => {
      const half = quad.size / 2;
      return makeQuad(quad.x + (index & 1 ? half : 0), quad.y + (index & 2 ? half : 0), half);
    });
    for (const item of existing) insertQuad(childFor(quad, item), item, depth + 1);
  }
  insertQuad(childFor(quad, body), body, depth + 1);
}

function childFor(quad, body) {
  const midX = quad.x + quad.size / 2;
  const midY = quad.y + quad.size / 2;
  const index = (body.x >= midX ? 1 : 0) + (body.y >= midY ? 2 : 0);
  return quad.children[index];
}

function aggregateQuad(quad) {
  if (!quad.children) {
    quad.mass = quad.items.length;
    if (quad.mass) {
      quad.cx = quad.items.reduce((sum, item) => sum + item.x, 0) / quad.mass;
      quad.cy = quad.items.reduce((sum, item) => sum + item.y, 0) / quad.mass;
    }
    return;
  }
  for (const child of quad.children) aggregateQuad(child);
  quad.mass = 0;
  quad.cx = 0;
  quad.cy = 0;
  for (const child of quad.children) {
    quad.mass += child.mass;
    quad.cx += child.cx * child.mass;
    quad.cy += child.cy * child.mass;
  }
  if (quad.mass) {
    quad.cx /= quad.mass;
    quad.cy /= quad.mass;
  }
}

function makeQuadTree(nodes) {
  if (!nodes.length) return null;
  let minX = Infinity;
  let minY = Infinity;
  let maxX = -Infinity;
  let maxY = -Infinity;
  for (const node of nodes) {
    minX = Math.min(minX, node.x);
    minY = Math.min(minY, node.y);
    maxX = Math.max(maxX, node.x);
    maxY = Math.max(maxY, node.y);
  }
  const size = Math.max(1, maxX - minX, maxY - minY) + 2;
  const root = makeQuad(minX - 1, minY - 1, size);
  for (const node of nodes) insertQuad(root, node);
  aggregateQuad(root);
  return root;
}

function applyRepulsion(target, quad, strength, alpha, theta = 0.78) {
  if (!quad || !quad.mass) return;
  const dx = target.x - quad.cx;
  const dy = target.y - quad.cy;
  const distanceSquared = dx * dx + dy * dy + 0.01;
  const containsTarget =
    target.x >= quad.x &&
    target.x <= quad.x + quad.size &&
    target.y >= quad.y &&
    target.y <= quad.y + quad.size;
  if (
    !quad.children ||
    (!containsTarget && quad.size / Math.sqrt(distanceSquared) < theta)
  ) {
    if (!quad.children) {
      for (const other of quad.items) {
        if (other === target) continue;
        let ox = target.x - other.x;
        let oy = target.y - other.y;
        let d2 = ox * ox + oy * oy + 0.01;
        if (d2 < 0.02) {
          ox += 0.13;
          oy -= 0.11;
          d2 = ox * ox + oy * oy + 0.01;
        }
        const factor = (strength * alpha) / d2;
        target.vx += ox * factor;
        target.vy += oy * factor;
      }
    } else {
      const factor = (strength * quad.mass * alpha) / distanceSquared;
      target.vx += dx * factor;
      target.vy += dy * factor;
    }
    return;
  }
  for (const child of quad.children) applyRepulsion(target, child, strength, alpha, theta);
}

function forceStep() {
  const nodes = state.nodes;
  if (nodes.length < 2) return;
  const ideal = Math.sqrt((state.world.width * state.world.height) / nodes.length);
  const targetLength = Math.max(34, Math.min(118, ideal * 0.82));
  const tree = makeQuadTree(nodes);
  const repulsion = Math.min(ideal * ideal * 0.13, targetLength * targetLength * 0.002);
  for (const node of nodes) {
    if (node.si_id === state.pinnedId) continue;
    applyRepulsion(node, tree, repulsion, state.simulationAlpha);
    node.vx += (state.world.width / 2 - node.x) * 0.00012 * state.simulationAlpha;
    node.vy += (state.world.height / 2 - node.y) * 0.00012 * state.simulationAlpha;
  }

  for (const edge of state.edges) {
    const source = state.nodeById.get(edge.source_si_id);
    const target = state.nodeById.get(edge.target_si_id);
    if (!source || !target) continue;
    let dx = target.x - source.x;
    let dy = target.y - source.y;
    const distance = Math.hypot(dx, dy) || 1;
    const force = (distance - targetLength) * 0.006 * state.simulationAlpha;
    dx = (dx / distance) * force;
    dy = (dy / distance) * force;
    if (source.si_id !== state.pinnedId) {
      source.vx += dx;
      source.vy += dy;
    }
    if (target.si_id !== state.pinnedId) {
      target.vx -= dx;
      target.vy -= dy;
    }
  }

  const maxSpeed = Math.max(2, Math.min(15, targetLength * 0.12));
  for (const node of nodes) {
    if (node.si_id === state.pinnedId) {
      node.x = state.world.width / 2;
      node.y = state.world.height / 2;
      node.vx = 0;
      node.vy = 0;
      continue;
    }
    node.vx *= 0.78;
    node.vy *= 0.78;
    const speed = Math.hypot(node.vx, node.vy);
    if (speed > maxSpeed) {
      node.vx = (node.vx / speed) * maxSpeed;
      node.vy = (node.vy / speed) * maxSpeed;
    }
    node.x = Math.max(24, Math.min(state.world.width - 24, node.x + node.vx));
    node.y = Math.max(24, Math.min(state.world.height - 24, node.y + node.vy));
  }
}

function stopSimulation(updateStatus = true) {
  state.simulationGeneration += 1;
  if (state.simulationFrame) cancelAnimationFrame(state.simulationFrame);
  state.simulationFrame = 0;
  if (updateStatus) $("#simulation-status").textContent = "Layout paused";
}

function reheatSimulation() {
  for (const node of state.nodes) {
    if (node.si_id === state.pinnedId) continue;
    const angle = ((hashString(node.si_id) % 6283) / 1000) * 2;
    node.vx += Math.cos(angle) * 0.8;
    node.vy += Math.sin(angle) * 0.8;
  }
  startSimulation(0.8, false);
}

function startSimulation(alpha = 1, autoFit = false) {
  stopSimulation(false);
  if (!state.nodes.length || state.visualization === "mermaid") {
    $("#simulation-status").textContent = state.nodes.length ? "Mermaid source ready" : "No nodes to lay out";
    return;
  }
  state.simulationAlpha = Math.max(0.08, Math.min(1, alpha));
  state.simulationTick = 0;
  state.simulationTicks =
    state.nodes.length > 8000 ? 12 :
    state.nodes.length > 3000 ? 28 :
    state.nodes.length > 800 ? 50 : 60;
  state.lastSimulationFrame = 0;
  state.autoFitAfterSimulation = autoFit;
  const generation = state.simulationGeneration;

  const frame = (timestamp) => {
    if (generation !== state.simulationGeneration) return;
    if (timestamp - state.lastSimulationFrame < 30) {
      state.simulationFrame = requestAnimationFrame(frame);
      return;
    }
    state.lastSimulationFrame = timestamp;
    forceStep();
    state.simulationTick += 1;
    state.simulationAlpha *= state.nodes.length > 3000 ? 0.82 : 0.94;
    const renderEvery = state.nodes.length > 3000 ? 3 : 1;
    if (state.simulationTick % renderEvery === 0 || state.simulationTick === state.simulationTicks) {
      updateGraphVisuals();
    }
    $("#simulation-status").textContent =
      `Force layout settling · ${state.simulationTick}/${state.simulationTicks}`;

    if (state.simulationTick < state.simulationTicks && state.simulationAlpha > 0.025) {
      state.simulationFrame = requestAnimationFrame(frame);
      return;
    }
    state.simulationFrame = 0;
    if (state.autoFitAfterSimulation) fitGraph();
    state.autoFitAfterSimulation = false;
    $("#simulation-status").textContent =
      `Layout settled · ${state.nodes.length.toLocaleString()} nodes`;
  };
  state.simulationFrame = requestAnimationFrame(frame);
}

function makeMermaidSource(view) {
  const lines = [
    "flowchart LR",
    "  %% IWS SI local-map graph; arrows retain authored direction.",
  ];
  const identifiers = new Map();
  view.nodes.forEach((node, index) => {
    const identifier = `si${index + 1}`;
    identifiers.set(node.si_id, identifier);
    const title = mermaidEscape(node.title || "(Untitled SI document)");
    const siId = mermaidEscape(node.si_id);
    lines.push(`  ${identifier}["${title}<br/>SI_ID: ${siId}<br/>id_i: ${node.id_i}"]`);
  });
  for (const edge of view.edges) {
    const source = identifiers.get(edge.source_si_id);
    const target = identifiers.get(edge.target_si_id);
    if (!source || !target) continue;
    const kinds = (edge.map_kinds || []).map(kindLabel).join(" + ") || "Unspecified";
    const evidenceCount = (edge.declarations || []).length;
    const label = mermaidEscape(`${kinds} · ${evidenceCount} declaration${evidenceCount === 1 ? "" : "s"}`);
    lines.push(`  ${source} -->|"${label}"| ${target}`);
  }
  lines.push(`  %% ${view.stats?.unresolved_reference_count || 0} unresolved map declarations are not rendered as edges.`);
  return lines.join("\n");
}

function mermaidEscape(value) {
  return String(value)
    .replaceAll("\\", "&#92;")
    .replaceAll('"', "#quot;")
    .replaceAll("|", "#124;")
    .replaceAll("<", "&lt;")
    .replaceAll(">", "&gt;")
    .replaceAll("\r", " ")
    .replaceAll("\n", " ");
}

function renderMermaid() {
  if (!state.graph) return;
  $("#mermaid-output").textContent = makeMermaidSource(state.graph);
  const stats = state.graph.stats || {};
  $("#mermaid-summary").textContent =
    `${stats.node_count || 0} SI documents · ${stats.edge_count || 0} directed relationships · no external renderer or network request`;
}

function setVisualization(mode) {
  state.visualization = mode;
  setVisualizationControls(mode);
  if (mode === "mermaid") {
    stopSimulation(false);
    renderMermaid();
    $("#simulation-status").textContent = "Mermaid source ready";
    return;
  }
  if (mode === "interactive") {
    reheatSimulation();
    return;
  }
  stopSimulation(false);
  $("#simulation-status").textContent = `SVG view · ${state.nodes.length.toLocaleString()} nodes`;
  updateGraphVisuals();
}

function safeFilename() {
  const base = (state.overview?.database || "si-graph").replace(/\.[^.]+$/, "");
  return `${base.replace(/[^A-Za-z0-9._-]+/g, "-") || "si-graph"}`;
}

function downloadText(filename, content, mimeType) {
  const url = URL.createObjectURL(new Blob([content], { type: mimeType }));
  const link = document.createElement("a");
  link.href = url;
  link.download = filename;
  link.click();
  window.setTimeout(() => URL.revokeObjectURL(url), 1000);
}

function downloadSvg() {
  const svg = $("#graph-svg");
  const clone = svg.cloneNode(true);
  clone.setAttribute("xmlns", svgNamespace);
  const style = makeSvgElement("style");
  style.textContent = `
    #arrowhead path { fill: #a9bdca; }
    .graph-edge { fill: none; stroke: #536879; stroke-width: 1.5; opacity: .8; marker-end: url(#arrowhead); }
    .graph-edge.kind-source { stroke: #57c78b; }
    .graph-edge.kind-content { stroke: #f2ad5c; }
    .graph-edge.kind-unspecified { stroke: #c29af5; stroke-dasharray: 4 4; }
    .graph-node .node-dot { fill: #193547; stroke: #69bddd; stroke-width: 1.6; }
    .graph-node.index-node .node-dot { fill: #155366; stroke: #8ce2f7; stroke-width: 2.5; }
    .graph-node.selected .node-dot { stroke: #fff; stroke-width: 3; }
    .graph-node-label { fill: #d7e4ed; font: 10px sans-serif; }
  `;
  clone.insertBefore(style, clone.firstChild);
  const serialized = new XMLSerializer().serializeToString(clone);
  downloadText(`${safeFilename()}-${state.scope}.svg`, serialized, "image/svg+xml;charset=utf-8");
}

function downloadMermaid() {
  if (!state.graph) return;
  downloadText(`${safeFilename()}-${state.scope}.mmd`, makeMermaidSource(state.graph), "text/plain;charset=utf-8");
}

async function centerSelectedNode(siId = state.selected) {
  if (!siId) {
    showNotice("Select an SI document before centering the local graph.");
    return;
  }
  state.selected = siId;
  $("#anchor-id").value = siId;
  updateNodeSelection();
  await loadGraph({
    scope: "local",
    anchor: siId,
    force: true,
    reseed: true,
    focusId: siId,
    autoFit: true,
  });
}

async function runSearch(query) {
  const results = $("#search-results");
  results.replaceChildren();
  if (!query.trim()) return;
  const params = new URLSearchParams({ q: query, limit: "50" });
  try {
    const hits = await requestJson(`/api/search?${params.toString()}`);
    if (!hits.length) {
      results.append(makeElement("p", "hint", "No SI entries matched this query."));
      return;
    }
    for (const hit of hits) {
      const button = makeElement("button", "search-hit");
      button.type = "button";
      button.append(makeElement("strong", "", hit.title || "(Untitled SI document)"));
      button.append(makeElement("span", "", `id_i ${hit.id_i} · ${hit.si_id}`));
      button.append(makeElement("small", "", hit.excerpt || ""));
      button.addEventListener("click", () => selectNode(hit.si_id));
      results.append(button);
    }
  } catch (error) {
    showNotice(error.message);
  }
}

function resizeGraph() {
  const rect = $("#graph-stage").getBoundingClientRect();
  if (rect.width <= 0 || rect.height <= 0) return;
  const previous = state.viewport;
  if (rect.width === previous.width && rect.height === previous.height) return;
  const centerWorld =
    previous.width > 0 && previous.height > 0
      ? {
          x: (previous.width / 2 - state.transform.x) / state.transform.scale,
          y: (previous.height / 2 - state.transform.y) / state.transform.scale,
        }
      : null;
  state.viewport = { width: rect.width, height: rect.height };
  const svg = $("#graph-svg");
  svg.setAttribute("viewBox", `0 0 ${rect.width} ${rect.height}`);
  if (state.nodes.length) {
    if (state.pinnedId) {
      fitGraph();
    } else if (centerWorld) {
      state.transform.x = rect.width / 2 - centerWorld.x * state.transform.scale;
      state.transform.y = rect.height / 2 - centerWorld.y * state.transform.scale;
      updateGraphVisuals();
    } else {
      fitGraph();
    }
  }
}

$("#scope-global").addEventListener("click", () => {
  state.scope = "global";
  setScopeControls("global");
  loadGraph({ scope: "global" });
});

$("#scope-local").addEventListener("click", () => {
  state.scope = "local";
  setScopeControls("local");
  loadGraph({ scope: "local", anchor: $("#anchor-id").value.trim() });
});

$("#graph-form").addEventListener("submit", (event) => {
  event.preventDefault();
  state.scope = "local";
  setScopeControls("local");
  loadGraph({ scope: "local", anchor: $("#anchor-id").value.trim(), force: true });
});

$("#depth").addEventListener("change", (event) => {
  state.depth = Number(event.target.value);
  if (state.scope === "local") loadGraph({ scope: "local", anchor: state.anchor });
});

$("#direction").addEventListener("change", (event) => {
  state.direction = event.target.value;
  if (state.scope === "local") loadGraph({ scope: "local", anchor: state.anchor });
});

$("#map-kind").addEventListener("change", (event) => {
  state.kind = event.target.value;
  if (state.scope === "global") {
    const view = filterGraphByKind(state.globalGraph, state.kind);
    renderGraph(view, { reseed: false, autoFit: true });
    renderEdgeEvidence();
    renderUnresolved();
  } else {
    loadGraph({ scope: "local", anchor: state.anchor });
  }
});

$("#btn-center-selected").addEventListener("click", () => centerSelectedNode());
$("#btn-fit").addEventListener("click", fitGraph);
$("#btn-zoom-in").addEventListener("click", () =>
  zoomAt(state.viewport.width / 2, state.viewport.height / 2, 1.25),
);
$("#btn-zoom-out").addEventListener("click", () =>
  zoomAt(state.viewport.width / 2, state.viewport.height / 2, 0.8),
);
$("#btn-reheat").addEventListener("click", reheatSimulation);
$("#btn-download-svg").addEventListener("click", downloadSvg);
$("#btn-download-mermaid").addEventListener("click", downloadMermaid);

$("#viz-svg").addEventListener("click", () => setVisualization("svg"));
$("#viz-interactive").addEventListener("click", () => setVisualization("interactive"));
$("#viz-mermaid").addEventListener("click", () => setVisualization("mermaid"));

$("#node-filter").addEventListener("input", renderNodeList);
$("#search-form").addEventListener("submit", (event) => {
  event.preventDefault();
  runSearch($("#search-query").value);
});

const graphSvg = $("#graph-svg");
graphSvg.addEventListener("pointerdown", startDrag);
graphSvg.addEventListener("pointermove", movePointer);
graphSvg.addEventListener("pointerup", endDrag);
graphSvg.addEventListener("pointercancel", endDrag);
graphSvg.addEventListener("click", handleGraphClick);
graphSvg.addEventListener("dblclick", handleGraphDoubleClick);
graphSvg.addEventListener("wheel", handleGraphWheel, { passive: false });
graphSvg.addEventListener("pointerover", handleGraphHover);
graphSvg.addEventListener("pointerout", (event) => {
  if (!event.relatedTarget || !graphSvg.contains(event.relatedTarget)) {
    $("#node-tooltip").hidden = true;
  }
});
graphSvg.addEventListener("keydown", handleGraphKeyboard);
graphSvg.addEventListener("focusin", (event) => {
  const nodeElement = event.target.closest?.(".graph-node");
  const node = nodeElement && state.nodeById.get(nodeElement.dataset.nodeId);
  if (node) showNodeTooltip(node, event);
});
graphSvg.addEventListener("focusout", () => {
  $("#node-tooltip").hidden = true;
});

if (window.ResizeObserver) {
  const graphResizeObserver = new ResizeObserver(resizeGraph);
  graphResizeObserver.observe($("#graph-stage"));
} else {
  window.addEventListener("resize", resizeGraph);
}

setScopeControls(state.scope);
setVisualizationControls(state.visualization);
loadOverview();
