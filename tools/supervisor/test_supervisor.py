import datetime as dt
import fcntl
import json
import os
import re
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
import glass_supervisor as gs  # noqa: E402

NOW = dt.datetime(2026, 11, 23, 10, 0, 0)  # a Monday, local naive time
FAKE = str(HERE / "fake_claude.py")


class Base(unittest.TestCase):
    def setUp(self):
        self.tmp = Path(tempfile.mkdtemp(prefix="sup-test-"))
        self.state = self.tmp / "state"
        (self.tmp / "prompt.md").write_text("continue the work")
        self.counter = self.tmp / "counter"
        self.argv_file = self.tmp / "argv"
        os.environ["FAKE_COUNTER_FILE"] = str(self.counter)
        os.environ["FAKE_ARGV_FILE"] = str(self.argv_file)
        os.environ["FAKE_SCRIPT"] = "ok"
        os.environ.pop("FAKE_RESET_EPOCH", None)

    def cfg(self, **over):
        c = json.loads(json.dumps(gs.DEFAULTS))
        c.update(enabled=True, claude_bin=FAKE, workdir=str(self.tmp), prompt_file="prompt.md", verify_command=["true"], cooldown_seconds=60)
        c["window"] = {"start": "00:00", "end": "23:59", "days": [0, 1, 2, 3, 4, 5, 6]}
        c.update(over)
        return c

    def calls(self):
        return int(self.counter.read_text()) if self.counter.exists() else 0

    def st(self):
        return gs.load_state(self.state)

    def go(self, cfg, at=0, **kw):
        return gs.run_once(cfg, self.state, NOW + dt.timedelta(seconds=at), **kw)


class Decisions(Base):
    def test_disabled_by_default_and_makes_no_call(self):
        cfg = self.cfg(enabled=gs.DEFAULTS["enabled"])
        self.assertIs(gs.DEFAULTS["enabled"], False)
        code, msg = self.go(cfg)
        self.assertEqual((code, self.calls()), (0, 0))
        self.assertIn("disabled", msg)

    def test_outside_window_and_weekend(self):
        cfg = self.cfg(window={"start": "11:00", "end": "12:00", "days": [0]})
        self.assertIn("outside", self.go(cfg)[1])
        cfg = self.cfg(window={"start": "09:00", "end": "17:00", "days": [5, 6]})
        self.assertIn("outside", self.go(cfg)[1])
        self.assertEqual(self.calls(), 0)

    def test_dry_run_calls_nothing(self):
        code, msg = self.go(self.cfg(), dry_run=True)
        self.assertEqual((code, self.calls()), (0, 0))
        self.assertIn("dry run", msg)

    def test_config_validation(self):
        p = self.tmp / "c.json"
        p.write_text(json.dumps({"cooldown_seconds": 10}))
        with self.assertRaises(ValueError):
            gs.load_config(p)
        p.write_text(json.dumps({"surprise": 1}))
        with self.assertRaises(ValueError):
            gs.load_config(p)
        p.write_text(json.dumps({"max_runs_per_day": 500}))
        with self.assertRaises(ValueError):
            gs.load_config(p)


