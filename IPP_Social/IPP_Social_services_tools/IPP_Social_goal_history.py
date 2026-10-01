"""
goal_history.history — per-goal chat/change memory (JSON in the goal folder).

Every goal folder gets a ``history/`` subfolder holding ONE JSON file per
goal — ``social_database/goals/<goal_id>/history/goal.json``:

    {
      "goal_id": "...",
      "created": "...",
      "updated": "...",
      "events": [
        {"ts": "...", "kind": "goal_created", "text": "..."},
        {"ts": "...", "kind": "user_instruction", "agent_id": "", "task_id": "", "text": "..."},
        {"ts": "...", "kind": "task_started", "agent_id": "codex_01_alice", "task_id": "...", "text": "..."},
        {"ts": "...", "kind": "task_completed", "agent_id": "...", "task_id": "...", "tokens": 123, "answer": "..."},
        {"ts": "...", "kind": "task_failed",   "agent_id": "...", "task_id": "...", "error": "..."},
        {"ts": "...", "kind": "message", "agent_id": "alice", "to_agent_id": "bob|agents|chat_board", "text": "..."},
        {"ts": "...", "kind": "reply", "agent_id": "bob", "to": "alice", "text": "..."}
      ]
    }

This is the agents' SHARED memory per goal: the swarm runtime appends every
task lifecycle event and every goal-scoped chat message, and injects a
compact ``[GOAL MEMORY]`` excerpt into each agent's instruction so agents
keep track of what changed in the goal (no more stateless turns).

Reads are pure data access; ALL writes flow through the social IPP node's
``history`` channel (guardrail envelope + hash-chained audits), never
directly from agent code.
"""
from __future__ import annotations

import json
import threading
from pathlib import Path
from typing import Any, Optional

from IPP_Social.paths import GOALS_DIR
from IPP_Social.util import atomic_write, now_iso, read_text

# keep the memory file lean: long texts are truncated to this many chars
TEXT_CAP = 400


class GoalHistory:
    """Append-only per-goal event memory (one JSON file per goal, thread-safe)."""

    def __init__(self, goals_root: Path | str | None = None):
        self.goals_root = Path(goals_root) if goals_root else GOALS_DIR
        self._lock = threading.RLock()

    # ── paths ────────────────────────────────────────────────────────────
    def _history_dir(self, goal_id: str) -> Path:
        return self.goals_root / goal_id / "history"

    def _file(self, goal_id: str) -> Path:
        return self._history_dir(goal_id) / "goal.json"

    def ensure(self, goal_id: str) -> Path:
        """Create the history folder + empty goal.json if missing."""
        with self._lock:
            path = self._file(goal_id)
            if not path.exists():
                path.parent.mkdir(parents=True, exist_ok=True)
                payload = {"goal_id": goal_id,
                           "created": now_iso(), "updated": now_iso(),
                           "events": []}
                atomic_write(path, json.dumps(payload, ensure_ascii=False,
                                              indent=1))
            return path

    # ── write (through the IPP node) ─────────────────────────────────────
    def append(self, goal_id: str, kind: str, agent_id: str = "",
               task_id: str = "", text: str = "",
               **extra: Any) -> dict:
        """Append one event to the goal's memory file.

        ``kind`` ∈ goal_created | user_instruction | task_started |
        task_completed | task_failed | message | reply | system.
        ``extra`` carries structured fields (tokens, status, error, tags,
        to, ...) — text fields are capped to keep the file lean.
        """
        if not goal_id or not kind:
            from IPP_Social.errors import SocialError
            raise SocialError("history append requires goal_id + kind",
                              code="bad_request")
        with self._lock:
            path = self.ensure(goal_id)
            try:
                payload = json.loads(read_text(path))
            except Exception:  # noqa: BLE001 — corrupt/partial file: reset
                payload = {"goal_id": goal_id,
                           "created": now_iso(), "updated": now_iso(),
                           "events": []}
            events = payload.setdefault("events", [])
            event: dict[str, Any] = {"ts": now_iso(), "kind": kind}
            if agent_id:
                event["agent_id"] = agent_id
            if task_id:
                event["task_id"] = task_id
            if text:
                event["text"] = text[:TEXT_CAP]
            for key, value in extra.items():
                if value is None:
                    continue
                event[key] = (value[:TEXT_CAP] if isinstance(value, str)
                              else value)
            events.append(event)
            # cap the in-memory log (keep the newest 500 events)
            if len(events) > 500:
                del events[:len(events) - 500]
            payload["updated"] = now_iso()
            atomic_write(path, json.dumps(payload, ensure_ascii=False,
                                          indent=1))
            return {"ok": True, "goal_id": goal_id,
                    "event_count": len(events), "kind": kind}

    # ── reads ────────────────────────────────────────────────────────────
    def read(self, goal_id: str) -> dict:
        """Full goal memory {goal_id, created, updated, events}."""
        path = self._file(goal_id)
        if not path.exists():
            return {"goal_id": goal_id, "created": "", "updated": "",
                    "events": []}
        try:
            return json.loads(read_text(path))
        except Exception:  # noqa: BLE001
            return {"goal_id": goal_id, "created": "", "updated": "",
                    "events": []}

    def events(self, goal_id: str, limit: Optional[int] = None) -> list[dict]:
        """The event log, newest-last; ``limit`` keeps the NEWEST n events."""
        evs = self.read(goal_id).get("events", [])
        return list(evs[-limit:]) if limit else evs

    def agent_events(self, goal_id: str, agent_id: str,
                     limit: Optional[int] = None) -> list[dict]:
        """Only this agent's events (its private view of the goal memory)."""
        evs = [e for e in self.read(goal_id).get("events", [])
               if (e.get("agent_id") or "").lower() == agent_id.lower()
               or (e.get("to") or "").lower() == agent_id.lower()]
        return list(evs[-limit:]) if limit else evs

    def memory_excerpt(self, goal_id: str, agent_id: str = "",
                       limit: int = 8) -> str:
        """Compact [GOAL MEMORY] text injected into an agent's instruction.

        Newest events first; when ``agent_id`` is given the agent's own
        events are listed first (its personal context) followed by the
        recent shared activity.
        """
        mem = self.read(goal_id)
        events = mem.get("events", [])
        if not events:
            return ""
        if agent_id:
            mine = [e for e in events
                    if (e.get("agent_id") or "").lower()
                    == agent_id.lower()]
            others = [e for e in events
                      if (e.get("agent_id") or "").lower()
                      != agent_id.lower()]
            ordered = mine[-limit:] + others[-limit:]
        else:
            ordered = events[-limit:]
        lines = [f"[GOAL MEMORY {goal_id}] latest activity:"]
        for e in ordered:
            who = e.get("agent_id") or (e.get("to") or "system")
            what = e.get("text") or e.get("answer") or e.get("error") or ""
            what = " ".join(what.split())
            if len(what) > 160:
                what = what[:157] + "…"
            lines.append(f"  {e.get('ts', '')[:19]} {e.get('kind')} "
                         f"({who}): {what}")
        return "\n".join(lines)

    def delete(self, goal_id: str) -> None:
        """Remove the history folder (called with goal deletion)."""
        with self._lock:
            folder = self._history_dir(goal_id)
            if folder.exists():
                import shutil
                shutil.rmtree(folder, ignore_errors=True)

    # ── presence helpers ─────────────────────────────────────────────────
    def has(self, goal_id: str) -> bool:
        return self._file(goal_id).exists()
