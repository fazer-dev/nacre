#!/usr/bin/env python3
"""Stand-in for the `claude` CLI, used ONLY by the supervisor tests. Never contacts any service.
Behaviour comes from the FAKE_SCRIPT env var: comma-separated modes consumed one per call
(counter kept in FAKE_COUNTER_FILE); the last mode repeats. Records its argv in FAKE_ARGV_FILE."""
import json
import os
import sys
import time

script = os.environ.get("FAKE_SCRIPT", "ok").split(",")
counter = os.environ["FAKE_COUNTER_FILE"]
n = int(open(counter).read()) if os.path.exists(counter) else 0
open(counter, "w").write(str(n + 1))
mode = script[min(n, len(script) - 1)]
if os.environ.get("FAKE_ARGV_FILE"):
    open(os.environ["FAKE_ARGV_FILE"], "a").write(json.dumps(sys.argv[1:]) + "\n")

if mode == "ok":
    print(json.dumps({"type": "result", "is_error": False, "result": "did some work", "session_id": "sess-123"}))
elif mode == "quota_epoch":
    print("Claude AI usage limit reached|" + os.environ.get("FAKE_RESET_EPOCH", "1900000000"), file=sys.stderr)
    sys.exit(1)
elif mode == "quota_pm":
    print("You've hit your usage limit. Resets at 5pm.", file=sys.stderr)
    sys.exit(1)
elif mode == "quota_noreset":
    print("rate limit exceeded, too many requests", file=sys.stderr)
    sys.exit(1)
elif mode == "auth":
    print("Invalid API key. Please run /login (key sk-ant-SECRETSECRETSECRET)", file=sys.stderr)
    sys.exit(1)
elif mode == "billing":
    print("Credit balance is too low", file=sys.stderr)
    sys.exit(1)
elif mode == "network":
    print("fetch failed: getaddrinfo ENOTFOUND api.example", file=sys.stderr)
    sys.exit(1)
elif mode == "json_error":
    print(json.dumps({"type": "result", "is_error": True, "result": "weird internal glitch"}))
    sys.exit(0)
elif mode == "slow":
    time.sleep(30)
else:  # unknown
    print("something strange happened", file=sys.stderr)
    sys.exit(7)
