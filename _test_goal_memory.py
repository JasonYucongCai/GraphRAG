"""Smoke test: goal-scoped per-agent memory + agent-folder mirroring.

Run:  python _test_goal_memory.py
"""
import json
import shutil
import sys
import tempfile
from pathlib import Path

from IPP_Social.social_node import build_components, social_node
from IPP.IPP_registry import GraphContext

tmp = Path(tempfile.mkdtemp(prefix="ipp_social_mem_"))
db = tmp / "social_database"
agents_root = tmp / "ManyAgents"

comps = build_components(db_root=db)
# point goal memory at our throwaway ManyAgents root
comps["goal_memory"].agents_root = agents_root

ctx = GraphContext()
node = social_node(comps, context=ctx)

fails = []


def check(name, cond):
    print(("PASS " if cond else "FAIL ") + name)
    if not cond:
        fails.append(name)


# ── 1. append to a GOAL creates goals/<g>/history/memory/<agent>/memory.json
r = node.invoke("memory", {"op": "append", "agent_id": "Codex_01_Alice",
                           "goal_id": "demo-goal", "kind": "task_started",
                           "text": "hello task"}).payload
check("goal append ok", r.get("ok"))
goal_file = db / "goals" / "demo-goal" / "history" / "memory" / \
    "Codex_01_Alice" / "memory.json"
check("goal-scoped file exists", goal_file.exists())

# ── 2. mirror created in the agent's OWN chat_history folder
local_file = agents_root / "Codex_01_Alice" / "chat_history" / \
    "demo-goal" / "memory.json"
check("agent-local mirror exists", local_file.exists())
check("mirror has the entry",
      len(json.loads(local_file.read_text(encoding="utf-8"))
          .get("entries", [])) == 1)

# ── 3. global append (no goal) goes to memory/<agent>/memory.json
r = node.invoke("memory", {"op": "append", "agent_id": "Codex_01_Alice",
                           "kind": "message", "text": "board hello"}).payload
check("global append ok", r.get("ok"))
check("global file exists",
      (db / "memory" / "Codex_01_Alice" / "memory.json").exists())

# ── 4. read merged: goal + local + global all present
r = node.invoke("memory", {"op": "read", "agent_id": "Codex_01_Alice",
                           "goal_id": "demo-goal"}).payload
entries = r.get("memory", {}).get("entries", [])
kinds = {e["kind"] for e in entries}
check("merged read has both kinds", kinds == {"task_started", "message"})

# ── 5. excerpt includes both layers
r = node.invoke("memory", {"op": "excerpt", "agent_id": "Codex_01_Alice",
                           "goal_id": "demo-goal", "limit": 6}).payload
ex = r.get("excerpt", "")
check("excerpt mentions goal entry", "hello task" in ex)
check("excerpt mentions global entry", "board hello" in ex)

# ── 6. pull copies into chat_history/global + <goal_id> (folder form)
r = node.invoke("memory", {"op": "pull", "agent_id": "Codex_01_Alice",
                           "goal_id": "demo-goal"}).payload
copied = set(r.get("copied", []))
check("pull copied global+goal",
      copied == {"global.json", "demo-goal.json"})
gpull = agents_root / "Codex_01_Alice" / "chat_history" / "global" / "memory.json"
check("pulled global has message entry",
      any(e.get("text") == "board hello"
          for e in json.loads(gpull.read_text(encoding="utf-8"))
          .get("entries", [])))

# ── 7. push merges local-only writes back into the db
local_payload = json.loads(local_file.read_text(encoding="utf-8"))
local_payload["entries"].append(
    {"ts": "2030-01-01T00:00:00", "kind": "note", "text": "offline note"})
local_file.write_text(json.dumps(local_payload, ensure_ascii=False),
                      encoding="utf-8")
r = node.invoke("memory", {"op": "push", "agent_id": "Codex_01_Alice",
                           "goal_id": "demo-goal"}).payload
check("push merged 1 entry", r.get("merged") == 1)
db_entries = json.loads(goal_file.read_text(encoding="utf-8"))["entries"]
check("pushed note landed in db",
      any(e.get("text") == "offline note" for e in db_entries))

# ── 8. sync_status
r = node.invoke("memory", {"op": "sync_status",
                           "agent_id": "Codex_01_Alice",
                           "goal_id": "demo-goal"}).payload
check("sync_status ok", r.get("ok") and r.get("db_entries") >= 2)

# ── 9. stray graph kwarg is tolerated (regression for issue #3)
r = node.invoke("memory", {"op": "append", "agent_id": "Codex_02_Catherine",
                           "goal_id": "demo-goal", "kind": "note",
                           "text": "with graph kwarg",
                           "graph": object()}).payload
check("graph kwarg tolerated", r.get("ok"))

# ── 10. second agent isolated
r = node.invoke("memory", {"op": "read", "agent_id": "Codex_03_Elena",
                           "goal_id": "demo-goal"}).payload
check("other agent empty", not r.get("memory", {}).get("entries"))

shutil.rmtree(tmp, ignore_errors=True)
print()
if fails:
    print(f"{len(fails)} FAILURES: {fails}")
    sys.exit(1)
print("ALL MEMORY CHECKS PASSED")
