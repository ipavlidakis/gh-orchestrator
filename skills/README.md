# GHOrchestrator project skills

| Skill | Use |
| --- | --- |
| [$development](development/SKILL.md) | Implement a feature or fix a bug |
| [$test](test/SKILL.md) | Verify behavior, investigate test failures, or collect UI evidence |
| [$review](review/SKILL.md) | Review a diff or prepare a PR for handoff |
| [$release](release/SKILL.md) | Prepare or verify a signed DMG and its authorized release |
| [$profile](profile/SKILL.md) | Measure performance or compare candidates |
| [$project-lead](project-lead/SKILL.md) | Coordinate several explicitly requested teams |
| [$team-lead](team-lead/SKILL.md) | Lead one explicitly requested team |
| [$role-planner](role-planner/SKILL.md) | Turn a team brief into an implementation plan |
| [$role-worker](role-worker/SKILL.md) | Implement and verify one team assignment |
| [$role-reviewer](role-reviewer/SKILL.md) | Review a team's plan or candidate |

The tracked directory symlinks in `.agents/skills/` and `.claude/skills/` point to these sources. Start a new session in the checkout to load the skills. Invoke them as `$skill-name` in Codex or `/skill-name` in Claude Code. If an agent cannot follow the symlinks, open the relevant `SKILL.md` under `skills/` directly. Resolve its references from that directory.

Edit the sources here and keep the discovery links relative. Check frontmatter, linked files, and any changed commands. Keep temporary evidence and credentials outside Git.
