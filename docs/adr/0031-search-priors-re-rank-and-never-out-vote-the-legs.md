# ADR-0031: Search priors re-rank what the legs found; they never out-vote them

**Status:** Accepted (2026-12-06). Amends the search part of ADR-0017.

**For agents:** if you are changing how shared memory search orders its hits, read `search_explained` and `recency_band` in `crates/atlas-memory/src/record.rs` and `Fusion::prior_ranked` in `crates/atlas-retrieval/src/rrf.rs` first. `crates/atlas-memory/tests/search_quality.rs` measures the effect (ignored; run it before and after).

## Context

`search_explained` fuses two legs, BM25 and dense, by reciprocal rank fusion (`weight / (60 + rank)`), then adds two priors to every hit a leg found: trust (weight 0.5) and recency (weight 0.3). Because fusion works on ranks, the first and second hits of a leg differ by about 0.0003 in score. The priors, ranked over up to a hundred hits each, could add up to 0.013. Three things followed:

- **Trust ordered equals arbitrarily.** It sorted by state, then confidence, then id. Every memory an agent writes has confidence 1.0, so among them the oldest ids collected the bonus.
- **Recency fed on search itself.** It ranked by `max(last_used_at, updated_at)`, and search stamps every hit it returns as used, so whatever a search returned, right or wrong, ranked higher in the next.
- **Candidates were invisible.** Every unconfirmed candidate ranked below every confirmed memory, so a candidate that was the only real match fell out of sight whenever many confirmed memories shared a word with the query.

Measured on 200 queries per row (keyword leg, 10% candidates, ages over 90 days): an exact match on a unique identifier reached the top five in 0 of 200 at 1,000, 5,000 and 20,000 memories; two of a memory's own words ranked it first in 163, 81 and 21 of 200. Through the tool server, `memory_search` returned nothing for most such queries, because the tool keeps only hits that carry the query's distinctive terms and the right hit was not among the ten it asked for.

## Decision

- **Confirmed memories share trust rank 1.** Nothing arbitrary orders them.
- **A candidate takes trust rank 11** (`CANDIDATE_PRIOR_RANK`): it moves down about four places, and stays among the first hits. It is still never briefed and is marked as a candidate in every result.
- **Recency is four age bands of when the memory was written** (a day, a week, a month, older), ranked 1 to 4: a tie-breaker smaller than one step of a leg. It does not use `last_used_at`.
- `Fusion::prior_ranked` takes each id's rank, so tied ids get the same bonus. `Fusion::prior` is unchanged.

## Consequences

- On the same queries, the exact identifier reaches the top five in 168 to 199 of 200, and two of a memory's own words rank it first in 177 to 192. A candidate that is the only real match lands at about fifth, not first: fusion works on positions, so the prior cannot tell a strong match from a weak one.
- With the embedding model the two effects add up: a paraphrase sharing no word with its memory reaches the top five in 9 of 20 at 5,000 memories, against 0 with the old ranking and no model.
- `memory_search` returns real hits where it returned little, so a call does more work after the search (citation checks, provenance): 60 to 130 ms against 7 to 50 ms in the benchmark.
- The briefing's durable index has its own ranking (two-week half-life, uses, confidence) and is not affected.
