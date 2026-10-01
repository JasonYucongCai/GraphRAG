"""
agent_memory.memory — PER-AGENT persistent memory (one JSON per agent).

Every agent (Codex_01_Alice … Codex_20_Vivian, and the control-center
codex_normal / codex_RAG / codex_growth) gets its OWN memory file at

    social_database/memory/<AgentId>/memory.json

    {
      "agent_id": "...",
      "created": "...",
      "updated": "...",
      "entries": [
        {"ts": "...", "kind": "message",   "goal_id": "", "task_id": "", "text": "...", "to": "..."},
        {"ts": "...", "kind": "received",  "goal_id": "", "text": "...", "from": "..."},
        {"ts": "...", "kind": "instruction","goal_id": "...", "text": "..."},
        {"ts": "...", "kind": "task_started", "goal_id": "...", "task_id": "...", "text": "..."},
        {"ts": "...", "kind": "task_completed", "goal_id": "...", "task_id": "...", "text": "answer", "tokens": 123},
        {"ts": "...", "kind": "reply",     "goal_id": "...", "text": "...", "to": "..."}
      ]
    }

This is the agent's OWN long-term chat/change memory — it persists across
goals and turns. The swarm runtime injects a compact ``[MY MEMORY]``
excerpt (this agent's latest activity) into EVERY task instruction so the
agent is never stateless. Distinct from the per-goal history
(history/goal.json), which is the goal's shared timeline.

Reads are pure; ALL writes flow through the social IPP node's ``memory``
channel (guardrail envelope + hash-chained audits), never from agent code.
"""
from __future__ import annotations

import json
import re
import threading
from pathlib import Path
from typing import Any, Optional

from IPP_Social.paths import SOCIAL_DATABASE
from IPP_Social.util import atomic_write, now_iso, read_text

TEXT_CAP = 400
ENTRY_CAP = 300


def _safe(agent_id: str) -> str:
    """Filename-safe agent id (preserves case — ids are CamelCase)."""
    return re.sub(r"[^A-Za-z0-9_.-]+", "_", str(agent_id)).strip("_")


class AgentMemory:
    """Append-only per-agent memory (one JSON file per agent, thread-safe)."""

    def __init__(self, root: Path | str | None = None):
        # root = the memory folder of the social database
        self.root = Path(root) if root else SOCIAL_DATABASE / "memory"
        self._lock = threading.RLock()

    # ── paths ────────────────────────────────────────────────────────────
    def _file(self, agent_id: str) -> Path:
        return self.root / _safe(agent_id) / "memory.json"

    def ensure(self, agent_id: str) -> Path:
        """Create the agent's memory folder + file if missing."""
        with self._lock:
            path = self._file(agent_id)
            if not path.exists():
                path.parent.mkdir(parents=True, exist_ok=True)
                payload = {"agent_id": agent_id,
                           "created": now_iso(), "updated": now_iso(),
                           "entries": []}
                atomic_write(path, json.dumps(payload, ensure_ascii=False,
                                              indent=1))
            return path

    # ── write (through the IPP node) ─────────────────────────────────────
    def append(self, agent_id: str, kind: str,
               goal_id: str = "", task_id: str = "", text: str = "",
               **extra: Any) -> dict:
        """Append one entry to the agent's memory file.

        ``kind`` ∈ message | received | instruction | task_started |
        task_completed | task_failed | reply | system.
        ``extra`` carries structured fields (to, from, tokens, status, tags)
        — text fields are capped to keep the file lean.
        """
        if not agent_id or not kind:
            from IPP_Social.errors import SocialError
            raise SocialError("agent memory append requires agent_id + kind",
                              code="bad_request")
        with self._lock:
            path = self.ensure(agent_id)
            try:
                payload = json.loads(read_text(path))
            except Exception:  # noqa: BLE001 — corrupt/partial file: reset
                payload = {"agent_id": agent_id,
                           "created": now_iso(), "updated": now_iso(),
                           "entries": []}
            entries = payload.setdefault("entries", [])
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
            entries.append(entry)
            if len(entries) > ENTRY_CAP:
                del entries[:len(entries) - ENTRY_CAP]
            payload["updated"] = now_iso()
            atomic_write(path, json.dumps(payload, ensure_ascii=False,
                                          indent=1))
            return {"ok": True, "agent_id": agent_id,
                    "entry_count": len(entries), "kind": kind}

    # ── reads ────────────────────────────────────────────────────────────
    def read(self, agent_id: str) -> dict:
        """Full agent memory {agent_id, created, updated, entries}."""
        path = self._file(agent_id)
        if not path.exists():
            return {"agent_id": agent_id, "created": "", "updated": "",
                    "entries": []}
        try:
            return json.loads(read_text(path))
        except Exception:  # noqa: BLE001
            return {"agent_id": agent_id, "created": "", "updated": "",
                    "entries": []}

    def entries(self, agent_id: str, limit: Optional[int] = None) -> list[dict]:
        evs = self.read(agent_id).get("entries", [])
        return list(evs[-limit:]) if limit else evs

    def memory_excerpt(self, agent_id: str, limit: int = 6) -> str:
        """Compact [MY MEMORY] text injected into this agent's instruction.

        The agent's OWN latest activity (messages, received, tasks) so it
        remembers what it has said and done across goals.
        """
        entries = self.read(agent_id).get("entries", [])
        if not entries:
            return ""
        lines = [f"[MY MEMORY {agent_id}] my recent activity:"]
        for e in entries[-limit:]:
            what = e.get("text") or e.get("answer") or e.get("error") or ""
            what = " ".join(what.split())
            if len(what) > 150:
                what = what[:147] + "…"
            ctx = e.get("goal_id") or ""
            lines.append(f"  {e.get('ts', '')[:19]} {e.get('kind')}"
                         f"{' [' + ctx + ']' if ctx else ''}"
                         f"{' -> ' + str(e.get('to')) if e.get('to') else ''}"
                         f"{' <- ' + str(e.get('from')) if e.get('from') else ''}: {what}")
        return "\n".join(lines)

    def delete(self, agent_id: str) -> None:
        with self._lock:
            folder = self.root / _safe(agent_id)
            if folder.exists():
                import shutil
                shutil.rmtree(folder, ignore_errors=True)

    def has(self, agent_id: str) -> bool:
        return self._file(agent_id).exists()
