"""Universal smoke test: the project tracker answers and the database is readable."""
import json
import sqlite3
import subprocess
import sys
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "tools" / "project"))

import core  # noqa: E402


class TrackerSmokeTest(unittest.TestCase):
    def test_status_is_machine_readable(self):
        proc = subprocess.run(
            [sys.executable, str(ROOT / "tools/project/cli.py"), "status", "--json"],
            cwd=str(ROOT), text=True, capture_output=True,
        )
        self.assertEqual(proc.returncode, 0, proc.stderr)
        data = json.loads(proc.stdout)
        self.assertNotIn("prd", data)
        self.assertIn("counts", data)


class ReviewGateTest(unittest.TestCase):
    """The finish --force owner override must not waive the review gate (D-119)."""

    def setUp(self):
        self.con = sqlite3.connect(":memory:")
        self.con.row_factory = sqlite3.Row
        core.apply_schema(self.con)
        self.con.execute(
            """INSERT INTO issue(key,title,status_id,ceremony,details_json)
               VALUES('MSW-999','Review gate',(SELECT id FROM status WHERE key='merging'),
                      'standard','{}')"""
        )
        self.con.commit()
        self.issue = core.get_issue(self.con, "MSW-999")

    def tearDown(self):
        self.con.close()

    def test_finish_force_does_not_waive_the_review(self):
        with self.assertRaisesRegex(core.ProjectError, "resolved review"):
            core.assert_done_allowed(
                self.con,
                self.issue,
                evidence="abc123",
                force=True,
                require_merge=False,
                waive_review=False,
            )

    def test_generic_force_can_waive_the_review(self):
        core.assert_done_allowed(
            self.con,
            self.issue,
            evidence="abc123",
            force=True,
            require_merge=False,
        )


class DecisionLogTest(unittest.TestCase):
    """ai-rules/DECISIONS.md is generated from the tracker (D-119)."""

    def test_the_log_is_generated_in_code_order(self):
        self.assertEqual(core.repo_config()["paths"]["decisions"], "ai-rules/DECISIONS.md")
        con = sqlite3.connect(":memory:")
        con.row_factory = sqlite3.Row
        core.apply_schema(con)
        for code in ("D-010", "D-002", "D-100"):
            con.execute("INSERT INTO decision(code,title,decision_md) VALUES(?,?,?)",
                        (code, f"title {code}", "text"))
        con.execute("UPDATE decision SET status='superseded', superseded_by_id="
                    "(SELECT id FROM decision WHERE code='D-010') WHERE code='D-002'")
        text = core.render_decision_log(con)
        con.close()
        self.assertTrue(text.startswith("# Decision log\n\n> GENERATED FILE."))
        self.assertLess(text.index("## D-002"), text.index("## D-010"))
        self.assertLess(text.index("## D-010"), text.index("## D-100"))
        self.assertIn("**Status:** superseded; superseded by D-010.", text)

    def test_the_prd_gate_is_gone(self):
        self.assertNotIn("prd", core.repo_config().get("paths", {}))
        self.assertFalse(hasattr(core, "prd_blockers"))
        self.assertFalse(hasattr(core, "render_prd"))


if __name__ == "__main__":
    unittest.main()
