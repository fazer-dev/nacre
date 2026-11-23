# Bounded continuation supervisor (roadmap item 7)

**Status: implemented and tested against a fake `claude` only. It has never been run against the real service, so
automatic resumption after a real quota reset is NOT verified.** It is disabled by default and not installed anywhere.

## What it is
`tools/supervisor/glass_supervisor.py` (Python 3, stdlib only). Each invocation performs **at most one** `claude -p` run
and exits; there is no loop inside it. Scheduling is external and optional (a systemd user timer or cron entry that you
create yourself; this repo installs nothing). That design means it cannot spin by itself.

## Verified Claude Code interfaces (claude 2.1.330, from `claude --help`, 2026-11-23)
`-p/--print` (non-interactive), `--output-format json|stream-json|text`, `-c/--continue` (most recent conversation in the
directory), `--resume <id>`, `--session-id <uuid>`, `--model`, `--permission-mode`, `--fallback-model`, `--no-session-persistence`.
Used: `-p`, `--model`, `--output-format json`, `--permission-mode`, `--continue`.
Deliberately NOT used: `--max-budget-usd` (documented as API-billing only; project rule: subscription auth, no billable keys),
`--dangerously-skip-permissions`, any API-key option. There is no `--max-turns` in this version. The JSON result schema and the
exact quota/auth error wording were **not** verified (that would need a real call); the classifier therefore matches text
loosely and treats anything unrecognised as `unknown` => halt.

## Safety rules enforced (and tested in tools/supervisor/test_supervisor.py, 24 tests)
| Rule | Behaviour |
|---|---|
| Explicit enable switch | `"enabled": false` by default; nothing runs until it is set true in `~/.config/glass-desktop/supervisor.json` |
| Bounded work windows | local time window + weekdays; outside it: no run |
| Daily cap, cooldown | `max_runs_per_day` (1..50); `cooldown_seconds` >= 60 enforced at config load |
| No overlap | `flock` on the state dir; second instance exits with code 4 and makes no call |
| Checkpoints | state written atomically BEFORE the run (`in_progress`) and after; a crashed run halts for a human |
| Quota | waits until the CLI-reported reset when parseable (epoch, ISO time, "resets at 5pm"); otherwise a fixed backoff and says "reset time unknown". Never retries early |
| Auth / billing | HALT immediately, never retried; no credit purchase, no account switching |
| Network | capped retries with exponential backoff (60 s, 120 s, ...), then HALT |
| Build | after a successful run, `verify_command` (default `cargo test --release`) must pass; N consecutive failures => HALT |
| Timeout | counted; repeated timeouts => HALT |
| Unknown error | HALT. Only `reset-halt` clears it |
| Privacy | only runs the `claude` CLI; never reads credentials or private endpoints; logs are truncated and token-redacted (`sk-***`) |

## Use
```
cp tools/supervisor/supervisor.example.json ~/.config/glass-desktop/supervisor.json   # edit workdir, then set "enabled": true
python3 tools/supervisor/glass_supervisor.py status        # what it would do now, and why
python3 tools/supervisor/glass_supervisor.py run-once --dry-run
python3 tools/supervisor/glass_supervisor.py run-once      # one bounded run
python3 tools/supervisor/glass_supervisor.py reset-halt    # after you fixed the cause of a halt
```
Exit codes: 0 ok/nothing to do, 2 config error, 3 halted, 4 another run in progress.
Optional timer (NOT installed by us): a systemd user timer running `run-once` every 15 minutes is enough; the program itself decides whether a run is allowed.

## Limitations
- Real-world quota messages may not match the patterns; the safe failure mode is HALT or fixed backoff, never a retry storm.
- `--continue` resumes the most recent conversation in the work directory; if you also use Claude Code interactively there, they share that history.
- Interactive agent teams and session resumption have their own limits (a session cannot be resumed after its process is gone unless it was persisted, and teammates are not restored); this tool does not change that.
- It cannot know your real remaining quota; it never invents one.
