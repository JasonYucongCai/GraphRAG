"""
IPP_Social.IPP_object — the IPP Objects (Ω_k) of the social node.

Eleven channels in one unified node. Every handler is self-contained with
all its logic inline. Handlers resolve their dependencies from bindings
(dataset, tasks, chat, events, push, a2a_ctx, swarm, settings) which are
bound by Γ (the Constructor) into the GraphContext before construction.

Social layer channels (6):
  card, profile, tasks, chat_board, events, a2a

Portal layer channels (5):
  discover, command, monitor, swarm, settings
"""
from __future__ import annotations

from typing import Any

from IPP_Social.errors import DuplicateAgent, SocialError
from ManyAgents.agent_management.agent_card import AgentCard
from ManyAgents.agent_management.capacity import Capacity
from ManyAgents.agent_management.constraints import Constraints
from ManyAgents.agent_management.random_property import RandomProperty


# ═══════════════════════════════════════════════════════════════════════════
# card — agent registration / discovery / comments
# ═══════════════════════════════════════════════════════════════════════════
def make_card_handler(bindings: dict):
    dataset = bindings["dataset"]
    events = bindings["events"]

    def _emit(type_, agent_id="", payload=None):
        events.append(type_, agent_id, payload)

    def handler(payload: dict, context: dict) -> dict:
        try:
            op = payload.get("op")
            if op == "register":
                agent_id = payload.get("agent_id", "")
                if not agent_id:
                    raise SocialError("register requires agent_id", code="bad_request")
                if dataset.load_card(agent_id) is not None and not payload.get("overwrite"):
                    raise DuplicateAgent(f"agent {agent_id!r} already registered", agent_id=agent_id)
                card = AgentCard(
                    agent_id=agent_id, name=payload.get("name", agent_id),
                    capacity=Capacity.from_dict(payload.get("capacity")),
                    random_property=RandomProperty.from_dict(payload.get("random_property")),
                    constraints=Constraints.from_dict(payload.get("constraints")),
                    bio=payload.get("bio", ""))
                card.vcl.append(f"{card.created}: registered")
                dataset.save_card(card)
                _emit("agent_joined", agent_id, {"name": card.name})
                return {"ok": True, "card": card.to_dict()}
            if op == "get":
                card = dataset.load_card(payload.get("agent_id", ""))
                if card is None:
                    raise SocialError(f"unknown agent {payload.get('agent_id')!r}", code="unknown_agent")
                return {"ok": True, "card": card.to_dict()}
            if op == "list":
                cards = sorted(dataset.list_cards(), key=lambda c: c.agent_id.lower())
                return {"ok": True, "cards": [c.to_dict() for c in cards]}
            if op == "comment":
                target = payload.get("target_agent_id", "")
                card = dataset.load_card(target)
                if card is None:
                    raise SocialError(f"unknown agent {target!r}", code="unknown_agent", agent_id=target)
                text = payload.get("text", "")
                if not text:
                    raise SocialError("comment requires text", code="bad_request")
                card.add_comment(payload.get("author_id", ""), text)
                dataset.save_card(card)
                _emit("card_commented", target, {"author_id": payload.get("author_id", ""), "comment": text[:200]})
                return {"ok": True, "card": card.to_dict()}
            raise SocialError(f"unknown card op {op!r}", code="bad_request")
        except SocialError as exc:
            return exc.as_payload()
    return handler


