# Shared workflow

1. Follow the user's request, the active host's instructions, and the repository's [AGENTS.md](../AGENTS.md). Use the host-provided checkout and preserve existing changes.
2. Read the applicable plan and claim one task when the repo workflow requires it. Record decisions before changing behavior and put verification in the task entry at handoff. Collaboration-contract-only edits follow the exception in `AGENTS.md`.
3. Use current source, manifests, tests, and scripts to find the behavior and its owner. Search with `rg` or the host's available code index. Match the toolchain and output layout to the host's requirements. See [macOS checks](test/references/macos-checks.md) for commands.
4. Report the exact candidate, checks run, and coverage gaps. Keep logs, traces, and task screenshots in the host's artifact storage. Remove sensitive account data from evidence before sharing it.
5. Use the host's GitHub integration for authorized PR and CI operations. Verify the base, head, and repository before publishing. Report the PR URL and confirm the remote head matches the checked candidate. Follow host rules for links, watching checks, and handoff.

Use the host's input tool for decisions that need the user and its private input mechanism for missing secrets. Keep credentials and local config values out of logs and Git. A prior approval applies to its original task.

When a task verifies a durable workflow correction, update the matching skill within the authorized scope. Record the condition and the corrected action in the nearest reference. Preserve evidence in the task report.
