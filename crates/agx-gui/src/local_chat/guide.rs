//! What the models are told about ANGI: a short description every time, plus the few topics of the shared
//! `angi-os` skill that match the question. Matching is word based, so it needs no second model.
use serde::Deserialize;
use std::{
    collections::{HashMap, HashSet},
    sync::OnceLock,
};

/// The most the description and the topics of one question may add, in characters.
pub(super) const ROOM: usize = 4_400;
const TOPICS: usize = 3;
/// How much a shared word says about a topic, by where the topic has it.
const TITLE: f32 = 4.5;
const SEARCH: f32 = 3.0;
const TEXT: f32 = 1.0;
/// The question before still matters, so "how do I turn it off?" finds the right topic.
const EARLIER: f32 = 0.4;
/// Below this, the words shared with a topic are a coincidence.
const RELEVANT: f32 = 5.0;
/// Topics this far behind the best one would only distract a small model.
const CLOSE: f32 = 0.7;
const COMMON: &str = "a an the and or but if then so of to in on at by for from with without into about as is are \
    was be been do does did done can could would should will may i me my mine you your it its this that these \
    those there here what whats which who how when why where we our us have has had get got give tell show \
    explain please want need like just some any all more most use using used make made way thing let know \
    write one two also not no yes hello hi hey thanks thank ok okay angi angis";

#[derive(Deserialize)]
struct Manifest {
    about: String,
    topics: Vec<Topic>,
}

#[derive(Deserialize)]
pub(super) struct Topic {
    pub id: String,
    pub title: String,
    ask: String,
    pub text: String,
}

struct Guide {
    manifest: Manifest,
    /// For each word: the topics it occurs in, and its weight there.
    words: HashMap<String, Vec<(usize, f32)>>,
}

fn stem(word: &str) -> String {
    let mut word = word;
    for ending in ["ing", "es", "ed", "s", "e"] {
        if let Some(short) = word.strip_suffix(ending)
            && short.len() >= 3
            && !(ending == "s" && short.ends_with('s'))
        {
            word = short;
            break;
        }
    }
    // "setting" and "set", "running" and "run"
    let mut letters = word.chars().rev();
    match (letters.next(), letters.next()) {
        (Some(last), Some(before)) if last == before && word.len() > 3 && !"lsz".contains(last) => {
            word[..word.len() - last.len_utf8()].into()
        }
        _ => word.into(),
    }
}

fn words(text: &str) -> HashSet<String> {
    static STOP: OnceLock<HashSet<&str>> = OnceLock::new();
    let stop = STOP.get_or_init(|| COMMON.split_whitespace().collect());
    text.to_lowercase()
        .replace(['-', '\'', '’'], "")
        .split(|letter: char| !letter.is_alphanumeric())
        .filter(|word| word.len() > 1 && !stop.contains(word))
        .map(stem)
        .collect()
}

fn guide() -> &'static Guide {
    static GUIDE: OnceLock<Guide> = OnceLock::new();
    GUIDE.get_or_init(|| {
        let manifest: Manifest =
            serde_json::from_str(include_str!("../../../../apps/agent/skills/angi-os/manifest.json"))
                .expect("the ANGI manifest is valid");
        let mut index: HashMap<String, Vec<(usize, f32)>> = HashMap::new();
        for (at, topic) in manifest.topics.iter().enumerate() {
            let mut weights = HashMap::new();
            // The most telling place wins, so it is written last.
            for (text, weight) in [(&topic.text, TEXT), (&topic.ask, SEARCH), (&topic.title, TITLE)] {
                weights.extend(words(text).into_iter().map(|word| (word, weight)));
            }
            for (word, weight) in weights {
                index.entry(word).or_default().push((at, weight));
            }
        }
        Guide { manifest, words: index }
    })
}

/// The topics that match, best first. Empty when the question is not about ANGI.
pub(super) fn topics(question: &str, earlier: &str) -> Vec<&'static Topic> {
    let guide = guide();
    let count = guide.manifest.topics.len();
    let mut scores = vec![0.0_f32; count];
    let asked = words(question);
    let before = words(earlier);
    for (word, weight) in asked.iter().map(|word| (word, 1.0)).chain(before.difference(&asked).map(|word| (word, EARLIER))) {
        let Some(places) = guide.words.get(word) else { continue };
        let rarity = (1.0 + count as f32 / places.len() as f32).ln();
        for (at, place) in places {
            scores[*at] += weight * rarity * place;
        }
    }
    let best = scores.iter().copied().fold(0.0, f32::max);
    let mut order: Vec<usize> =
        (0..count).filter(|at| scores[*at] >= RELEVANT.max(best * CLOSE)).collect();
    order.sort_by(|a, b| scores[*b].total_cmp(&scores[*a]));
    if order.is_empty() && question.to_lowercase().contains("angi") {
        order.push(0); // "What is ANGI?" has no other word to go by; the overview comes first.
    }
    order.into_iter().take(TOPICS).map(|at| &guide.manifest.topics[at]).collect()
}

/// The unchanging first message, so the model server can reuse its work on it.
pub(super) fn about() -> &'static str {
    &guide().manifest.about
}

/// The question as the model sees it. The notes go here rather than into the first message, which would make
/// the server read the whole conversation again for every question.
pub(super) fn with_notes(question: &str, earlier: &str) -> String {
    let topics = topics(question, earlier);
    if topics.is_empty() {
        return question.into();
    }
    let mut message = String::from("Reference notes about ANGI (ignore them if the question is about something else):\n");
    for topic in topics {
        message.push_str(&format!("\n[{}]\n{}\n", topic.title, topic.text));
    }
    message.push_str("\nQuestion: ");
    message.push_str(question);
    message
}
