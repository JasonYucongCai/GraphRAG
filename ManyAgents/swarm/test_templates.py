from pathlib import Path
from tempfile import TemporaryDirectory
from types import SimpleNamespace
import unittest

from ManyAgents.swarm.swarm import SwarmManager
from ManyAgents.swarm.runtime import AgentRuntime
from ManyAgents.swarm.bus import SwarmBus
from ManyAgents.swarm.templates import TemplateStore, validate_template


class FakeSocial:
    def __init__(self):
        self.calls = []

    def invoke(self, channel, payload):
        self.calls.append((channel, payload))
        if payload["op"] == "get_goal":
            result = {"ok": True, "goal": {"goal_id": "goal"}}
        elif payload["op"] == "create_task":
            result = {"ok": True, "task": {"task_id": str(len(self.calls))}}
        else:
            result = {"ok": True}
        return SimpleNamespace(payload=result)


class FakeRuntime:
    def __init__(self, agent_id):
        self.agent_id = agent_id
        self.engine = SimpleNamespace(node=SimpleNamespace(node_id=agent_id + "_engine"))
        self.tasks = []
        self.alive = False
        self.pending = 0
        self.status = "idle"
        self.runs_completed = 0
        self.last_activity = ""
        self.current_task = None

    def enqueue(self, task):
        self.tasks.append(task)

    def start(self):
        pass

    def stop(self, cancel_pending=True):
        pass


class TemplateTests(unittest.TestCase):
    def setUp(self):
        self.temp = TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        self.runtimes = {name: FakeRuntime(name) for name in ("A", "B", "C")}
        self.social = FakeSocial()
        self.swarm = SwarmManager(list(self.runtimes.values()), self.social)
        self.swarm.template_store = TemplateStore(set(self.runtimes), Path(self.temp.name))
        self.swarm.attach_topology([(name + "_engine", "chat_stream")
                                    for name in self.runtimes])

    def template(self, edges):
        return {"id": "relay", "name": "Relay", "agents": ["A", "B", "C"],
                "edges": edges, "positions": {"A": {"x": 30, "y": 50}}}

    def test_store_and_reject_invalid_graphs(self):
        saved = self.swarm.template_store.save(self.template([
            {"from": "A", "to": "B"}]))
        self.assertEqual(self.swarm.template_store.get("relay"), saved)
        self.assertEqual(len(self.swarm.template_store.list()), 2)
        with self.assertRaisesRegex(ValueError, "acyclic"):
            validate_template(self.template([
                {"from": "A", "to": "B"}, {"from": "B", "to": "A"}]),
                set(self.runtimes))
        with self.assertRaisesRegex(ValueError, "unknown"):
            validate_template({**self.template([]), "agents": ["A", "X"]},
                              set(self.runtimes))
        with self.assertRaises(ValueError):
            self.swarm.template_store.get("../../settings")
        with self.assertRaises(ValueError):
            self.swarm.template_store.delete("parallel")
        with self.assertRaisesRegex(ValueError, "version"):
            validate_template({**self.template([]), "version": 2}, set(self.runtimes))
        with self.assertRaisesRegex(ValueError, "endpoints"):
            validate_template(self.template([{"from": [], "to": "B"}]),
                              set(self.runtimes))

    def test_success_releases_successors_after_completion(self):
        self.swarm.template_store.save(self.template([
            {"from": "A", "to": "B", "trigger": "success"},
            {"from": "B", "to": "C", "trigger": "always"}]))
        result = self.swarm.start("Goal", "Work", goal_id="goal", template_id="relay")
        self.assertEqual(result["initial_agents"], ["A"])
        self.assertFalse(self.runtimes["B"].tasks)
        self.runtimes["A"].tasks[0]["on_complete"]("A", True, "done")
        self.assertEqual(len(self.runtimes["B"].tasks), 1)
        self.runtimes["B"].tasks[0]["on_complete"]("B", True, "done")
        self.assertEqual(len(self.runtimes["C"].tasks), 1)

    def test_failed_trigger_and_skipped_successor(self):
        self.swarm.template_store.save(self.template([
            {"from": "A", "to": "B", "trigger": "success"},
            {"from": "B", "to": "C", "trigger": "failure"}]))
        self.swarm.start("Goal", "Work", goal_id="goal", template_id="relay")
        self.runtimes["A"].tasks[0]["on_complete"]("A", False, "failed")
        self.assertFalse(self.runtimes["B"].tasks)
        self.assertFalse(self.runtimes["C"].tasks)
        self.assertEqual([ev["data"]["status"] for ev in self.swarm.bus.since()
                          if ev["type"] == "workflow_step"],
                         ["failed", "skipped", "skipped"])

    def test_stop_invalidates_pending_successors(self):
        self.swarm.template_store.save(self.template([{"from": "A", "to": "B"}]))
        self.swarm.start("Goal", "Work", goal_id="goal", template_id="relay")
        self.swarm.stop()
        self.runtimes["A"].tasks[0]["on_complete"]("A", True, "late")
        self.assertFalse(self.runtimes["B"].tasks)

    def test_join_and_failure_trigger(self):
        self.swarm.template_store.save(self.template([
            {"from": "A", "to": "C", "trigger": "failure"},
            {"from": "B", "to": "C", "trigger": "always"}]))
        result = self.swarm.start("Goal", "Work", goal_id="goal", template_id="relay")
        self.assertEqual(result["initial_agents"], ["A", "B"])
        self.runtimes["A"].tasks[0]["on_complete"]("A", False, "failed")
        self.assertFalse(self.runtimes["C"].tasks)
        self.runtimes["B"].tasks[0]["on_complete"]("B", True, "done")
        self.assertEqual(len(self.runtimes["C"].tasks), 1)

    def test_invalid_topology_precedes_goal_creation(self):
        self.swarm.template_store.save(self.template([{"from": "A", "to": "B"}]))
        self.swarm.attach_topology([("A_engine", "chat_stream")])
        with self.assertRaisesRegex(ValueError, "outside resolved IPP topology"):
            self.swarm.start("Goal", "Work", goal_id="goal", template_id="relay")
        self.assertEqual(self.social.calls, [])

    def test_manual_team_remains_parallel(self):
        result = self.swarm.start("Goal", "Work", goal_id="goal", agent_ids=["A", "B"])
        self.assertEqual(result["initial_agents"], ["A", "B"])
        self.assertEqual(len(self.runtimes["A"].tasks), 1)
        self.assertEqual(len(self.runtimes["B"].tasks), 1)

    def test_worker_completion_callback_after_guarded_turn(self):
        callbacks = []
        engine = SimpleNamespace(node=SimpleNamespace(
            invoke=lambda channel, payload, context: SimpleNamespace(
                payload={"answer": "done", "tokens": 1})))
        runtime = AgentRuntime("A", engine, SwarmBus(), self.social)
        runtime._process({"task_id": "one", "goal_id": "goal", "text": "Work",
                          "on_complete": lambda *args: callbacks.append(args)})
        self.assertEqual(callbacks[0][:2], ("A", True))

        def fail(channel, payload, context):
            raise RuntimeError("engine failure")

        engine.node.invoke = fail
        runtime._process({"task_id": "two", "goal_id": "goal", "text": "Work",
                          "on_complete": lambda *args: callbacks.append(args)})
        self.assertEqual(callbacks[1][:2], ("A", False))


if __name__ == "__main__":
    unittest.main()