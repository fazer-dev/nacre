#!/usr/bin/env python3
"""Bounded continuation supervisor for Claude Code (stdlib only).

Design rules (from PROJECT_REQUIREMENTS.md "Future unattended supervisor"):
  * Disabled unless config "enabled" is true. Each invocation does AT MOST ONE claude run; scheduling is done
    outside (systemd user timer / cron), so this program can never loop on its own.
  * Bounded daily window, max runs per day, minimum cooldown between runs, capped retries.
  * One run at a time (flock). State is checkpointed before and after every run.
  * Failures are classified: quota / auth+billing / network / build / timeout / unknown.
      - quota: wait (until the CLI-reported reset if it can be parsed, else a fixed backoff). No retry before then.
      - auth/billing: HALT. Never retried, never worked around (no account switching, no credit purchase).
      - network: limited retries with exponential backoff, then HALT.
      - build (project's verify command fails after a run): counted; HALT after N consecutive.
      - unknown: HALT. A human must run `reset-halt` after looking.
  * It never reads credentials or private endpoints: it only runs the `claude` CLI.
  * Output kept in logs is truncated and token-redacted.

Commands:  status | run-once [--dry-run] | reset-halt | show-config
Common:    --config FILE  --state-dir DIR  --now ISO8601   (--now is for tests)
Exit codes: 0 ok or nothing to do, 2 bad usage/config, 3 halted by a failure, 4 another run in progress.
"""
import argparse
import datetime as dt
import fcntl
import json
import os
import re
import subprocess
import sys
import time
from pathlib import Path

DEFAULTS = {
    "enabled": False,
    "claude_bin": "claude",
    "model": "sonnet",
    "workdir": ".",
    "prompt_file": "tools/supervisor/continue-prompt.md",
    "use_continue": True,
    "permission_mode": "acceptEdits",
    "window": {"start": "09:00", "end": "17:00", "days": [0, 1, 2, 3, 4]},
    "max_runs_per_day": 4,
    "cooldown_seconds": 300,
    "run_timeout_seconds": 1800,
    "max_network_retries": 2,
    "quota_backoff_minutes": 60,
    "verify_command": ["cargo", "test", "--release"],
    "verify_timeout_seconds": 1800,
    "max_consecutive_failures": 3,
}
MIN_COOLDOWN = 60  # PROJECT_REQUIREMENTS: 60 s shell cooldown between objectives


# ---------------------------------------------------------------- config / state
def load_config(path):
    cfg = json.loads(json.dumps(DEFAULTS))
    if path and Path(path).exists():
        user = json.loads(Path(path).read_text())
        for k, v in user.items():
            if k not in DEFAULTS:
                raise ValueError(f"unknown config key: {k}")
            if isinstance(DEFAULTS[k], dict):
                cfg[k].update(v)
            else:
                cfg[k] = v
    if cfg["cooldown_seconds"] < MIN_COOLDOWN:
        raise ValueError(f"cooldown_seconds must be >= {MIN_COOLDOWN}")
    if cfg["max_runs_per_day"] < 1 or cfg["max_runs_per_day"] > 50:
        raise ValueError("max_runs_per_day must be 1..50")
    if cfg["max_network_retries"] < 0 or cfg["max_network_retries"] > 5:
        raise ValueError("max_network_retries must be 0..5")
    for key in ("start", "end"):
        parse_hhmm(cfg["window"][key])
    return cfg


def parse_hhmm(s):
    h, m = s.split(":")
    return dt.time(int(h), int(m))


def fresh_state():
    return {
        "halted": None,  # {"reason": str, "at": iso}
        "blocked_until": None,  # epoch seconds (quota)
        "reset_known": None,
        "next_allowed": 0,  # epoch seconds (cooldown / retry backoff)
        "runs_today": {"date": None, "count": 0},
        "network_retries": 0,
        "consecutive_failures": 0,
        "last_session_id": None,
        "in_progress": None,
    }


def load_state(d):
    p = d / "state.json"
    if p.exists():
        s = fresh_state()
        s.update(json.loads(p.read_text()))
        return s
    return fresh_state()


