# WhoseTurn assignment engine: design

Status: decisions made (see the end), build in progress. Working rules are in `CLAUDE.md`.

## Data model

All ids are `bigint` identity columns (D10).

- `assignees`: id, name (unique), capabilities `text[]`, max_active (`CHECK > 0`), available, created_at.
- `work_items`: id, title, required_capabilities `text[]`, status (`CHECK IN ('queued','assigned','completed')`), created_at, completed_at.
- `decisions` (append-only): id, item_id, request_id, strategy, outcome (`assigned` or `unassigned`), chosen_assignee_id (nullable), reason (one sentence from the strategy), required_capabilities (as they were at decision time), candidates `jsonb`, created_at. Each candidate entry holds assignee id, name, capabilities, load, capacity, an `eligible` flag and a list of rejection reasons. An assignee can fail several checks at once, and all of them are stored: `unavailable`, `missing_capabilities: [...]`, `at_capacity`. A trigger rejects UPDATE and DELETE.
- `assignments`: id, item_id, assignee_id, decision_id (`NOT NULL UNIQUE` foreign key), assigned_at, released_at (nullable).
- Capabilities are trimmed, lowercased and deduplicated before they are stored, for assignees and items alike. An item with no required capabilities can go to any assignee.
- `rr_cursor`: one row holding the last assignee chosen by round robin (D5).
- Safety nets: a partial unique index on `assignments(item_id) WHERE released_at IS NULL` gives one active assignee per item. The `decision_id` key gives exactly one decision per assignment. Capacity and capabilities have no database net (D4): only the checker catches those.

## API

- `POST /assignees`, `GET /assignees`, `GET /assignees/{id}`, `PATCH /assignees/{id}`
- `POST /items`, `GET /items/{id}`
- `POST /items/{id}/assign` with an optional body `{"strategy": "round_robin" | "least_loaded"}`; round robin is the default (D9)
- `POST /items/{id}/complete`
- `GET /items/{id}/history`, `GET /items/{id}/explain`
- Every response carries `x-request-id`. Errors are `{"error": {"code", "message"}, "request_id"}`.

## Transaction boundaries

Assign is one transaction at READ COMMITTED:

1. `BEGIN`
2. Take the global lock (span `lock_wait`).
3. Read the item. If it is not `queued`, roll back and return 409.
4. Read all assignees with their active counts.
5. Run the pure strategy function over that snapshot (span `select`). It returns the chosen assignee and the full candidate list with reasons.
6. Insert the decision. If an assignee was chosen, insert the assignment, and set the item to `assigned`. Only the round robin strategy then moves the cursor; an assignment by least loaded leaves it alone.
7. `COMMIT` (span `commit`).

Why READ COMMITTED: each statement sees what was committed before it started, so reads after the lock see the previous holder's writes. At REPEATABLE READ the snapshot is taken by the lock statement itself, before the wait, and the transaction would decide on stale data while holding the lock.

Complete is one transaction: set `released_at`, set the item to `completed`. It takes the global lock, so assign and complete are fully ordered (D2).

An assignee edit that changes capabilities, `max_active` or `available` is one transaction under the global lock (D3), so it cannot land between an assign's read and its write. Assignee and item creation are single statements without the lock.

## Lock and sync point injection

The engine is built from three parts: the pool, a global lock and a sync point. The sync point is a hook between the read and the write of the assign transaction, and does nothing in production.

- The binary has one way to build the engine, and it always uses the advisory lock and the empty sync point. No setting, environment variable or flag can change that.
- Tests build the engine through a second constructor and may pass a lock that does nothing or a sync point that waits on a barrier. That is how the lock-removed proof works (D7, D8).

## Limits of the global lock (documented, not fixed)

- All assigns run one at a time, so throughput is one transaction's duration, whatever the pool size.
- Waiters each hold a pool connection. Enough waiters exhaust the pool and stall unrelated endpoints.
- No timeouts are in scope, so one stuck transaction blocks every assign until it ends.

## Failure cases

