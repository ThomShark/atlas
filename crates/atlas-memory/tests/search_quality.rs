//! Search quality of the record store, for the fix plan (not a gate; every
//! test is `#[ignore]`). Keyword leg only: no embedder is set.
//!
//!   cargo test -p atlas-memory --release --test search_quality -- --ignored --nocapture --test-threads=1
//!
//! The record holds N memories written over the last 90 days, 10% of them
//! unconfirmed candidates. Queries name one memory; they run in sequence, so
//! the "used" stamps that search writes affect later searches, as they do in
//! a real session. Reports hit@1, hit@5 and mean reciprocal rank (over the
//! top 10).

#![allow(clippy::type_complexity, clippy::needless_range_loop)]

use atlas_memory::record::{EntryKind, NewEntry, RecordStore};

const DAY: i64 = 86_400_000;
const NOW: i64 = 1_800_000_000_000;

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
}

const SYL: [&str; 16] = [
    "ba", "ke", "mo", "tri", "zan", "lu", "pex", "dor", "vi", "sha", "ne", "qua", "rim", "tol",
    "gu", "fen",
];

/// A vocabulary of made-up words, each shared by a few memories.
fn vocab() -> Vec<String> {
    let mut r = Rng(99);
    let mut v: Vec<String> = (0..6000)
        .map(|_| (0..3).map(|_| SYL[r.below(16) as usize]).collect())
        .collect();
    v.sort();
    v.dedup();
    v
}

fn own_words(vocab: &[String], i: usize) -> [String; 3] {
    let mut r = Rng(0x9E37_79B9 ^ (i as u64 + 1));
    std::array::from_fn(|_| vocab[r.below(vocab.len() as u64) as usize].clone())
}

#[derive(Clone, Copy)]
enum Corpus {
    /// Three words of its own per memory, one word every memory has.
    Diverse,
    /// Near-identical memories that differ by an identifier.
    Uniform,
}

fn text(c: Corpus, vocab: &[String], i: usize) -> String {
    match c {
        Corpus::Diverse => {
            let [a, b, d] = own_words(vocab, i);
            format!("note {i}: the {a} component depends on {b} and must not call {d}, by policy")
        }
        Corpus::Uniform => format!(
            "fact {i}: the service at module_{i} retries {} times with a backoff of {} ms before it gives up",
            i % 7,
            (i * 37) % 1000
        ),
    }
}

fn root(label: &str) -> std::path::PathBuf {
    let r = std::env::temp_dir().join(format!(
        "atlas-sq-{label}-{}-{}",
        std::process::id(),
        uuid::Uuid::new_v4()
    ));
    std::fs::create_dir_all(&r).unwrap();
    r
}

