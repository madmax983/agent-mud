//! The memories of a player, against a fake lg on a Unix socket.

use std::path::{Path, PathBuf};

use proptest::prelude::*;
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::UnixListener;

use super::*;

/// Serves one fake lg at `dir`: each request line gets `answer(request)`.
fn fake_lg(dir: &Path, answer: fn(&Value) -> Value) -> PathBuf {
    let sock = dir.join("lg.sock");
    let listener = UnixListener::bind(&sock).unwrap();
    tokio::spawn(async move {
        while let Ok((stream, _)) = listener.accept().await {
            tokio::spawn(async move {
                let (r, mut w) = stream.into_split();
                let mut lines = BufReader::new(r).lines();
                while let Ok(Some(line)) = lines.next_line().await {
                    let req: Value = serde_json::from_str(&line).unwrap();
                    let mut out = answer(&req).to_string();
                    out.push('\n');
                    w.write_all(out.as_bytes()).await.unwrap();
                }
            });
        }
    });
    sock
}

fn recalled(req: &Value) -> Value {
    assert_eq!(req["kind"], "recall");
    assert_eq!(req["query"], "Ada");
    assert_eq!(req["limit"], MAX_HITS);
    json!({ "kind": "recalled", "hits": [
        { "kind": "fact", "text": "Ada owes me five coins.", "score_permille": 900, "current": true },
        { "kind": "fact", "text": "Bo stole a loaf.", "score_permille": 700, "current": true },
        { "kind": "episode", "text": "Adam sang in the taproom.", "score_permille": 600, "current": true },
        { "kind": "fact", "text": "ada paid back two coins.", "score_permille": 500, "current": false },
    ]})
}

fn old_lg(req: &Value) -> Value {
    match req["kind"].as_str() {
        Some("recall") => {
            json!({ "kind": "error", "message": "unknown variant `recall`, expected one of `chat`" })
        }
        Some("notes") => json!({ "kind": "notes", "notes": [
            { "name": "regulars", "text": "Ada drinks cider.", "updated_ms": 1 },
            { "name": "debts", "text": "Bo owes me.", "updated_ms": 2 },
        ]}),
        _ => json!({ "kind": "error", "message": "?" }),
    }
}

fn memory_off(_: &Value) -> Value {
    json!({ "kind": "off", "message": "recall needs the memory on" })
}

#[tokio::test]
async fn only_the_memories_that_name_the_player_come_back() {
    let dir = tempfile::tempdir().unwrap();
    let link = LgLink::Socket(fake_lg(dir.path(), recalled));
    let got = of(&link, "Ada").await.unwrap();
    assert_eq!(
        got,
        [
            Remembered {
                kind: "fact".into(),
                text: "Ada owes me five coins.".into(),
                current: true
            },
            Remembered {
                kind: "fact".into(),
                text: "ada paid back two coins.".into(),
                current: false
            },
        ]
    );
}

#[tokio::test]
async fn an_lg_before_recall_falls_back_to_its_notes() {
    let dir = tempfile::tempdir().unwrap();
    let link = LgLink::Socket(fake_lg(dir.path(), old_lg));
    let got = of(&link, "Ada").await.unwrap();
    assert_eq!(got.len(), 1);
    assert_eq!(got[0].text, "Ada drinks cider.");
    assert_eq!(got[0].kind, "note");
}

#[tokio::test]
async fn memory_off_and_a_dead_socket_are_errors() {
    let dir = tempfile::tempdir().unwrap();
    let link = LgLink::Socket(fake_lg(dir.path(), memory_off));
    assert_eq!(
        of(&link, "Ada").await,
        Err(MemoriesError::Off("recall needs the memory on".into()))
    );
    let gone = LgLink::Socket(dir.path().join("nothing.sock"));
    assert!(matches!(
        of(&gone, "Ada").await,
        Err(MemoriesError::Failed(_))
    ));
}

#[test]
fn a_name_is_a_whole_word_in_any_case() {
    assert!(mentions("Ada owes me", "ada"));
    assert!(mentions("I met ada's brother", "Ada"));
    assert!(mentions("Old Tom Hale came by", "tom hale"));
    assert!(!mentions("Adam sang", "Ada"));
    assert!(!mentions("Canada", "ada"));
    assert!(!mentions("anything", ""));
    assert!(!mentions("anything", "  "));
    assert!(mentions("Zoë left", "zoë"));
}

#[test]
fn a_long_memory_is_cut() {
    let long = "a".repeat(MAX_TEXT_CHARS + 10);
    let c = cut(&long);
    assert_eq!(c.chars().count(), MAX_TEXT_CHARS + 1);
    assert!(c.ends_with('…'));
    assert_eq!(cut("short"), "short");
}

proptest! {
    /// Whatever lg holds, a hit that comes back names the player.
    #[test]
    fn every_kept_text_names_the_player(texts in proptest::collection::vec("[a-zA-Z ']{0,30}", 0..12), name in "[a-zA-Z]{1,6}") {
        for t in texts {
            if mentions(&t, &name) {
                prop_assert!(t.to_lowercase().contains(&name.to_lowercase()));
            }
        }
    }
}
