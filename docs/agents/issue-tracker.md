# GitHub Issues

Before filing the first issue in a session, check that `gh repo view --json nameWithOwner --jq .nameWithOwner` returns `creolabshq/mayoli`. Confirm any other target with the user before posting.

- For multiline Markdown, pass a quoted heredoc to `--body-file -` so the shell leaves backticks intact.
- Post the explanation with `gh issue comment` before closing. `gh issue close --comment` can skip the comment if the issue is already closed.

**PRs as a request surface: no.**

Before triaging a bare reference like `#42`, check that it identifies an issue.

## Related issues

- Use GitHub sub-issues. If unavailable, add the child to the parent's task list and put `Part of #<parent>` near the top of the child.
- Use native blocking links. If unavailable, start the blocked issue with `Blocked by: #<n>, #<n>`.
- Check both GitHub dependencies and any blockers in the body. Work can start when all are closed.

## Wayfinding operations

The `wayfinder:map` issue's sub-issues or fallback task list define map order. Take the requested ticket or the first open, unassigned, unblocked child. Assign it to `@me` before starting so other sessions skip it.

Post the answer as a comment, close the child, and link it with a one-line summary under `## Decisions so far` on the map.