def save_state(d, st):
    d.mkdir(parents=True, exist_ok=True)
    tmp = d / "state.json.tmp"
    tmp.write_text(json.dumps(st, indent=2))
    os.replace(tmp, d / "state.json")  # atomic checkpoint


def log_run(d, entry):
    d.mkdir(parents=True, exist_ok=True)
    with open(d / "runs.jsonl", "a") as f:
        f.write(json.dumps(entry) + "\n")


def redact(s, limit=300):
    s = re.sub(r"sk-[A-Za-z0-9_\-]{8,}", "sk-***", s)
    s = re.sub(r"(?i)(bearer\s+)[A-Za-z0-9._\-]{8,}", r"\1***", s)
    s = s.replace("\n", " ").strip()
    return s[:limit]


# ---------------------------------------------------------------- decisions
def decide(cfg, st, now):
    """Return (run: bool, reason: str). Pure function of config, state and time."""
    if not cfg["enabled"]:
        return False, "disabled (set \"enabled\": true in the config to allow runs)"
    if st["halted"]:
        return False, f"halted: {st['halted']['reason']} (fix the cause, then run reset-halt)"
    w = cfg["window"]
    if now.weekday() not in w["days"] or not (parse_hhmm(w["start"]) <= now.time() < parse_hhmm(w["end"])):
        return False, f"outside the work window {w['start']}-{w['end']} on days {w['days']}"
    ts = now.timestamp()
    if st["blocked_until"] and ts < st["blocked_until"]:
        until = dt.datetime.fromtimestamp(st["blocked_until"]).isoformat(timespec="minutes")
        kind = "reported reset" if st["reset_known"] else "fixed backoff, reset time unknown"
        return False, f"quota limit: waiting until {until} ({kind})"
    today = now.date().isoformat()
    runs = st["runs_today"]["count"] if st["runs_today"]["date"] == today else 0
    if runs >= cfg["max_runs_per_day"]:
        return False, f"daily cap reached ({runs}/{cfg['max_runs_per_day']})"
    if ts < st["next_allowed"]:
        wait = int(st["next_allowed"] - ts)
        return False, f"cooldown/backoff: {wait}s remaining"
    return True, "eligible"


# ---------------------------------------------------------------- classification
AUTH = ["not logged in", "please run /login", "invalid api key", "authentication", "unauthorized", "oauth token", "credit balance is too low", "billing", "payment required", "permission denied (publickey)"]
QUOTA = ["usage limit", "rate limit", "limit reached", "quota", "too many requests", "429"]
NETWORK = ["econnreset", "enotfound", "etimedout", "econnrefused", "network error", "connection error", "fetch failed", "getaddrinfo", "temporary failure in name resolution", "503", "502", "overloaded"]


def parse_reset(text, now):
    """Reset time (epoch) if the CLI told us one in a form we can read; else None. Never guesses."""
    m = re.search(r"\|(\d{10})\b", text)  # legacy "usage limit reached|<epoch>"
    if m:
        return float(m.group(1))
    m = re.search(r"resets?\s+(?:at\s+)?(\d{4}-\d{2}-\d{2}T[\d:]+)(Z?)", text, re.I)
    if m:
        t = dt.datetime.fromisoformat(m.group(1))
        return (t.replace(tzinfo=dt.timezone.utc) if m.group(2) else t).timestamp()
    m = re.search(r"resets?\s+(?:at\s+)?(\d{1,2})(?::(\d{2}))?\s*(am|pm)", text, re.I)
    if m:
        h = int(m.group(1)) % 12 + (12 if m.group(3).lower() == "pm" else 0)
        t = now.replace(hour=h, minute=int(m.group(2) or 0), second=0, microsecond=0)
        if t <= now:
            t += dt.timedelta(days=1)
        return t.timestamp()
    return None


def classify(returncode, stdout, stderr, timed_out):
    """-> one of: ok, quota, auth, network, timeout, unknown"""
    if timed_out:
        return "timeout"
    text = (stdout + "\n" + stderr).lower()
    is_error = returncode != 0
    try:
        j = json.loads(stdout)
        if isinstance(j, dict) and j.get("is_error"):
            is_error = True
    except (ValueError, TypeError):
        pass
    if not is_error:
        return "ok"
    for kind, pats in (("auth", AUTH), ("quota", QUOTA), ("network", NETWORK)):
        if any(p in text for p in pats):
            return kind
    return "unknown"