# ═══════════════════════════════════════════════════════════════════════════
# profile — read/update the three agent properties
# ═══════════════════════════════════════════════════════════════════════════
def make_profile_handler(bindings: dict):
    dataset = bindings["dataset"]
    events = bindings["events"]

    def _emit(type_, agent_id="", payload=None):
        events.append(type_, agent_id, payload)

    def handler(payload: dict, context: dict) -> dict:
        try:
            op = payload.get("op")
            agent_id = payload.get("agent_id", "")
            card = dataset.load_card(agent_id)
            if card is None:
                raise SocialError(f"unknown agent {agent_id!r}", code="unknown_agent", agent_id=agent_id)
            if op == "get":
                return {"ok": True, "agent_id": card.agent_id,
                        "capacity": card.capacity.to_dict(),
                        "random_property": card.random_property.to_dict(),
                        "constraints": card.constraints.to_dict(),
                        "status": card.status, "updated": card.updated}
            if op == "update_constraints":
                req = payload.get("constraints") or {}
                new_c = card.constraints.apply_update(agent_id, req.get("position"), req.get("resources"))
                card.constraints = new_c
                card.bump("constraints updated")
                dataset.save_card(card)
                _emit("constraints_updated", agent_id, {"position": new_c.position, "resources": new_c.resources, "version": new_c.version})
                return {"ok": True, "constraints": new_c.to_dict(), "version": new_c.version}
            raise SocialError(f"unknown profile op {op!r}", code="bad_request")
        except SocialError as exc:
            return exc.as_payload()
    return handler


# ═══════════════════════════════════════════════════════════════════════════
# tasks — shared goal folders + individual task Markdown files
# ═══════════════════════════════════════════════════════════════════════════
def make_tasks_handler(bindings: dict):
    tasks_mgr = bindings["tasks"]
    events = bindings["events"]

    def _emit(type_, agent_id="", payload=None):
        events.append(type_, agent_id, payload)

    def handler(payload: dict, context: dict) -> dict:
        try:
            op = payload.get("op")
            if op == "create_goal":
                goal = tasks_mgr.create_goal(title=payload.get("title", ""), description=payload.get("description", ""),
                                             owner_agent_id=payload.get("owner_agent_id", ""), goal_id=payload.get("goal_id"))
                _emit("goal_created", goal.owner_agent_id, {"goal_id": goal.goal_id, "title": goal.title})
                try:
                    bindings["history"].append(
                        goal.goal_id, "goal_created",
                        agent_id=payload.get("owner_agent_id", "portal"),
                        text=goal.title[:200])
                except Exception:  # noqa: BLE001 — non-fatal
                    pass
                return {"ok": True, "goal": goal.to_meta()}
            if op == "list_goals":
                goals = []
                for g in sorted(tasks_mgr.list_goals(), key=lambda g: g.goal_id):
                    meta = g.to_meta(); meta["task_count"] = len(tasks_mgr.list_tasks(g.goal_id)); goals.append(meta)
                return {"ok": True, "goals": goals}
            if op == "get_goal":
                goal = tasks_mgr.get_goal(payload.get("goal_id", ""))
                out = goal.to_meta(); out["tasks"] = [t.to_meta() for t in tasks_mgr.list_tasks(goal.goal_id)]
                return {"ok": True, "goal": out}
            if op == "delete_goal":
                gid = payload.get("goal_id", ""); tasks_mgr.delete_goal(gid)
                _emit("goal_deleted", "portal", {"goal_id": gid}); return {"ok": True, "deleted": gid}
            if op == "create_task":
                task = tasks_mgr.create_task(goal_id=payload.get("goal_id", ""), title=payload.get("title", ""),
                                             description=payload.get("description", ""), assignee_agent_id=payload.get("assignee_agent_id", ""),
                                             task_id=payload.get("task_id"), author_agent_id=payload.get("author_agent_id", ""),
                                             depends_on=payload.get("depends_on"), status=payload.get("status", "submitted"))
                _emit("task_created", payload.get("author_agent_id", ""), {"goal_id": task.goal_id, "task_id": task.task_id, "title": task.title, "status": task.status})
                return {"ok": True, "task": task.to_meta()}
            if op == "update_task":
                goal_id = payload.get("goal_id", ""); task = tasks_mgr.update_task(
                    goal_id=goal_id, task_id=payload.get("task_id", ""), agent_id=payload.get("author_agent_id", ""),
                    status=payload.get("status"), note=payload.get("note"), assignee=payload.get("assignee_agent_id"))
                goal = tasks_mgr.get_goal(goal_id)
                if goal is not None: goal.bump(); tasks_mgr.goals.save(goal)
                _emit("task_updated", payload.get("author_agent_id", ""), {"goal_id": goal_id, "task_id": task.task_id, "status": task.status})
                return {"ok": True, "task": task.to_meta()}
            if op == "get_task":
                task = tasks_mgr.get_task(payload.get("goal_id", ""), payload.get("task_id", ""))
                return {"ok": True, "task": task.to_meta(), "notes": list(task.notes), "vcl": list(task.vcl)}
            if op == "list_tasks":
                return {"ok": True, "tasks": [t.to_meta() for t in tasks_mgr.list_tasks(payload.get("goal_id", ""), payload.get("status"))]}
            raise SocialError(f"unknown tasks op {op!r}", code="bad_request")
        except SocialError as exc:
            return exc.as_payload()
    return handler


