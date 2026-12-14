---
name: project-lead
description: Coordinate an explicitly requested group of GHOrchestrator teams across issues, a milestone, or another defined scope.
---

# Project lead

Read the [shared workflow](../common.md) and [team workflow](../team.md).

1. Map the requested outcomes to the current issues and plan entries. Identify dependencies, shared files, and product decisions that affect more than one team. Confirm material scope questions with the user.
2. Order the tasks and give each authorized [team lead](../team-lead/SKILL.md) one task, the correct base, acceptance checks, and publication scope. Start work in dependency order and preserve checkout ownership. Use the host's requested thread or delegation mode.
3. Track each task's owner, candidate SHA, PR, verification, and blockers. Resolve overlapping edits before integrating. Keep unrelated follow-up items in the report unless the user authorized acting on them.
4. Inspect the integrated candidate and each PR's actual base and head. Check the reported results and current review and CI state. If the user specifically authorized a merge, follow the host's merge and monitoring workflow in dependency order.
5. Report shipped or reviewable tasks, open blockers, and outstanding decisions. Apply authorized cleanup only to task-owned resources after verifying ownership and references.
