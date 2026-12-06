# ADR-0017: Shared memory's revisions are canonical; everything else is a projection

**Status:** Accepted (2026-10-07). Milestone M1 of `docs/superpowers/plans/2026-10-03-memory-system/` (not kept in the repo). Amended by ADR-0031: search priors re-rank what the legs found and never out-vote them. Amended 2026-12-06: a keyed replace by another session that drops its wording keeps that wording as a memory of its own, flagged as conflicting (see "Displaced wordings" below).

**For agents:** if you are changing how shared memory is written, read `crates/atlas-memory/src/record.rs` (`after_write`, `before_delete`, `remember_guarded`, the v5 migration) first. Every write appends a revision; nothing but `clear` and `purge` deletes one.

## Context

Until v4 the record store kept one mutable row per memory:

- a keyed `memory_remember` overwrote another writer's entry in place, so the wording it replaced was lost and the first writer never heard about it (research defect D3);
- an entry's vector was stored by entry id, so a replace that could not be embedded kept a vector of the old words, and a fold could leave vectors for entries that no longer existed;
- the corpus index lived in three files written one after another (`hnsw.usearch`, `manifest.json`, `docstore.json`). A crash between them, or a torn index, left a manifest claiming documents the index no longer held, and retrieval stayed silently empty until the corpus changed;
- nothing could tell a hand edit of `memory.sqlite` from a real write, and a forgotten secret survived in the event log.

Agents switching between Claude Code, Codex and the native agent all write into this one record, so a lost or silently replaced memory is the failure the user feels.

## Decision

- **Immutable revisions are canonical.** Every write to an entry (insert, replace, merge, edit, fold, import, forget, and later archive, promote, feedback, rewind) appends one row to `revisions` holding the entry as it then stood and who wrote it. `entries` is the current view and can be rebuilt from the revisions (`rebuild_entries_from_revisions`).
- **A stale or foreign writer is refused, never silently overwritten.** An agent's keyed write replaces an entry only when it passes the entry's current revision as `expected_revision`, or when the entry's last writer is the same agent **in the same session**. A parallel session of the same agent (another worktree) is another writer. The refusal names the revision and tells the agent to read both versions and write one that keeps what is still true.
- **Projections are rebuilt from canonical data.** `entries_fts` (BM25) is rewritten in the same transaction as its entry. Vectors are cached by `(model, text)` in `embed_cache`, so a vector can never describe text it was not computed from, and switching back to an earlier model re-embeds nothing. The corpus index is `corpus.sqlite` plus a per-model vector file that is rebuilt from the cache whenever it is missing, torn or out of step, without the model.
- **Only `clear` and `purge` delete revisions.** `clear` is the user's confirmed wipe. `purge` erases a forgotten secret from the revisions, the event log and the vector cache, with SQLite's secure delete on and the WAL truncated, and leaves one textless `purge` marker. A test counts the statements that delete revisions.
- **Revisions are sealed into a hash chain.** Each revision's `chain` is blake3 of the previous revision's chain and this row's columns. The chain is unkeyed: it catches hand edits, `sqlite3` one-liners and scripts that write rows directly, not a tool that recomputes it. Purge re-seals from the first revision it removed. The reconciler (M2) reports a broken chain and never rebuilds the view from edited history until the user accepts it.

## Consequences

- One corpus re-embed on upgrade: the old corpus files are derived and are deleted on first open.
- `uses`, `last_used_at` and the event sequence are not revisioned; a rebuild restores content, kind, key, state, confidence and provenance, not usage counters.
- The record's retrieval core is `crates/atlas-retrieval` (cache keys, the f16 codec, the healing vector file, RRF). It was shared with the code index until ADR-0021 removed that; memory is its only consumer now.
- Every later write path (expiry, feedback, dream proposals) goes through `after_write`, so it is revisioned and sealed without further work.
- The reconciler (M2) is built on this: every repair rebuilds a projection from canonical data.

## Displaced wordings (amendment, 2026-12-06)

Refusing a stale writer makes a replacement informed; it does not make it agreeable. In an agent study, two agents given contradictory rules for the same key ended with only the later writer's rule in 20 of 20 runs, with refusal and without: the refused agent read the other rule and wrote its own. The earlier rule survived only in history, and nobody was told.

- When an agent's guarded replace of an entry another session wrote last drops that wording, the dropped wording becomes an active entry of its own: same kind, key `key~revision`, attributed to its original writer, linked to the new entry as `contradicts`. Every read then shows `conflicts` on both, the review queue offers the pair, and the write's result tells the agent.
- **Dropped** is `displaces` in `record.rs`: fewer than 85% of the old content words, or fewer than 75% of its ordered word pairs, survive in the new text, or the new text says it supersedes an earlier revision. On the 316 recorded replacements of the study it caught all 79 that dropped another writer's decision and fired on 2 of 237 that kept everything. Internal writers (extractor, imports, capture) and a session rewriting its own entry never trigger it.
- A session may not mark as wrong or stale, or forget, an entry that conflicts with one it wrote: in the study, 4 of 10 told agents settled the conflict in their own favour that way. The user decides.
- Resolving in the review queue: keeping the displaced wording writes it back under the original key (one revision) and archives the copy; keeping the newer one archives the copy.
- Purge refuses to erase an entry while a `key~revision` copy still holds one of its wordings, and names the copy: forget and purge it first.
- Entries in an open contradiction are neither promoted to global memory nor written to the Agent Memory Repo mirror until it is resolved. This applies to contradictions consolidation finds as well.

With the rule and the guard, both rules were still active and flagged at the end of 10 of 10 contradiction runs.