fn run(c: Corpus, n: usize) {
    let vocab = vocab();
    let dir = root("sq");
    let store = RecordStore::open(&dir).unwrap();
    let mut r = Rng(7);
    let mut is_candidate = vec![false; n];
    for i in 0..n {
        let at = NOW - (r.below(90 * DAY as u64) as i64);
        let candidate = r.below(10) == 0;
        is_candidate[i] = candidate;
        store
            .upsert(NewEntry {
                kind: EntryKind::Fact,
                key: String::new(),
                content: text(c, &vocab, i),
                source: if candidate {
                    "capture".into()
                } else {
                    "claude-code".into()
                },
                agent: "claude-code".into(),
                session_id: format!("s-{}", i / 25),
                confidence: if candidate { 0.4 } else { 1.0 },
                at,
            })
            .unwrap();
    }
    let queries: Vec<(&str, Box<dyn Fn(usize) -> String>)> = match c {
        Corpus::Diverse => vec![
            (
                "two of its own words",
                Box::new(|i| {
                    let w = own_words(&vocab, i);
                    format!("{} {}", w[0], w[1])
                }),
            ),
            (
                "own words + a common word",
                Box::new(|i| {
                    let w = own_words(&vocab, i);
                    format!("{} {} policy", w[0], w[1])
                }),
            ),
            (
                "a question",
                Box::new(|i| {
                    format!(
                        "what does the {} component depend on",
                        own_words(&vocab, i)[0]
                    )
                }),
            ),
        ],
        Corpus::Uniform => vec![
            ("identifier only", Box::new(|i| format!("module_{i}"))),
            (
                "identifier + common words",
                Box::new(|i| format!("module_{i} retries backoff")),
            ),
            (
                "a question",
                Box::new(|i| format!("how many times does module_{i} retry")),
            ),
        ],
    };
    let mut q = Rng(5);
    let mut clock = NOW;
    for (style, make) in &queries {
        let (mut h1, mut h5, mut rr) = (0, 0, 0.0);
        let (mut cand_n, mut cand_h5) = (0, 0);
        let total = 200;
        for _ in 0..total {
            let i = q.below(n as u64) as usize;
            let want = match c {
                Corpus::Diverse => format!("note {i}:"),
                Corpus::Uniform => format!("fact {i}:"),
            };
            clock += 1_000;
            let hits = store
                .search_explained(&make(i), &[EntryKind::Fact], 10, clock)
                .unwrap();
            let pos = hits.iter().position(|h| h.entry.content.starts_with(&want));
            if is_candidate[i] {
                cand_n += 1;
                cand_h5 += usize::from(pos.is_some_and(|p| p < 5));
            }
            if let Some(pos) = pos {
                h1 += usize::from(pos == 0);
                h5 += usize::from(pos < 5);
                rr += 1.0 / (pos + 1) as f64;
            }
        }
        println!(
            "{:<8} {n:>6} | {style:<26} | hit@1 {h1:>3}/{total} | hit@5 {h5:>3}/{total} | MRR {:.3} | candidate targets in top 5 {cand_h5:>2}/{cand_n}",
            match c {
                Corpus::Diverse => "diverse",
                Corpus::Uniform => "uniform",
            },
            rr / total as f64
        );
    }
    drop(store);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
#[ignore = "search quality measurement"]
fn search_quality() {
    for n in [1_000, 5_000, 20_000] {
        run(Corpus::Diverse, n);
    }
    for n in [1_000, 5_000, 20_000] {
        run(Corpus::Uniform, n);
    }
}

// ── With the on-device model ──────────────────────────────────────────────────

/// The app's record embedder, without the app: the on-device MiniLM model.
struct Model(atlas_embed::Embedder);

impl atlas_memory::record::Embedder for Model {
    fn embed(&self, text: &str) -> Option<atlas_memory::record::Embedding> {
        Some(atlas_memory::record::Embedding {
            model: "all-MiniLM-L6-v2-384".into(),
            vector: self.0.embed_one(text).ok()?,
        })
    }
    fn model_id(&self) -> Option<String> {
        Some("all-MiniLM-L6-v2-384".into())
    }
}

/// Project facts, each with a question that shares no content word with it.
const PARAPHRASES: [(&str, &str); 20] = [
    (
        "Access tokens expire after fifteen minutes",
        "how long does a login credential stay valid",
    ),
    (
        "The billing service retries failed charges three times",
        "how often do we attempt a declined payment again",
    ),
    (
        "Postgres is the primary database and Redis only caches sessions",
        "which datastore holds the canonical records",
    ),
    (
        "Never run migrations on Friday afternoons",
        "when are schema changes forbidden",
    ),
    (
        "Images are resized on upload, not on request",
        "at what moment do pictures get scaled",
    ),
    (
        "The CI pipeline must pass lint before tests run",
        "what has to succeed prior to the test suite starting",
    ),
    (
        "Feature flags are stored in LaunchDarkly",
        "where do toggles for experiments live",
    ),
    (
        "Emails go through a queue with at-least-once delivery",
        "can a customer receive the same message twice",
    ),
    (
        "Logs older than thirty days are deleted",
        "how long do we keep diagnostic output",
    ),
    (
        "The mobile app talks to the API through GraphQL",
        "which query language does the phone client use",
    ),
    (
        "Passwords are hashed with argon2id",
        "what algorithm protects stored credentials",
    ),
    (
        "Search indexing runs nightly at two o'clock",
        "when is the lookup catalogue rebuilt",
    ),
    (
        "Uploads larger than 50 megabytes are rejected",
        "what is the maximum file size users can send",
    ),
    (
        "Timestamps are stored as UTC and converted in the browser",
        "how do we handle clocks across regions",
    ),
    (
        "The checkout page must load in under two seconds",
        "what is the speed budget for the purchase screen",
    ),
    (
        "Admins cannot delete their own account",
        "may an administrator remove himself",
    ),
    (
        "Rate limiting allows 100 requests per minute per key",
        "how many calls can a client make in sixty seconds",
    ),
    (
        "Translations live in YAML files under locales",
        "where are the strings for other languages kept",
    ),
    (
        "Deploys are blocked while an incident is open",
        "can we ship during an outage",
    ),
    (
        "Webhooks are signed with HMAC SHA-256",
        "how do receivers verify that callbacks are authentic",
    ),
];

fn row(label: &str, n: usize, style: &str, positions: &[Option<usize>]) {
    let total = positions.len();
    let h1 = positions.iter().filter(|p| **p == Some(0)).count();
    let h5 = positions
        .iter()
        .filter(|p| p.is_some_and(|p| p < 5))
        .count();
    let rr: f64 = positions
        .iter()
        .map(|p| p.map_or(0.0, |p| 1.0 / (p + 1) as f64))
        .sum();
    println!(
        "{label:<13} {n:>6} | {style:<26} | hit@1 {h1:>3}/{total} | hit@5 {h5:>3}/{total} | MRR {:.3}",
        rr / total as f64
    );
}

/// Diverse memories plus the paraphrase facts, every memory keyed (so the
/// model's near-duplicate merge cannot fold the templated ones together),
/// searched with the model on or off. `ATLAS_MINILM_DIR` names the model.
fn run_keyed(n: usize, model: Option<&std::sync::Arc<Model>>) {
    let vocab = vocab();
    let dir = root("sqm");
    let store = RecordStore::open(&dir).unwrap();
    if let Some(m) = model {
        store.set_embedder(Some(m.clone()));
    }
    let label = if model.is_some() {
        "model on"
    } else {
        "model off"
    };
    let started = std::time::Instant::now();
    let mut r = Rng(7);
    let mut write = |i: usize, content: String| {
        let at = NOW - (r.below(90 * DAY as u64) as i64);
        store
            .upsert(NewEntry {
                kind: EntryKind::Fact,
                // A key no query names: identity only.
                key: format!("k{:x}", (i as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15)),
                content,
                source: "claude-code".into(),
                agent: "claude-code".into(),
                session_id: format!("s-{}", i / 25),
                confidence: 1.0,
                at,
            })
            .unwrap();
    };
    for i in 0..n {
        write(i, text(Corpus::Diverse, &vocab, i));
    }
    for (j, (fact, _)) in PARAPHRASES.iter().enumerate() {
        write(n + j, (*fact).to_string());
    }
    let seeded = started.elapsed().as_secs_f64();
    let mut clock = NOW;
    let mut search = |q: &str, want: &str| {
        clock += 1_000;
        store
            .search_explained(q, &[EntryKind::Fact], 10, clock)
            .unwrap()
            .iter()
            .position(|h| h.entry.content.starts_with(want))
    };
    let mut q = Rng(5);
    let mut lat = Vec::new();
    for (style, make) in [("two of its own words", 0usize), ("a question", 1)] {
        let mut pos = Vec::new();
        for _ in 0..100 {
            let i = q.below(n as u64) as usize;
            let w = own_words(&vocab, i);
            let query = if make == 0 {
                format!("{} {}", w[0], w[1])
            } else {
                format!("what does the {} component depend on", w[0])
            };
            let s = std::time::Instant::now();
            pos.push(search(&query, &format!("note {i}:")));
            lat.push(s.elapsed().as_secs_f64() * 1000.0);
        }
        row(label, n, style, &pos);
    }
    let same: Vec<_> = PARAPHRASES.iter().map(|(f, _)| search(f, f)).collect();
    row(label, n, "fact's own sentence", &same);
    let para: Vec<_> = PARAPHRASES.iter().map(|(f, q)| search(q, f)).collect();
    row(label, n, "paraphrase, no shared word", &para);
    lat.sort_by(|a, b| a.partial_cmp(b).unwrap());
    println!(
        "{label:<13} {n:>6} | seeding {seeded:.1} s | search p50 {:.1} ms, p99 {:.1} ms",
        lat[lat.len() / 2],
        lat[lat.len() * 99 / 100]
    );
    drop(store);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
#[ignore = "search quality measurement; needs ATLAS_MINILM_DIR"]
fn search_quality_with_model() {
    let dir = std::env::var("ATLAS_MINILM_DIR").expect("set ATLAS_MINILM_DIR");
    let model = std::sync::Arc::new(Model(
        atlas_embed::Embedder::load(std::path::Path::new(&dir)).expect("model loads"),
    ));
    let sizes: Vec<usize> = std::env::var("SQ_SIZES")
        .unwrap_or_else(|_| "1000,5000".into())
        .split(',')
        .map(|s| s.parse().unwrap())
        .collect();
    for &n in &sizes {
        run_keyed(n, None);
        run_keyed(n, Some(&model));
    }
}