# ---------------------------------------------------------------- one bounded run
def run_once(cfg, state_dir, now, dry_run=False):
    """Returns (exit_code, message)."""
    state_dir.mkdir(parents=True, exist_ok=True)
    with open(state_dir / "lock", "w") as lock:
        try:
            fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
        except BlockingIOError:
            return 4, "another supervisor run is in progress; not starting a second one"
        return _run_locked(cfg, state_dir, now, dry_run)  # lock released when the file closes


def _run_locked(cfg, state_dir, now, dry_run):
    st = load_state(state_dir)
    if st["in_progress"]:
        # a previous run died without finishing (crash/kill): do not assume anything, record and halt for a human
        st["halted"] = {"reason": f"previous run did not finish cleanly ({st['in_progress']})", "at": now.isoformat(timespec="seconds")}
        st["in_progress"] = None
        save_state(state_dir, st)
        return 3, f"halted: {st['halted']['reason']}"
    ok, reason = decide(cfg, st, now)
    if not ok:
        return (3 if st["halted"] else 0), f"no run: {reason}"
    if dry_run:
        return 0, "dry run: a run would start now"

    workdir = Path(cfg["workdir"]).expanduser()
    prompt_path = Path(cfg["prompt_file"])
    if not prompt_path.is_absolute():
        prompt_path = workdir / prompt_path
    if not prompt_path.exists():
        return 2, f"prompt file missing: {prompt_path}"
    prompt = prompt_path.read_text()
    cmd = [cfg["claude_bin"], "-p", prompt, "--model", cfg["model"], "--output-format", "json", "--permission-mode", cfg["permission_mode"]]
    if cfg["use_continue"]:
        cmd.append("--continue")
    today = now.date().isoformat()
    if st["runs_today"]["date"] != today:
        st["runs_today"] = {"date": today, "count": 0}
    st["runs_today"]["count"] += 1
    st["in_progress"] = {"started": now.isoformat(timespec="seconds"), "pid": os.getpid()}
    save_state(state_dir, st)  # checkpoint BEFORE the long operation

    t0 = time.time()
    timed_out = False
    try:
        p = subprocess.run(cmd, cwd=workdir, capture_output=True, text=True, timeout=cfg["run_timeout_seconds"])
        rc, out, err = p.returncode, p.stdout, p.stderr
    except subprocess.TimeoutExpired as e:
        timed_out, rc = True, -1
        out = (e.stdout or b"").decode() if isinstance(e.stdout, bytes) else (e.stdout or "")
        err = (e.stderr or b"").decode() if isinstance(e.stderr, bytes) else (e.stderr or "")
    except FileNotFoundError:
        st["in_progress"] = None
        st["halted"] = {"reason": f"claude executable not found: {cfg['claude_bin']}", "at": now.isoformat(timespec="seconds")}
        save_state(state_dir, st)
        return 3, f"halted: {st['halted']['reason']}"
    kind = classify(rc, out, err, timed_out)
    end_ts = now.timestamp() + (time.time() - t0)  # run end on the caller's clock (deterministic in tests)
    entry = {"at": now.isoformat(timespec="seconds"), "seconds": round(time.time() - t0, 1), "rc": rc, "kind": kind, "snippet": redact(err or out)}
    st["in_progress"] = None
    st["last_run_end"] = end_ts
    msg = kind

    if kind == "ok":
        st["network_retries"] = 0
        st["next_allowed"] = end_ts + cfg["cooldown_seconds"]
        try:
            j = json.loads(out)
            if isinstance(j, dict) and j.get("session_id"):
                st["last_session_id"] = j["session_id"]
        except (ValueError, TypeError):
            pass
        v = cfg["verify_command"]
        if v:
            try:
                vp = subprocess.run(v, cwd=workdir, capture_output=True, text=True, timeout=cfg["verify_timeout_seconds"])
                v_ok = vp.returncode == 0
                entry["verify"] = {"rc": vp.returncode, "tail": redact((vp.stdout + vp.stderr)[-300:])}
            except (subprocess.TimeoutExpired, FileNotFoundError) as e:
                v_ok, entry["verify"] = False, {"error": str(e)[:200]}
            if v_ok:
                st["consecutive_failures"] = 0
            else:
                kind = entry["kind"] = "build"
                st["consecutive_failures"] += 1
                if st["consecutive_failures"] >= cfg["max_consecutive_failures"]:
                    st["halted"] = {"reason": f"{st['consecutive_failures']} consecutive runs left the build/tests failing", "at": now.isoformat(timespec="seconds")}
        msg = kind
    elif kind == "quota":
        reset = parse_reset(out + "\n" + err, now)
        st["reset_known"] = reset is not None
        st["blocked_until"] = reset if reset else end_ts + cfg["quota_backoff_minutes"] * 60
        st["next_allowed"] = st["blocked_until"]
        msg = f"quota; {'reset reported' if reset else 'reset unknown, fixed backoff'}; no retry before {dt.datetime.fromtimestamp(st['blocked_until']).isoformat(timespec='minutes')}"
    elif kind == "auth":
        st["halted"] = {"reason": f"authentication/billing problem: {redact(err or out, 120)}", "at": now.isoformat(timespec="seconds")}
    elif kind == "network":
        st["network_retries"] += 1
        if st["network_retries"] > cfg["max_network_retries"]:
            st["halted"] = {"reason": f"network errors persisted after {cfg['max_network_retries']} retries: {redact(err or out, 120)}", "at": now.isoformat(timespec="seconds")}
        else:
            st["next_allowed"] = end_ts + cfg["cooldown_seconds"] * (2 ** st["network_retries"])
            msg = f"network error, retry {st['network_retries']}/{cfg['max_network_retries']} after backoff"
    elif kind == "timeout":
        st["consecutive_failures"] += 1
        st["next_allowed"] = end_ts + cfg["cooldown_seconds"]
        if st["consecutive_failures"] >= cfg["max_consecutive_failures"]:
            st["halted"] = {"reason": "runs keep timing out", "at": now.isoformat(timespec="seconds")}
    else:  # unknown
        st["halted"] = {"reason": f"unrecognised failure (rc={rc}): {redact(err or out, 120)}", "at": now.isoformat(timespec="seconds")}
    log_run(state_dir, entry)
    save_state(state_dir, st)
    code = 3 if st["halted"] else 0
    return code, msg + (f"; HALTED: {st['halted']['reason']}" if st["halted"] else "")