# ═══════════════════════════════════════════════════════════════════════════
# chat_board — global chat board with addressing
# ═══════════════════════════════════════════════════════════════════════════
def make_chat_board_handler(bindings: dict):
    chat = bindings["chat"]
    events = bindings["events"]

    def handler(payload: dict, context: dict) -> dict:
        try:
            clean = {k: v for k, v in payload.items() if v is not None}
            op = clean.get("op")
            if op == "post":
                r = chat.post(author_agent_id=clean.get("author_agent_id", ""), text=clean.get("text", ""),
                              tags=clean.get("tags"), to_agent_id=clean.get("to_agent_id", ""),
                              goal_id=clean.get("goal_id", ""))
                return {"ok": True, **r}
            if op == "get":
                return {"ok": True, "messages": [m.to_dict() for m in chat.get(clean.get("limit"))]}
            if op == "get_since":
                return {"ok": True, "messages": [m.to_dict() for m in chat.get_since(int(clean.get("after_id", 0) or 0))]}
            if op == "clear":
                r = chat.clear(scope=clean.get("scope", "all")); events.append("chat_cleared", "", r)
                return {"ok": True, **r}
            raise SocialError(f"unknown chat_board op {op!r}", code="bad_request")
        except SocialError as exc:
            return exc.as_payload()
    return handler


# ═══════════════════════════════════════════════════════════════════════════
# history — per-goal chat/change memory (history/goal.json)
# ═══════════════════════════════════════════════════════════════════════════
def make_history_handler(bindings: dict):
    history = bindings["history"]

    def handler(payload: dict, context: dict) -> dict:
        try:
            clean = {k: v for k, v in payload.items() if v is not None}
            op = clean.get("op")
            goal_id = clean.get("goal_id", "")
            if op == "append":
                r = history.append(
                    goal_id=goal_id, kind=clean.get("kind", ""),
                    agent_id=clean.get("agent_id", ""),
                    task_id=clean.get("task_id", ""),
                    text=clean.get("text", ""),
                    **{k: v for k, v in clean.items()
                       if k not in ("op", "goal_id", "kind", "agent_id",
                                    "task_id", "text", "graph", "encoder",
                                    "limit")})
                return {"ok": True, **r}
            if op == "read":
                return {"ok": True, "memory": history.read(goal_id)}
            if op == "events":
                return {"ok": True,
                        "events": history.events(goal_id, clean.get("limit"))}
            if op == "agent":
                return {"ok": True, "events": history.agent_events(
                    goal_id, clean.get("agent_id", ""), clean.get("limit"))}
            if op == "excerpt":
                return {"ok": True, "excerpt": history.memory_excerpt(
                    goal_id, clean.get("agent_id", ""),
                    int(clean.get("limit", 8) or 8))}
            if op == "clear":
                r = history.append(goal_id, "system", agent_id="portal",
                                   text="goal history cleared by portal")
                return {"ok": True, **r}
            raise SocialError(f"unknown history op {op!r}",
                              code="bad_request")
        except SocialError as exc:
            return exc.as_payload()
    return handler