- Item or assignee missing: 404. Item not `queued` on assign, or not `assigned` on complete: 409.
- No eligible assignee: 200 with `outcome: "unassigned"`. The decision is stored with no chosen assignee and the item stays `queued` (D6).
- Completing an item twice: 409 on the second call (D15).
- A safety-net constraint fires: 500 and an ERROR log. It means the lock or the logic has a bug, so it is never reported as a normal conflict.
- Client disconnects while waiting for the lock, or while holding it: axum drops the handler and sqlx rolls the transaction back, but not at once. Dropping a sqlx transaction only queues the `ROLLBACK`; it is sent when the connection is next used or returned to the pool. Until then PostgreSQL still sees a waiting or lock-holding session. Two tests cover these cases and record what `pg_stat_activity` and `pg_locks` show for the connection, and `docs/DEBUGGING.md` describes it.
- Client disconnects during `COMMIT`: the commit can still succeed after the caller is gone, so an item can be assigned without the caller knowing. To find out, read `GET /items/{id}/explain` and look for a decision, or search the logs for the request ID: a request span that closes with no status and no "request finished" line was dropped.
- Database unreachable: 503. No retries.
- An assignee edit that lowers `max_active` below the current load, or removes a capability that a held item requires: 409. Setting `available = false` is always allowed; it only affects future assigns (D3).

## Build steps

Each step below is split into atomic iterations as described in `CLAUDE.md`.

1. Repo hygiene: MIT `LICENSE`, `.gitignore`, `README.md`, `docs/DESIGN.md`.
2. Thin slice: migrations, create assignee, create item, assign by round robin, explain, tracing with request ID and the four spans, the invariant checker, and the same-item concurrency test. **Stop and show you.**
3. Remaining assignee endpoints with validation.
4. Least loaded strategy (see Strategies) behind the same trait, with pure unit tests for both.
5. Complete and history, with no instrumentation and a checklist in the code for you. I review your version afterwards.
6. The other two concurrency tests, the proof that they fail every time without the lock, the two disconnect tests, and one concurrency test with more requests than pool connections.
7. `docs/LOGGING.md` and `docs/DEBUGGING.md`.
8. `labs/`: three directories, each with `bug.patch`, `SYMPTOM.md`, `SPOILER-hints.md` and `SPOILER-solution.md`. One command checks that every lab patch still applies to the current code.
9. `docs/LATER.md`, then a fresh-clone run of the documented setup, run and test commands.

## Invariant checker

One function runs against the database and returns every violation it finds. Every concurrency test calls it at the end.

- An item has at most one active assignment.
- An assignee's active assignments never exceed `max_active`. Only active assignments count.
- For an active assignment, the assignee's current capabilities include the item's required capabilities.
- For a completed assignment, the assignee's current capabilities are not checked, because an assignee may drop a capability once the work that needed it is done. The required capabilities are compared with the decision record instead: the chosen candidate's stored capabilities must include them.
- Every assignment has exactly one decision, and every `assigned` decision has exactly one assignment.
- Each assignment names the same item and assignee as its decision.
- Item status matches its assignments: `queued` has none, `assigned` has exactly one active, `completed` has none active and at least one completed.

## Strategies

Both strategies see only assignees that are available, have all required capabilities and have free capacity.

- Round robin: one global rotation. It picks the eligible assignee with the lowest id above the cursor, and wraps to the lowest eligible id when there is none.
- Least loaded: the lowest share of capacity in use, `active / max_active`. Ties go to the lowest assignee id. Ratios are compared by cross-multiplying integers, so no floats are involved.

## Decisions

- D1. The global lock is `pg_advisory_xact_lock` with one constant key. It is released at commit or rollback and shows in `pg_locks` as `advisory`.
- D2. Complete takes the global lock.
- D3. Assignee edits: `available = false` is always allowed. Lowering `max_active` below the load, or removing a capability a held item needs, is rejected with 409. Every edit that affects eligibility takes the global lock.
- D4. No database net for capacity or capabilities. The checker is the only guard.
- D5. Round robin state is a one-row cursor table, updated inside the assign transaction. One global rotation.
- D6. No eligible assignee: 200 with `outcome: "unassigned"`, and the decision is recorded.
- D7. The unique index stays in place during the lock-removed proof. The tests assert that no constraint violation occurred, so they fail when the index has to step in.
- D8. Tests use both techniques: `pg_locks` checks for the normal runs, and a sync point held by a barrier for the lock-removed proof.
- D9. Round robin by default, with a per-request override.
- D10. `bigint` ids.
- D11. Capabilities are `text[]`, matched with `<@`.
- D12. The server always generates the request ID. The middleware is hand-written.
- D13. Explain returns JSON with a fixed structure plus a one-sentence summary per decision.
- D14. History is derived from `decisions` and `assignments` at read time.
- D15. Completing twice returns 409.
- D16. `sqlx::migrate!` for migrations and `#[sqlx::test]` for a fresh database per test.
- D17. `cargo fetch` once, then `--offline`. Nothing is vendored.
- D18. Package, binary and database are named `whoseturn`. The branch is `main`. `Cargo.toml` has no `repository` field. The author is Dmytro Kucherenko.
- Dependencies: axum, tokio, sqlx, serde, serde_json, tracing, tracing-subscriber, uuid.