class Runs(Base):
    def test_success_checkpoint_cooldown_and_next_run(self):
        cfg = self.cfg()
        code, msg = self.go(cfg)
        self.assertEqual((code, msg, self.calls()), (0, "ok", 1))
        st = self.st()
        self.assertEqual((st["runs_today"]["count"], st["last_session_id"], st["in_progress"]), (1, "sess-123", None))
        self.assertIn("cooldown", self.go(cfg, at=10)[1])
        self.assertEqual(self.calls(), 1)
        self.assertEqual(self.go(cfg, at=120)[1], "ok")
        self.assertEqual(self.calls(), 2)
        lines = (self.state / "runs.jsonl").read_text().strip().splitlines()
        self.assertEqual(len(lines), 2)

    def test_command_line_is_conservative(self):
        self.go(self.cfg())
        argv = json.loads(self.argv_file.read_text().splitlines()[0])
        self.assertEqual(argv[0], "-p")
        self.assertIn("--continue", argv)
        self.assertEqual(argv[argv.index("--model") + 1], "sonnet")
        self.assertEqual(argv[argv.index("--output-format") + 1], "json")
        self.assertEqual(argv[argv.index("--permission-mode") + 1], "acceptEdits")
        for forbidden in ("--max-budget-usd", "--dangerously-skip-permissions", "--api-key"):
            self.assertNotIn(forbidden, argv)

    def test_daily_cap_then_next_day(self):
        cfg = self.cfg(max_runs_per_day=2)
        self.go(cfg, at=0)
        self.go(cfg, at=200)
        self.assertIn("daily cap", self.go(cfg, at=600)[1])
        self.assertEqual(self.calls(), 2)
        tomorrow = 24 * 3600
        self.assertEqual(self.go(cfg, at=tomorrow)[1], "ok")
        self.assertEqual(self.calls(), 3)

    def test_overlap_is_refused_by_lock(self):
        self.state.mkdir(parents=True)
        held = open(self.state / "lock", "w")
        fcntl.flock(held, fcntl.LOCK_EX)
        code, msg = self.go(self.cfg())
        self.assertEqual((code, self.calls()), (4, 0))
        self.assertIn("in progress", msg)
        held.close()

    def test_crashed_previous_run_halts_for_a_human(self):
        gs.save_state(self.state, {**gs.fresh_state(), "in_progress": {"started": "x", "pid": 1}})
        code, msg = self.go(self.cfg())
        self.assertEqual((code, self.calls()), (3, 0))
        self.assertIn("did not finish", msg)

    def test_missing_claude_binary_halts(self):
        code, msg = self.go(self.cfg(claude_bin="/no/such/claude"))
        self.assertEqual(code, 3)
        self.assertIn("not found", msg)

    def test_timeout_counts_and_eventually_halts(self):
        os.environ["FAKE_SCRIPT"] = "slow"
        cfg = self.cfg(run_timeout_seconds=1, max_consecutive_failures=2)
        self.assertEqual(self.go(cfg, at=0)[0], 0)
        self.assertEqual(self.st()["consecutive_failures"], 1)
        code, msg = self.go(cfg, at=300)
        self.assertEqual(code, 3)
        self.assertIn("timing out", msg)


class Failures(Base):
    def test_quota_with_reported_epoch_waits_exactly_until_reset(self):
        reset = (NOW + dt.timedelta(hours=2)).timestamp()
        os.environ.update(FAKE_SCRIPT="quota_epoch,ok", FAKE_RESET_EPOCH=str(int(reset)))
        cfg = self.cfg()
        code, msg = self.go(cfg)
        self.assertEqual(code, 0)
        st = self.st()
        self.assertTrue(st["reset_known"])
        self.assertEqual(int(st["blocked_until"]), int(reset))
        self.assertIn("quota", self.go(cfg, at=3600)[1])
        self.assertEqual(self.calls(), 1, "must not retry before the reset")
        self.assertEqual(self.go(cfg, at=7201)[1], "ok")
        self.assertEqual(self.calls(), 2)

    def test_quota_reset_time_in_words(self):
        os.environ["FAKE_SCRIPT"] = "quota_pm"
        self.go(self.cfg())
        st = self.st()
        self.assertEqual(dt.datetime.fromtimestamp(st["blocked_until"]), NOW.replace(hour=17))
        self.assertTrue(st["reset_known"])

    def test_quota_without_reset_info_uses_fixed_backoff_and_says_so(self):
        os.environ["FAKE_SCRIPT"] = "quota_noreset"
        cfg = self.cfg(quota_backoff_minutes=45)
        code, msg = self.go(cfg)
        st = self.st()
        self.assertFalse(st["reset_known"])
        self.assertAlmostEqual(st["blocked_until"] - NOW.timestamp(), 45 * 60, delta=5)
        self.assertIn("reset unknown", msg)
        self.assertIn("reset time unknown", self.go(cfg, at=600)[1])
        self.assertEqual(self.calls(), 1)

    def test_auth_halts_forever_and_redacts_secrets(self):
        os.environ["FAKE_SCRIPT"] = "auth"
        cfg = self.cfg()
        code, msg = self.go(cfg)
        self.assertEqual(code, 3)
        self.assertIn("HALTED", msg)
        for later in (400, 4000, 86400 * 3):
            self.assertEqual(self.go(cfg, at=later)[0], 3)
        self.assertEqual(self.calls(), 1, "an auth failure is never retried")
        blob = (self.state / "runs.jsonl").read_text() + (self.state / "state.json").read_text()
        self.assertNotIn("SECRETSECRET", blob)
        self.assertIn("sk-***", blob)

    def test_billing_problem_halts(self):
        os.environ["FAKE_SCRIPT"] = "billing"
        self.assertEqual(self.go(self.cfg())[0], 3)
        self.assertIn("authentication/billing", self.st()["halted"]["reason"])

    def test_reset_halt_is_the_only_way_out(self):
        os.environ["FAKE_SCRIPT"] = "auth,ok"
        cfg_path = self.tmp / "cfg.json"
        cfg_path.write_text(json.dumps(self.cfg()))
        self.go(self.cfg())
        self.assertEqual(self.go(self.cfg(), at=1000)[0], 3)
        rc = gs.main(["reset-halt", "--config", str(cfg_path), "--state-dir", str(self.state)])
        self.assertEqual(rc, 0)
        self.assertEqual(self.go(self.cfg(), at=1000)[1], "ok")

    def test_network_retries_with_backoff_then_halts(self):
        os.environ["FAKE_SCRIPT"] = "network"
        cfg = self.cfg(max_network_retries=2)
        self.assertIn("retry 1/2", self.go(cfg, at=0)[1])
        self.assertIn("cooldown", self.go(cfg, at=30)[1])
        self.assertEqual(self.calls(), 1)
        self.assertIn("retry 2/2", self.go(cfg, at=121)[1])  # backoff was 60*2
        self.assertIn("cooldown", self.go(cfg, at=300)[1])  # next backoff 60*4 = 240 from t=121
        code, msg = self.go(cfg, at=121 + 241)
        self.assertEqual(code, 3)
        self.assertIn("network errors persisted", msg)
        self.assertEqual(self.calls(), 3)

    def test_network_recovers(self):
        os.environ["FAKE_SCRIPT"] = "network,ok"
        cfg = self.cfg()
        self.go(cfg, at=0)
        self.assertEqual(self.go(cfg, at=125)[1], "ok")
        self.assertEqual(self.st()["network_retries"], 0)

    def test_unknown_failure_stops(self):
        os.environ["FAKE_SCRIPT"] = "unknown"
        code, msg = self.go(self.cfg())
        self.assertEqual(code, 3)
        self.assertIn("unrecognised", msg)
        self.assertEqual(self.go(self.cfg(), at=5000)[0], 3)
        self.assertEqual(self.calls(), 1)

    def test_error_reported_in_json_with_exit_zero_is_not_success(self):
        os.environ["FAKE_SCRIPT"] = "json_error"
        self.assertEqual(self.go(self.cfg())[0], 3)

    def test_failing_build_after_a_run_is_counted_then_halts(self):
        cfg = self.cfg(verify_command=["false"], max_consecutive_failures=2)
        self.assertEqual(self.go(cfg, at=0)[1], "build")
        self.assertEqual(self.st()["consecutive_failures"], 1)
        code, msg = self.go(cfg, at=200)
        self.assertEqual(code, 3)
        self.assertIn("consecutive runs left the build/tests failing", msg)