# ═══════════════════════════════════════════════════════════════════════════
# memory — per-agent memory: GOAL-SCOPED + global, mirrored into the
#          agent's own ManyAgents/<id>/chat_history folder
# ═══════════════════════════════════════════════════════════════════════════
def make_memory_handler(bindings: dict):
    memory = bindings["goal_memory"]   # GoalAgentMemory (goal-scoped + sync)

    def handler(payload: dict, context: dict) -> dict:
        try:
            clean = {k: v for k, v in payload.items() if v is not None}
            op = clean.get("op")
            agent_id = clean.get("agent_id", "")
            goal_id = clean.get("goal_id", "")
            if op == "append":
                r = memory.append(
                    agent_id=agent_id, kind=clean.get("kind", ""),
                    goal_id=goal_id,
                    task_id=clean.get("task_id", ""),
                    text=clean.get("text", ""),
                    **{k: v for k, v in clean.items()
                       if k not in ("op", "agent_id", "kind", "goal_id",
                                    "task_id", "text", "graph", "encoder",
                                    "limit")})
                return {"ok": True, **r}
            if op == "read":
                return {"ok": True,
                        "memory": memory.read_merged(agent_id, goal_id)}
            if op == "excerpt":
                return {"ok": True, "excerpt": memory.memory_excerpt(
                    agent_id, goal_id, int(clean.get("limit", 6) or 6))}
            if op == "pull":
                # pull db memory INTO the agent's chat_history folder
                return memory.pull_into_agent_folder(agent_id, goal_id)
            if op == "push":
                # push the agent's local chat_history back into the db
                if not goal_id:
                    raise SocialError(
                        "memory push requires goal_id", code="bad_request")
                return memory.push_from_agent_folder(agent_id, goal_id)
            if op == "sync_status":
                return {"ok": True,
                        **memory.sync_status(agent_id, goal_id)}
            if op == "delete":
                memory.delete(agent_id, goal_id)
                return {"ok": True, "deleted": agent_id}
            raise SocialError(f"unknown memory op {op!r}", code="bad_request")
        except SocialError as exc:
            return exc.as_payload()
    return handler


# ═══════════════════════════════════════════════════════════════════════════
# events — streaming event bus (buffered or live)
# ═══════════════════════════════════════════════════════════════════════════
def make_events_handler(bindings: dict):
    events = bindings["events"]

    def handler(payload: dict, context: dict) -> Any:
        since = int(payload.get("since", 0) or 0)
        live = bool(payload.get("live", False))
        timeout_s = float(payload.get("timeout_s", 0) or 0)
        if not live:
            ev_list = events.since(since)
            return {"ok": True, "mode": "stream", "live": False,
                    "events": [e.to_dict() for e in ev_list], "cursor": events.last_seq()}
        return events.stream(since=since, timeout_s=timeout_s)
    return handler


# ═══════════════════════════════════════════════════════════════════════════
# a2a — the four formal A2A interaction modes
# ═══════════════════════════════════════════════════════════════════════════
def make_a2a_handler(bindings: dict):
    from IPP_Social.IPP_Social_communication_tools.IPP_Social_a2a_modes import execute_a2a
    ctx = bindings["a2a_ctx"]

    def handler(payload: dict, context: dict) -> Any:
        try:
            return execute_a2a(payload, ctx)
        except SocialError as exc:
            return exc.as_payload()
    return handler


# ═══════════════════════════════════════════════════════════════════════════
# PORTAL LAYER (5 channels)
# ═══════════════════════════════════════════════════════════════════════════

def _top3(capacity: dict) -> list[dict]:
    return [{"dimension": d, "score": round(float(capacity[d]), 1)}
            for d in sorted(capacity, key=capacity.get, reverse=True)[:3]]


