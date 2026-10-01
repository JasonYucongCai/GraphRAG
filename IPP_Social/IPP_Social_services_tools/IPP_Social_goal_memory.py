"""
agent_memory.goal_memory — GOAL-SCOPED per-agent memory + agent-local sync.

The social database keeps ONE memory file PER AGENT PER GOAL:

    social_database/goals/<goal_id>/history/memory/<AgentId>/memory.json

so every goal folder is self-contained: it holds the shared timeline
(``history/goal.json``) AND each participating agent's own memory of that
goal. The old GLOBAL ``social_database/memory/<AgentId>/memory.json``
remains as the agent's cross-goal long-term memory.

To make agents usable BOTH inside the swarm and standalone, every write is
MIRRORED into the agent's own definition folder:

    ManyAgents/<AgentId>/chat_history/<goal_id>/memory.json

so an individually-activated agent finds its conversation history right
inside its own folder. When a goal STARTS, ``pull_into_agent_folder``
copies the agent's global memory into
``ManyAgents/<AgentId>/chat_history/global.json`` so nothing is lost when
the agent runs outside the platform.

Reads merge three layers (newest-first by ts):
  1. the goal-scoped file   (this goal's memory)
  2. the agent-local mirror (kept in sync on every write)
  3. the global cross-goal file (fallback context)

ALL writes flow through the social IPP node's ``memory`` channel
(guardrail envelope + hash-chained audits) — never from agent code.
"""
from __future__ import annotations

import json
import re
import shutil
import threading
from pathlib import Path
from typing import Any, Optional

from IPP_Social.paths import GOALS_DIR, SOCIAL_DATABASE
from IPP_Social.util import atomic_write, now_iso, read_text

TEXT_CAP = 400
ENTRY_CAP = 300

_MANY_AGENTS_ROOT = Path(__file__).resolve().parents[2] / "ManyAgents"


def _safe(agent_id: str) -> str:
    """Filename-safe agent id (preserves case — ids are CamelCase)."""
    return re.sub(r"[^A-Za-z0-9_.-]+", "_", str(agent_id)).strip("_")


def _load(path: Path) -> dict:
    """Read one memory JSON; corrupt/partial files reset to empty."""
    if not path.exists():
        return {}
    try:
        return json.loads(read_text(path))
    except Exception:  # noqa: BLE001
        return {}


def _merge(entries_a: list[dict], entries_b: list[dict],
           cap: int = ENTRY_CAP) -> list[dict]:
    """Union two entry lists sorted by ts (dedup on ts+kind+text)."""
    seen: set[tuple] = set()
    merged: list[dict] = []
    for e in list(entries_a) + list(entries_b):
        key = (e.get("ts", ""), e.get("kind", ""), e.get("text", ""))
        if key in seen:
            continue
        seen.add(key)
        merged.append(e)
    merged.sort(key=lambda e: str(e.get("ts", "")))
    return merged[-cap:]


