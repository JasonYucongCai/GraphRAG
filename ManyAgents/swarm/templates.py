"""Persist validated, goal-scoped agent dispatch diagrams."""
from __future__ import annotations

import json
import re
from pathlib import Path

from IPP_Social.util import atomic_write, read_text


TEMPLATES_DIR = Path(__file__).resolve().parents[1] / "templates"
DEFAULT_ID = "parallel"


def validate_template(data: dict, agent_ids: set[str]) -> dict:
    if not isinstance(data, dict):
        raise ValueError("template must be an object")
    if data.get("version", 1) != 1 or isinstance(data.get("version", 1), bool):
        raise ValueError("unsupported template version")
    template_id = data.get("id")
    if not isinstance(template_id, str) or not re.fullmatch(r"[a-z][a-z0-9_-]{0,63}", template_id):
        raise ValueError("template id must be a lowercase slug")
    name = data.get("name")
    if not isinstance(name, str) or not name.strip() or len(name) > 80:
        raise ValueError("template name must be 1-80 characters")
    agents, edges = data.get("agents"), data.get("edges")
    if not isinstance(agents, list) or not agents or len(agents) > 20 or any(
            not isinstance(agent, str) for agent in agents):
        raise ValueError("template needs 1-20 agent IDs")
    if len(set(agents)) != len(agents) or not set(agents) <= agent_ids:
        raise ValueError("template contains duplicate or unknown agents")
    if not isinstance(edges, list) or len(edges) > 100:
        raise ValueError("template edges must be a list of at most 100")
    successors = {agent: [] for agent in agents}
    seen = set()
    normalized_edges = []
    for edge in edges:
        if not isinstance(edge, dict):
            raise ValueError("each edge must be an object")
        source, target = edge.get("from"), edge.get("to")
        trigger = edge.get("trigger", "success")
        if not isinstance(source, str) or not isinstance(target, str):
            raise ValueError("edge endpoints must be agent IDs")
        if source not in successors or target not in successors or source == target:
            raise ValueError("edges must join distinct selected agents")
        if trigger not in ("success", "failure", "always"):
            raise ValueError("unsupported trigger")
        if (source, target) in seen:
            raise ValueError("duplicate edge")
        seen.add((source, target))
        successors[source].append(target)
        normalized_edges.append({"from": source, "to": target, "trigger": trigger})
    visited, visiting = set(), set()

    def visit(agent: str) -> None:
        if agent in visiting:
            raise ValueError("agent trigger graph must be acyclic")
        if agent in visited:
            return
        visiting.add(agent)
        for target in successors[agent]:
            visit(target)
        visiting.remove(agent)
        visited.add(agent)

    for agent in agents:
        visit(agent)
    positions = data.get("positions", {})
    if not isinstance(positions, dict) or set(positions) - set(agents):
        raise ValueError("positions must refer to selected agents")
    for point in positions.values():
        if not isinstance(point, dict) or any(
                not isinstance(point.get(axis), (int, float)) or
                isinstance(point.get(axis), bool) or
                not 0 <= point[axis] <= 2000
                for axis in ("x", "y")):
            raise ValueError("positions must have coordinates from 0 to 2000")
    return {"version": 1, "id": template_id, "name": name.strip(), "agents": agents,
            "edges": normalized_edges, "positions": positions}


class TemplateStore:
    def __init__(self, agent_ids: set[str], root: Path | None = None):
        self.agent_ids = set(agent_ids)
        self.root = Path(root) if root is not None else TEMPLATES_DIR

    def list(self) -> list[dict]:
        templates = [self.get(DEFAULT_ID)]
        if self.root.exists():
            for path in sorted(self.root.glob("*.json")):
                if path.stem != DEFAULT_ID:
                    try:
                        templates.append(self.get(path.stem))
                    except (ValueError, OSError, json.JSONDecodeError):
                        continue
        return templates

    def get(self, template_id: str) -> dict:
        if template_id == DEFAULT_ID:
            return {"version": 1, "id": DEFAULT_ID, "name": "Parallel (default)",
                "agents": sorted(self.agent_ids), "edges": [], "positions": {}}
        if not isinstance(template_id, str) or not re.fullmatch(r"[a-z][a-z0-9_-]{0,63}", template_id):
            raise ValueError("invalid template id")
        path = self.root / f"{template_id}.json"
        if not path.is_file():
            raise ValueError("unknown template")
        return validate_template(json.loads(read_text(path)), self.agent_ids)

    def save(self, data: dict) -> dict:
        template = validate_template(data, self.agent_ids)
        if template["id"] == DEFAULT_ID:
            raise ValueError("default template is read-only")
        self.root.mkdir(parents=True, exist_ok=True)
        atomic_write(self.root / f"{template['id']}.json",
                     json.dumps(template, indent=2, ensure_ascii=False))
        return template

    def delete(self, template_id: str) -> None:
        if template_id == DEFAULT_ID:
            raise ValueError("default template is read-only")
        self.get(template_id)
        (self.root / f"{template_id}.json").unlink()