# ── discover ────────────────────────────────────────────────────────────────
def make_discover_handler(bindings: dict):
    dataset = bindings["dataset"]
    tasks_mgr = bindings["tasks"]
    swarm = bindings.get("swarm")       # absent in social-only constructions
    chat = bindings["chat"]

    def handler(payload: dict, context: dict) -> dict:
        try:
            op = payload.get("op")
            if op == "agents":
                cards = dataset.list_cards()
                addresses = swarm.agent_addresses()
                out = []
                for card in cards:
                    agent_id = card.agent_id
                    if agent_id in ("user", "portal"):
                        continue
                    addr = addresses.get(agent_id, {})
                    out.append({"agent_id": agent_id, "name": card.name, "bio": card.bio,
                                "status": addr.get("status", "offline"),
                                "engine_node": addr.get("engine_node", ""),
                                "tools_node": addr.get("tools_node", ""),
                                "in_topology": addr.get("in_topology", False),
                                "runs_completed": addr.get("runs_completed", 0),
                                "last_activity": addr.get("last_activity", ""),
                                "capacity_top3": _top3(card.capacity.to_dict())})
                return {"ok": True, "agents": out}
            if op == "goals":
                goals = []
                for g in sorted(tasks_mgr.list_goals(), key=lambda g: g.goal_id):
                    meta = g.to_meta(); meta["task_count"] = len(tasks_mgr.list_tasks(g.goal_id)); goals.append(meta)
                return {"ok": True, "goals": goals}
            if op == "cards":
                cards = sorted(dataset.list_cards(), key=lambda c: c.agent_id.lower())
                return {"ok": True, "cards": [c.to_dict() for c in cards]}
            if op == "status":
                return {"ok": True, "status": swarm.status()}
            if op == "board":
                msgs = chat.get(None)
                return {"ok": True, "messages": [m.to_dict() for m in msgs]}
            if op == "goal_detail":
                goal = tasks_mgr.get_goal(payload.get("goal_id", ""))
                out = goal.to_meta(); out["tasks"] = [t.to_meta() for t in tasks_mgr.list_tasks(goal.goal_id)]
                return {"ok": True, "goal": out}
            raise SocialError(f"unknown discover op {op!r}", code="bad_request")
        except SocialError as exc:
            return exc.as_payload()
    return handler


# ── command ─────────────────────────────────────────────────────────────────
def make_command_handler(bindings: dict):
    tasks_mgr = bindings["tasks"]
    swarm = bindings.get("swarm")       # absent in social-only constructions
    chat = bindings["chat"]

    def handler(payload: dict, context: dict) -> dict:
        try:
            op = payload.get("op")
            if op == "goal":
                goal = tasks_mgr.create_goal(title=payload.get("title", ""), description=payload.get("description", ""))
                try:
                    bindings["history"].append(
                        goal.goal_id, "goal_created",
                        agent_id="portal", text=goal.title[:200])
                except Exception:  # noqa: BLE001 — non-fatal
                    pass
                return {"ok": True, "goal": goal.to_meta()}
            if op == "task":
                task = tasks_mgr.create_task(goal_id=payload.get("goal_id", ""), title=payload.get("title", ""),
                                             description=payload.get("description", ""),
                                             assignee_agent_id=payload.get("agent_id", ""), author_agent_id="portal")
                return {"ok": True, "task": task.to_meta()}
            if op == "instruct":
                res = swarm.instruct(agent_id=payload.get("agent_id", ""),
                                     instruction=payload.get("instruction", ""), goal_id=payload.get("goal_id"))
                gid = (res or {}).get("goal_id") or payload.get("goal_id") or ""
                if gid:
                    try:
                        bindings["history"].append(
                            gid, "user_instruction",
                            agent_id=payload.get("agent_id", ""),
                            text=payload.get("instruction", "")[:300])
                    except Exception:  # noqa: BLE001 — non-fatal
                        pass
                # the agent's OWN memory remembers the user's instruction
                if payload.get("agent_id"):
                    try:
                        bindings["memory"].append(
                            payload.get("agent_id", ""), "instruction",
                            goal_id=gid, text=payload.get("instruction", "")[:300])
                    except Exception:  # noqa: BLE001 — non-fatal
                        pass
                return {"ok": True, **res}
            if op == "board":
                post_payload = {"op": "post", "author_agent_id": payload.get("author_agent_id", ""),
                                "text": payload.get("text", ""), "to_agent_id": payload.get("to_agent_id", ""),
                                "goal_id": payload.get("goal_id", "")}
                tags = payload.get("tags")
                if tags is not None: post_payload["tags"] = tags
                r = chat.post(**{k: v for k, v in post_payload.items() if k != "op"})
                return {"ok": True, **r}
            if op == "goals":
                goals = []
                for g in sorted(tasks_mgr.list_goals(), key=lambda g: g.goal_id):
                    meta = g.to_meta(); meta["task_count"] = len(tasks_mgr.list_tasks(g.goal_id)); goals.append(meta)
                return {"ok": True, "goals": goals}
            if op == "delete_goal":
                tasks_mgr.delete_goal(payload.get("goal_id", ""))
                return {"ok": True, "deleted": payload.get("goal_id", "")}
            if op == "clear_chat":
                r = chat.clear(scope=payload.get("scope", "all"))
                return {"ok": True, **r}
            raise SocialError(f"unknown command op {op!r}", code="bad_request")
        except SocialError as exc:
            return exc.as_payload()
    return handler


