# Agent team workflow

Use this workflow for explicitly requested team work. Follow the active host's delegation, checkout, model, and review rules. Pass the role skill, task scope, and expected output in each assignment. Keep the requested provider and model. Report unavailable capabilities to the lead.

| Role | Responsibility |
| --- | --- |
| [Project lead](project-lead/SKILL.md) | Orders work across teams and consolidates delivery |
| [Team lead](team-lead/SKILL.md) | Owns one task's plan, integration, and handoff |
| [Planner](role-planner/SKILL.md) | Reads the affected code and produces a scoped plan |
| [Worker](role-worker/SKILL.md) | Implements one assignment and runs its checks |
| [Reviewer](role-reviewer/SKILL.md) | Reviews a plan or candidate in read-only mode |

Use the user's scope, the actual dependencies, and the host's available slots to schedule work. Keep concurrently edited files and writable build outputs isolated. The lead integrates dependent changes in order and verifies the integrated candidate. Children route decisions and blockers to their lead, who can ask the user through the host's input tool when needed.

Scope any PR publication, merge, issue update, live-account action, or cleanup to the user's authorization. The relevant host mechanisms apply to each operation. Role assignment itself grants no external access or additional permissions.