class GoalAgentMemory:
    """Goal-scoped per-agent memory with agent-folder mirroring."""

    def __init__(self, goals_root: Path | str | None = None,
                 global_root: Path | str | None = None,
                 many_agents_root: Path | str | None = None):
        self.goals_root = Path(goals_root) if goals_root else GOALS_DIR
        self.global_root = (Path(global_root) if global_root
                            else SOCIAL_DATABASE / "memory")
        self.agents_root = (Path(many_agents_root) if many_agents_root
                            else _MANY_AGENTS_ROOT)
        self._lock = threading.RLock()

    # ── paths ────────────────────────────────────────────────────────────
    def _goal_file(self, goal_id: str, agent_id: str) -> Path:
        return (self.goals_root / goal_id / "history" / "memory"
                / _safe(agent_id) / "memory.json")

    def _global_file(self, agent_id: str) -> Path:
        return self.global_root / _safe(agent_id) / "memory.json"

    def _local_file(self, agent_id: str, goal_id: str) -> Path:
        """The agent's OWN chat_history folder (ManyAgents/<id>/chat_history)."""
        return (self.agents_root / _safe(agent_id) / "chat_history"
                / (goal_id or "global") / "memory.json")

    # ── writes (through the IPP node) ────────────────────────────────────
    def append(self, agent_id: str, kind: str,
               goal_id: str = "", task_id: str = "", text: str = "",
               **extra: Any) -> dict:
        """Append one entry to the agent's GOAL memory and mirror it into
        the agent's local chat_history folder. When no goal is given the
        entry goes to the global cross-goal file instead."""
        if not agent_id or not kind:
            from IPP_Social.errors import SocialError
            raise SocialError("agent memory append requires agent_id + kind",
                              code="bad_request")
        with self._lock:
            entry: dict[str, Any] = {"ts": now_iso(), "kind": kind}
            if goal_id:
                entry["goal_id"] = goal_id
            if task_id:
                entry["task_id"] = task_id
            if text:
                entry["text"] = text[:TEXT_CAP]
            for key, value in extra.items():
                if value is None:
                    continue
                entry[key] = (value[:TEXT_CAP] if isinstance(value, str)
                              else value)

            primary = (self._goal_file(goal_id, agent_id) if goal_id
                       else self._global_file(agent_id))
            primary.parent.mkdir(parents=True, exist_ok=True)
            payload = _load(primary) or {
                "agent_id": agent_id, "created": now_iso(),
                "updated": now_iso(), "entries": []}
            entries = payload.setdefault("entries", [])
            entries.append(entry)
            if len(entries) > ENTRY_CAP:
                del entries[:len(entries) - ENTRY_CAP]
            payload["updated"] = now_iso()
            atomic_write(primary, json.dumps(payload, ensure_ascii=False,
                                             indent=1))

            # ── MIRROR into the agent's own chat_history folder ────────
            try:
                local = self._local_file(agent_id, goal_id)
                local.parent.mkdir(parents=True, exist_ok=True)
                lpayload = _load(local) or {
                    "agent_id": agent_id, "goal_id": goal_id,
                    "created": now_iso(), "updated": now_iso(),
                    "entries": []}
                lentries = lpayload.setdefault("entries", [])
                lentries.append(entry)
                if len(lentries) > ENTRY_CAP:
                    del lentries[:len(lentries) - ENTRY_CAP]
                lpayload["updated"] = now_iso()
                atomic_write(local, json.dumps(lpayload, ensure_ascii=False,
                                               indent=1))
            except Exception:  # noqa: BLE001 — mirroring is best-effort
                pass
            return {"ok": True, "agent_id": agent_id, "goal_id": goal_id,
                    "entry_count": len(entries), "kind": kind}

    # ── reads ────────────────────────────────────────────────────────────
    def read(self, agent_id: str, goal_id: str = "") -> dict:
        """One layer: the goal file when goal_id given, else the global."""
        path = (self._goal_file(goal_id, agent_id) if goal_id
                else self._global_file(agent_id))
        payload = _load(path)
        if not payload:
            return {"agent_id": agent_id, "goal_id": goal_id,
                    "created": "", "updated": "", "entries": []}
        payload.setdefault("entries", [])
        return payload

    def read_merged(self, agent_id: str, goal_id: str = "") -> dict:
        """All layers merged newest-last: goal → local mirror → global."""
        goal_payload = (self.read(agent_id, goal_id) if goal_id
                        else {"entries": []})
        local_payload = _load(self._local_file(agent_id, goal_id)) \
            if goal_id else {"entries": []}
        global_payload = self.read(agent_id, "")
        entries = _merge(goal_payload.get("entries", []),
                         _merge(local_payload.get("entries", []),
                                global_payload.get("entries", [])))
        return {"agent_id": agent_id, "goal_id": goal_id,
                "updated": now_iso(), "entries": entries}

    def entries(self, agent_id: str, goal_id: str = "",
                limit: Optional[int] = None) -> list[dict]:
        evs = self.read_merged(agent_id, goal_id).get("entries", [])
        return list(evs[-limit:]) if limit else evs

    def memory_excerpt(self, agent_id: str, goal_id: str = "",
                       limit: int = 6) -> str:
        """Compact [MY MEMORY] text injected into this agent's instruction.

        Goal-scoped activity first (when goal_id given), then the agent's
        recent cross-goal activity — the agent remembers what it has said
        and done both here and elsewhere.
        """
        lines: list[str] = []
        if goal_id:
            goal_entries = self.read(agent_id, goal_id).get("entries", [])
            for e in goal_entries[-limit:]:
                line = self._fmt_entry(e)
                if line:
                    lines.append(line)
        rest_limit = limit if not goal_id else max(2, limit // 2)
        seen_texts = {l.split(": ", 1)[-1] for l in lines}
        for e in self.read(agent_id, "").get("entries", [])[-rest_limit * 2:]:
            line = self._fmt_entry(e)
            if line and line.split(": ", 1)[-1] not in seen_texts:
                lines.append(line)
                seen_texts.add(line.split(": ", 1)[-1])
            if len(lines) >= limit * 2:
                break
        if not lines:
            return ""
        header = f"[MY MEMORY {agent_id}]" + \
                 (f" (goal: {goal_id})" if goal_id else "") + \
                 " my recent activity:"
        return "\n".join([header] + lines)

    @staticmethod
    def _fmt_entry(e: dict) -> str:
        what = e.get("text") or e.get("answer") or e.get("error") or ""
        what = " ".join(what.split())
        if not what:
            return ""
        if len(what) > 150:
            what = what[:147] + "…"
        ctx = e.get("goal_id") or ""
        return (f"  {str(e.get('ts', ''))[:19]} {e.get('kind')}"
                f"{' [' + ctx + ']' if ctx else ''}"
                f"{' -> ' + str(e.get('to')) if e.get('to') else ''}"
                f"{' <- ' + str(e.get('from')) if e.get('from') else ''}: "
                f"{what}")

    # ── sync (pull / push between db and agent folders) ──────────────────
    def pull_into_agent_folder(self, agent_id: str,
                               goal_id: str = "") -> dict:
        """PULL the database memory INTO the agent's chat_history folder.

        Called when a goal starts: the agent's global cross-goal memory is
        copied to ``chat_history/global/memory.json`` and the goal-scoped
        file to ``chat_history/<goal_id>/memory.json`` — the SAME folder
        layout the live mirror (``append``) writes to, so reads stay
        consistent. A standalone activation of the agent sees everything.
        The database stays authoritative.
        """
        copied: list[str] = []
        with self._lock:
            jobs = [("global", self._global_file(agent_id))]
            if goal_id:
                jobs.append((goal_id, self._goal_file(goal_id, agent_id)))
            for key, src in jobs:
                if not src.exists():
                    continue
                dst = self._local_file(agent_id, key)
                dst.parent.mkdir(parents=True, exist_ok=True)
                merged = _merge(_load(dst).get("entries", []),
                                _load(src).get("entries", []))
                payload = {"agent_id": agent_id,
                           "goal_id": "" if key == "global" else key,
                           "synced": now_iso(), "entries": merged}
                atomic_write(dst, json.dumps(payload, ensure_ascii=False,
                                             indent=1))
                copied.append(f"{key}.json")
        return {"ok": True, "agent_id": agent_id, "copied": copied}

    def push_from_agent_folder(self, agent_id: str, goal_id: str) -> dict:
        """PUSH the agent's local chat_history back into the social db.

        For standalone sessions: anything the agent wrote locally while
        outside the platform is merged into the goal-scoped db file.
        """
        local = self._local_file(agent_id, goal_id)
        if not local.exists():
            return {"ok": True, "agent_id": agent_id, "merged": 0}
        with self._lock:
            primary = self._goal_file(goal_id, agent_id)
            payload = _load(primary) or {
                "agent_id": agent_id, "created": now_iso(),
                "updated": now_iso(), "entries": []}
            before = len(payload.get("entries", []))
            payload["entries"] = _merge(payload.get("entries", []),
                                        _load(local).get("entries", []))
            payload["updated"] = now_iso()
            atomic_write(primary, json.dumps(payload, ensure_ascii=False,
                                             indent=1))
            return {"ok": True, "agent_id": agent_id,
                    "merged": len(payload["entries"]) - before}

    def sync_status(self, agent_id: str, goal_id: str = "") -> dict:
        """{db_entries, local_entries, in_sync} for the portal UI."""
        db = self.read(agent_id, goal_id).get("entries", []) if goal_id \
            else []
        local = _load(self._local_file(agent_id, goal_id)).get(
            "entries", [])
        return {"agent_id": agent_id, "goal_id": goal_id,
                "db_entries": len(db), "local_entries": len(local),
                "in_sync": bool(db) == bool(local)}

    # ── lifecycle ────────────────────────────────────────────────────────
    def delete(self, agent_id: str, goal_id: str = "") -> None:
        with self._lock:
            targets = [self._global_file(agent_id).parent,
                       self._local_file(agent_id, "").parent]
            if goal_id:
                targets.append(self._goal_file(goal_id, agent_id).parent)
                targets.append(self._local_file(agent_id, goal_id).parent)
            for folder in targets:
                if folder.exists():
                    shutil.rmtree(folder, ignore_errors=True)

    def has(self, agent_id: str, goal_id: str = "") -> bool:
        path = (self._goal_file(goal_id, agent_id) if goal_id
                else self._global_file(agent_id))
        return path.exists()
