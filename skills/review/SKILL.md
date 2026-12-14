---
name: review
description: Review a GHOrchestrator branch or pull request for regressions, or prepare a candidate and verification summary for PR handoff.
---

# Review

Read the [shared workflow](../common.md).

1. Identify the actual base, candidate revision, and all changed files. For a stack, compare each layer with its actual parent. Check staged and unstaged work when reviewing a checkout.
2. Read the diff, relevant consumers, deleted-code references, and evidence. Check how errors and cancellations propagate. Check for duplicated state, extra GitHub requests, compatibility with existing settings, and mismatches at the app/package boundary where relevant.
3. For native UI, compare the affected state with the design contract and an existing reference screen. Match size, appearance, data, and interaction. Check whether fixtures exercise the user-visible claim.
4. Report findings in severity order. Give a file and line, the scenario that triggers the problem, and its consequence. Distinguish reproduced behavior from an inference. If no actionable findings remain, describe the evidence and gaps.
5. After a fix, inspect the changed areas and repeat the relevant [checks](../test/SKILL.md). Use independent review only when requested or required by applicable instructions.

For PR handoff, summarize the reason, behavior, checks and their results, and remaining gaps. Publish only within the requested scope. Use the base of the current PR if it exists. For a new standalone PR, verify the default branch. Leave review comments, approvals, and merges to the separately authorized action.
