# Product requirements

## Vision
- Original desktop shell and application suite; no KDE or GNOME shell dependency.
- Efficient liquid-glass materials, polished animations, original icons.
- Cohesive settings, launcher, dock, notifications, files app, and writing app.
- Use Linux, existing drivers, graphics/protocol libraries, and document libraries.
- Build one shared native UI library for consistent appearance and interactions.
- Support keyboard navigation, readable contrast, reduced motion, and opaque mode.
- First target this machine; distribution and broader hardware support come later.

## Development
- Inspect hardware and existing tools before choosing the stack.
- Document architecture choices, dependency versions, and license obligations.
- Develop in a nested desktop session or VM.
- Make routine reversible project decisions autonomously.
- Ask only about consequential ambiguity, credentials, spending, or host changes.
- Preserve user settings and customized profiles across upgrades.
- Use meaningful builds and tests; never label untested features as working.
- Commit coherent, verified changes. Once the source is connected to the owner's **private** GitHub repository
  (owner's decision, 2026-11-29; docs/SOURCE_SYNC.md), every commit is sent there automatically. Publish nowhere
  else, never make it public, and never commit secrets or personal files.
- Update STATUS.md after every completed objective and before long operations.
- Record the exact next command or task needed to resume.
- Preserve existing work; inspect changes before editing.

## Screenshots and release evidence
- Capture actual running software after each completed visible objective,
  significant UI build, milestone, and release.
- For builds without visible changes, record that fact and reference the
  latest applicable screenshots instead of producing duplicate images.
- Store evidence under artifacts/releases/<UTC-timestamp>-<short-name>/.
- Include screenshots, build/test logs, and a release-notes.md file.
- Release notes must identify the Git revision, tested environment, viewport,
  completed features, checks, known defects, and screenshot filenames.
- Capture the desktop overview and relevant app windows or interaction states.
- Record animation clips when motion is important and capture is available.
- Inspect screenshots and fix clipping, spacing, contrast, and rendering defects.
- Capture only the nested test session or VM, excluding unrelated personal windows.
- Never substitute mockups for screenshots of the actual build.
- If capture is unavailable, record the blocker rather than claim visual verification.
- Keep artifacts/INDEX.md as a chronological evidence index.
- Preserve milestone/release evidence. Ask before deleting historical evidence.
- Keep large generated artifacts outside Git; track documentation and the index.
- Select capture tools appropriate to the actual display backend.

## Model budget and pacing
- Total external spending ceiling: $200, including subscriptions.
- Use subscription authentication. Do not enable paid overages or billable API keys.
- Use Sonnet by default. Ask before switching to a more expensive model.
- Default to one active agent.
- Maximum two active agents total, including the lead.
- Use a teammate only for bounded, independent work with clear file ownership.
- Use separate Git worktrees for concurrent code edits.
- Shut down teammates when their assigned task is complete.
- No nested teams, idle worker swarms, repeated status messages, or duplicate research.
- Read targeted files and log excerpts instead of repeatedly loading the repository.
- Let builds/tests finish locally without frequent model-driven polling.
- Avoid unnecessary rebuilds, repeated screenshots, and repeated tests.

## Checkpoints, cooldowns, and limits
- Break work into small objectives that can be verified independently.
- Update STATUS.md before starting each objective and after completing it.
- Aim to checkpoint at least every 15 minutes of active development.
- After each objective, allow a 60-second shell cooldown before starting another.
  This is a conservative starting policy, not a guarantee against quota limits.
- Use actual supported usage/reset information when available.
- Do not invent remaining quota or assume elapsed time equals token consumption.
- Stop launching new objectives when a reported allowance is near exhaustion.
- At a reported usage limit, honor the reset time; do not retry repeatedly,
  switch accounts, purchase credits, or bypass limits.
- Checkpoints must be frequent because a hard limit may prevent a final update.
- After three unsuccessful repair attempts, record the blocker and choose
  independent work if available.
- Do not use endless loops that repeatedly invoke the model.

## Future unattended supervisor
- A supervisor is a separate deliverable, not assumed to exist.
- Before implementing it, verify currently supported Claude Code interfaces.
- It must have an explicit enable switch and bounded daily work windows.
- It must checkpoint tasks, apply cooldowns, cap retries, and prevent overlapping runs.
- It must distinguish quota exhaustion from auth, build, and network failures.
- It must honor supported reset information and stop on unknown errors.
- It must not scrape credentials, private endpoints, or automate account rotation.
- Do not claim automatic resumption until it has been tested.
- Document limitations of interactive teams and session resumption.

## Host boundaries
- Do not change the host bootloader, login manager, firmware, desktop settings,
  existing projects, or personal files.
- Ask before privileged host changes or installing additional system packages.

## First milestone
A real, runnable nested desktop demonstration with:
- Shared glass controls and design tokens.
- Launcher and dock.
- Windows that open, move, resize, and close.
- One settings page that persists its values.
- One small application using the shared components.
- Repeatable build/run instructions.
- Actual screenshots, meaningful checks, and measured rendering performance.
