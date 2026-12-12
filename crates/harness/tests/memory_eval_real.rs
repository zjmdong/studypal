//! Keep the opt-in E5 and DeepSeek evaluations grounded in the same reviewed
//! facts, even on CI machines that have neither the native model nor a key.
use serde::Deserialize;
use std::collections::{HashMap, HashSet};

#[derive(Deserialize)]
struct Turn {
    id: String,
    project: String,
    week: usize,
    user: String,
    assistant: String,
    explicit: bool,
    should: Vec<String>,
    should_not: Vec<Forbidden>,
}

#[derive(Deserialize)]
struct Forbidden {
    kind: String,
    aliases: Vec<String>,
}

#[derive(Deserialize)]
struct Fact {
    id: String,
    project: String,
    week: usize,
    aliases: Vec<String>,
    replaces: Option<String>,
}

#[derive(Deserialize)]
struct Query {
    text: String,
    split: String,
    relevant: Vec<String>,
}

#[test]
fn real_memory_labels_cover_multiweek_dialogues_and_search() {
    let turns: Vec<Turn> =
        serde_json::from_str(include_str!("memory_eval_real/turns.json")).unwrap();
    let labels: Vec<Fact> =
        serde_json::from_str(include_str!("memory_eval_real/facts.json")).unwrap();
    let queries: Vec<Query> =
        serde_json::from_str(include_str!("memory_eval_real/queries.json")).unwrap();
    let facts: HashMap<_, _> = labels.iter().map(|f| (f.id.as_str(), f)).collect();
    assert_eq!(facts.len(), labels.len());
    let mut active = HashSet::new();
    let mut seen = HashSet::new();
    let mut batches = HashSet::new();
    let mut ids = HashSet::new();
    let mut negative_kinds = HashSet::new();
    let mut explicit = 0;
    let mut repeats = 0;
    let mut updates = 0;
    for t in &turns {
        assert!(ids.insert(&t.id));
        assert!(!t.user.is_empty() && !t.assistant.is_empty());
        assert!(
            matches!(t.project.as_str(), "math" | "english" | "physics")
                && (1..=4).contains(&t.week)
        );
        batches.insert((&t.project, t.week));
        assert!(!t.should.is_empty() || !t.should_not.is_empty());
        if t.explicit {
            explicit += 1;
            assert!(!t.should.is_empty());
        }
        for f in &t.should {
            let fact = facts[f.as_str()];
            assert_eq!(fact.project, t.project);
            assert!(fact.aliases.iter().any(|a| !a.is_empty()));
            if seen.insert(f) {
                assert_eq!(fact.week, t.week);
                if let Some(old) = &fact.replaces {
                    assert!(active.remove(old));
                    updates += 1;
                }
                active.insert(f);
            } else {
                assert!(active.contains(f));
                repeats += 1;
            }
        }
        let plain = t.user.replace(char::is_whitespace, "");
        for excluded in &t.should_not {
            assert!(excluded
                .aliases
                .iter()
                .any(|s| !s.is_empty() && plain.contains(s)));
            negative_kinds.insert(excluded.kind.as_str());
        }
    }
    assert_eq!(
        negative_kinds,
        HashSet::from(["grade", "sensitive", "other"])
    );
    assert_eq!(batches.len(), 12);
    assert_eq!(seen.len(), facts.len());
    assert!(turns.len() >= 100 && explicit >= 10 && updates > 0 && repeats > 0);

    let mut text = HashSet::new();
    let mut covered = HashSet::new();
    let (mut tests, mut negatives, mut calibration) = (0, 0, 0);
    for q in &queries {
        assert!(text.insert(&q.text));
        match q.split.as_str() {
            "calibration" => {
                assert!(q.relevant.is_empty());
                calibration += 1;
            }
            "test" => {
                tests += 1;
                negatives += usize::from(q.relevant.is_empty());
                for id in &q.relevant {
                    assert!(active.contains(id));
                    covered.insert(id);
                }
            }
            _ => panic!("unknown query split"),
        }
    }
    assert_eq!(covered, active);
    assert!(tests >= 60 && negatives >= 15 && calibration > 0);
}
