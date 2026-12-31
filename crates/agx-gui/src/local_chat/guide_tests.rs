use super::{guide, stream};
use std::path::Path;

const QUESTIONS: &str = include_str!("guide_questions.json");
const MANIFEST: &str = include_str!("../../../../apps/agent/skills/angi-os/manifest.json");

fn questions() -> Vec<(String, String)> {
    serde_json::from_str(QUESTIONS).unwrap()
}

#[test]
fn everyday_questions_find_their_topic() {
    let missed: Vec<_> = questions()
        .into_iter()
        .filter_map(|(question, wanted)| {
            let found: Vec<_> = guide::topics(&question, "").iter().map(|topic| topic.id.as_str()).collect();
            (!found.contains(&wanted.as_str())).then(|| format!("{question} wanted {wanted}, found {found:?}"))
        })
        .collect();
    assert!(missed.is_empty(), "{}", missed.join("\n"));
}

#[test]
fn every_topic_is_asked_about_and_fits() {
    let manifest: serde_json::Value = serde_json::from_str(MANIFEST).unwrap();
    let asked: Vec<_> = questions().into_iter().map(|(_, topic)| topic).collect();
    let mut lengths = Vec::new();
    for topic in manifest["topics"].as_array().unwrap() {
        let id = topic["id"].as_str().unwrap();
        assert!(asked.iter().any(|wanted| wanted == id), "no question covers {id}");
        let see = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").join(topic["see"].as_str().unwrap());
        assert!(see.exists(), "{id} points to a missing document");
        let length = topic["text"].as_str().unwrap().chars().count();
        assert!(length <= 900, "{id} is {length} characters; keep topics under 900");
        lengths.push(length + topic["title"].as_str().unwrap().chars().count());
    }
    lengths.sort_unstable();
    let largest: usize = lengths.iter().rev().take(3).sum();
    assert!(guide::about().chars().count() + largest + 200 <= guide::ROOM, "raise guide::ROOM");
}

#[test]
fn unrelated_questions_get_no_notes() {
    for question in ["Hello", "Write a poem about the sea", "What is the capital of France?", "Who was Marie Curie?", "Thanks!"] {
        let found: Vec<_> = guide::topics(question, "").iter().map(|topic| &topic.id).collect();
        assert!(found.is_empty(), "{question} matched {found:?}");
        assert_eq!(guide::with_notes(question, ""), question);
    }
}

#[test]
fn notes_go_with_the_newest_question_and_follow_the_subject() {
    let turns = [
        (true, "How do I pair my headphones?".to_string()),
        (false, "Open Settings.".to_string()),
        (true, "And how do I turn that off?".to_string()),
    ];
    let messages = stream::messages(&turns);
    assert_eq!(messages.len(), 4);
    assert_eq!(messages[0]["role"], "system");
    assert_eq!(messages[1]["content"], "How do I pair my headphones?");
    let newest = messages[3]["content"].as_str().unwrap();
    assert!(newest.contains("[Bluetooth]"), "{newest}");
    assert!(newest.ends_with("Question: And how do I turn that off?"));
}

/// Writes what the models would be sent, for trying the questions on a real model:
/// `AGX_GUIDE_DUMP=FILE cargo test local_chat::guide_tests::dump`.
#[test]
fn dump() {
    let Some(file) = std::env::var_os("AGX_GUIDE_DUMP") else { return };
    let prompts: Vec<_> = questions()
        .into_iter()
        .map(|(question, topic)| {
            serde_json::json!({"question": question, "topic": topic, "messages": stream::messages(&[(true, question.clone())])})
        })
        .collect();
    std::fs::write(file, serde_json::to_string(&prompts).unwrap()).unwrap();
}