class Safety(Base):
    def test_only_reads_its_own_environment_variables(self):
        src = (HERE / "glass_supervisor.py").read_text()
        keys = re.findall(r'os\.environ(?:\.get)?\(\s*"([^"]+)"', src)
        self.assertTrue(keys)
        self.assertTrue(all(k.startswith("GLASS_SUPERVISOR_") for k in keys), keys)
        code_only = src.split('"""', 2)[2]  # skip the module docstring
        for needle in (".credentials", "keychain", "ANTHROPIC_API_KEY", "/.claude/", "~/.claude", "api_key"):
            self.assertNotIn(needle, code_only, f"supervisor must not touch credentials: {needle}")
        self.assertNotIn("open(Path.home()", code_only)

    def test_cli_status_and_exit_codes(self):
        cfgp = self.tmp / "cfg.json"
        cfgp.write_text(json.dumps({"enabled": True, "workdir": str(self.tmp), "claude_bin": FAKE, "verify_command": []}))
        r = subprocess.run([sys.executable, str(HERE / "glass_supervisor.py"), "status", "--config", str(cfgp), "--state-dir", str(self.state), "--now", "2026-11-23T10:00:00"], capture_output=True, text=True)
        self.assertEqual(r.returncode, 0, r.stderr)
        self.assertTrue(json.loads(r.stdout)["would_run"])
        bad = subprocess.run([sys.executable, str(HERE / "glass_supervisor.py"), "status", "--config", str(self.tmp / "nope.json")], capture_output=True, text=True)
        self.assertEqual(bad.returncode, 0)  # missing config file = defaults (disabled), not an error
        cfgp.write_text(json.dumps({"cooldown_seconds": 5}))
        err = subprocess.run([sys.executable, str(HERE / "glass_supervisor.py"), "status", "--config", str(cfgp)], capture_output=True, text=True)
        self.assertEqual(err.returncode, 2)


if __name__ == "__main__":
    unittest.main(verbosity=2)