# ---------------------------------------------------------------- CLI
def main(argv=None):
    ap = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    ap.add_argument("command", choices=["status", "run-once", "reset-halt", "show-config"])
    ap.add_argument("--config", default=os.environ.get("GLASS_SUPERVISOR_CONFIG", str(Path.home() / ".config/glass-desktop/supervisor.json")))
    ap.add_argument("--state-dir", default=os.environ.get("GLASS_SUPERVISOR_STATE", str(Path.home() / ".local/state/glass-desktop/supervisor")))
    ap.add_argument("--now", help="ISO local time override (tests)")
    ap.add_argument("--dry-run", action="store_true")
    a = ap.parse_args(argv)
    try:
        cfg = load_config(a.config)
    except (ValueError, KeyError, json.JSONDecodeError) as e:
        print(f"config error: {e}", file=sys.stderr)
        return 2
    now = dt.datetime.fromisoformat(a.now) if a.now else dt.datetime.now()
    sd = Path(a.state_dir)
    if a.command == "show-config":
        print(json.dumps(cfg, indent=2))
        return 0
    if a.command == "reset-halt":
        st = load_state(sd)
        st.update({"halted": None, "in_progress": None, "network_retries": 0, "consecutive_failures": 0})
        save_state(sd, st)
        print("halt cleared")
        return 0
    if a.command == "status":
        st = load_state(sd)
        ok, reason = decide(cfg, st, now)
        print(json.dumps({"would_run": ok, "reason": reason, "state": st}, indent=2))
        return 0
    code, msg = run_once(cfg, sd, now, a.dry_run)
    print(msg)
    return code


if __name__ == "__main__":
    sys.exit(main())