# ── monitor ─────────────────────────────────────────────────────────────────
def make_monitor_handler(bindings: dict):
    swarm = bindings.get("swarm")       # absent in social-only constructions

    def handler(payload: dict, context: dict) -> Any:
        if swarm is None:
            return {"ok": False, "error": "not_connected",
                    "message": "swarm not available — run inside the "
                               "Multi Agent platform"}
        since = int(payload.get("since", 0) or 0)
        live = bool(payload.get("live", False))
        timeout_s = float(payload.get("timeout_s", 0) or 0)
        if not live:
            return {"ok": True, "mode": "stream", "live": False,
                    "events": swarm.bus.since(since), "cursor": swarm.bus.last_seq()}
        return swarm.bus.iter_live(since=since, timeout_s=timeout_s)
    return handler


# ── swarm ───────────────────────────────────────────────────────────────────
def make_swarm_handler(bindings: dict):
    swarm = bindings.get("swarm")       # absent in social-only constructions

    def handler(payload: dict, context: dict) -> dict:
        if swarm is None:
            return {"ok": False, "error": "not_connected",
                    "message": "swarm not available — run inside the "
                               "Multi Agent platform"}
        try:
            op = payload.get("op")
            if op == "templates":
                return {"ok": True, "templates": swarm.template_store.list()}
            if op == "template_get":
                return {"ok": True, "template": swarm.template_store.get(payload.get("template_id"))}
            if op == "template_save":
                return {"ok": True, "template": swarm.template_store.save(payload.get("template"))}
            if op == "template_delete":
                swarm.template_store.delete(payload.get("template_id"))
                return {"ok": True}
            if op == "start":
                res = swarm.start(goal_title=payload.get("goal", ""),
                                  instructions=payload.get("instructions", ""),
                                  agent_ids=payload.get("agent_ids"),
                                  goal_id=payload.get("goal_id"),
                                  template_id=payload.get("template_id"))
                gid = (res or {}).get("goal_id") or ""
                if gid:
                    try:
                        bindings["history"].append(
                            gid, "user_instruction",
                            agent_id="portal",
                            text=payload.get("instructions", "")[:300])
                    except Exception:  # noqa: BLE001 — non-fatal
                        pass
                return {"ok": True, **res}
            if op == "stop":
                return swarm.stop()
            if op == "status":
                return {"ok": True, "status": swarm.status()}
            if op == "addresses":
                return {"ok": True, "addresses": swarm.agent_addresses()}
            raise SocialError(f"unknown swarm op {op!r}", code="bad_request")
        except ValueError as exc:
            return {"ok": False, "error": str(exc)}
        except SocialError as exc:
            return exc.as_payload()
    return handler


# ── settings ────────────────────────────────────────────────────────────────
def make_settings_handler(bindings: dict):
    settings = bindings.get("settings")
    swarm = bindings.get("swarm")

    def handler(payload: dict, context: dict) -> dict:
        if settings is None:
            return {"ok": False, "error": "not_connected",
                    "message": "settings not available — run inside the "
                               "Multi Agent platform"}
        try:
            op = payload.get("op")
            if op == "get":
                return {"ok": True, "settings": settings.all()}
            if op == "set":
                updated = settings.update(payload.get("settings") or {})
                if swarm is not None:
                    swarm.apply_settings()
                return {"ok": True, "settings": updated}
            raise SocialError(f"unknown settings op {op!r}", code="bad_request")
        except SocialError as exc:
            return exc.as_payload()
    return handler
