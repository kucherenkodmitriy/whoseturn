# Working rules for WhoseTurn

The design and all decisions live in `docs/DESIGN.md`. Ideas outside the MVP go in `docs/LATER.md`.

## Iterations

- Work in small atomic steps: one idea each, roughly 150 changed lines at most, not counting lockfiles. If a step is bigger, split it first.
- Every step compiles and passes all tests.
- Never run `git add`, `commit`, `stash`, `reset` or `push`. The owner reviews and commits by hand.
- After each step, stop and report: what changed, which file to read first, how to check it, what could break and how it would show in the logs, and a one-line commit message. Ten lines at most.
- Wait until the owner says "next". Check `git status` before starting. If the last step isn't committed, say so and wait.

## Comments

- Few comments. Prefer clear names and small functions.
- Keep each comment short: one line where possible, two at most.
- Comment only what the code can't show: why a lock is needed, why the order matters, a PostgreSQL behavior that would surprise a reader.
- No comments that repeat the code, no banners, no step numbers.
- Longer explanations go in `docs/` or in the message to the owner.

## Teaching

- The owner is learning logging and debugging of concurrent systems. Explain the why.
- Leave the parts marked for the owner in `docs/DESIGN.md` undone (for example, instrumenting the complete flow).
- Lab hints and solutions stay in spoiler files and are never revealed in chat.
