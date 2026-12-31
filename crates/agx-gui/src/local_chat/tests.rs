//! Local Chat behaviour: the model list, streamed replies and the lifetime of the model process.
use super::*;
use std::{
    fs,
    io::{BufRead, BufReader, Read, Write},
    net::{SocketAddr, TcpListener},
    os::unix::fs::PermissionsExt,
    path::Path,
};

struct Folder(PathBuf);
impl Folder {
    fn new(name: &str) -> Self {
        let path = std::env::temp_dir().join(format!("agx-local-chat-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }
}
impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn sized(path: &Path, bytes: u64) {
    fs::File::create(path).unwrap().set_len(bytes).unwrap();
}

#[test]
fn models_are_named_sorted_and_chosen_by_free_memory() {
    let folder = Folder::new("models");
    let family = folder.0.join("qwen35");
    fs::create_dir(&family).unwrap();
    sized(&family.join("Qwen3.5-9B-Q4_K_M.gguf"), 5_680 << 20);
    sized(&family.join("mtp-Qwen3.5-4B-Q4_K_M.gguf"), 2_700 << 20);
    sized(&family.join("Qwen3.5-4B-Q4_K_M.gguf"), 2_600 << 20);
    sized(&folder.0.join("Qwen3.5-0.8B-Q4_K_M.gguf"), 500 << 20);
    sized(&family.join("mmproj-F16.gguf"), 600 << 20);
    sized(&family.join("half.gguf.part"), 100);
    let models = models::discover(&folder.0);
    assert_eq!(
        models.iter().map(|model| (model.name.as_str(), model.mtp)).collect::<Vec<_>>(),
        [("Qwen3.5 0.8B", false), ("Qwen3.5 4B", false), ("Qwen3.5 4B MTP", true), ("Qwen3.5 9B", false)]
    );
    assert_eq!(models::preferred(&models, 5_400 << 20), 2, "the 9B model does not fit beside the desktop");
    assert_eq!(models::preferred(&models, 7_000 << 20), 3);
    assert_eq!(models::preferred(&models, 0), 0);
    assert!(models::discover(Path::new("/nonexistent")).is_empty());
}

/// Answer one request with `pieces`, each written separately so the client sees partial data.
fn answer(pieces: Vec<Vec<u8>>, hold: Duration) -> (SocketAddr, std::thread::JoinHandle<String>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let server = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut reader = BufReader::new(stream.try_clone().unwrap());
        let mut length = 0;
        loop {
            let mut line = String::new();
            reader.read_line(&mut line).unwrap();
            if let Some(value) = line.strip_prefix("Content-Length: ") {
                length = value.trim().parse().unwrap();
            }
            if line.trim().is_empty() {
                break;
            }
        }
        let mut body = vec![0; length];
        reader.read_exact(&mut body).unwrap();
        for piece in pieces {
            let _ = stream.write_all(&piece);
            std::thread::sleep(Duration::from_millis(5));
        }
        std::thread::sleep(hold);
        String::from_utf8(body).unwrap()
    });
    (address, server)
}

fn ask(address: SocketAddr, turns: &[(bool, String)], cancel: &AtomicBool) -> (String, Speed, Result<(), String>) {
    let (mut text, mut speed) = (String::new(), Speed::default());
    let result = stream::reply(address, turns, cancel, &mut |piece| match piece {
        Piece::Text(more) => text.push_str(&more),
        Piece::Call(call) => panic!("unexpected {call:?}"),
        Piece::Speed(now) => speed = now,
    });
    (text, speed, result)
}

const HEAD: &str = "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nTransfer-Encoding: chunked\r\n\r\n";

#[test]
fn a_chunked_reply_survives_any_split_and_reports_the_servers_speed() {
    let events = concat!(
        "data: {\"choices\":[{\"delta\":{\"role\":\"assistant\",\"content\":null}}]}\n\n",
        "data: {\"choices\":[{\"delta\":{\"content\":\"Grüße \"}}]}\n\n",
        "data: {\"choices\":[{\"delta\":{\"content\":\"🌍\"}}],\"timings\":{\"predicted_n\":7,\"predicted_per_second\":21.44}}\n\n",
        "data: [DONE]\n\n"
    );
    let mut wire = HEAD.as_bytes().to_vec();
    // Chunk and packet boundaries both fall inside multi-byte characters.
    for chunk in events.as_bytes().chunks(17) {
        wire.extend(format!("{:x}\r\n", chunk.len()).bytes().chain(chunk.iter().copied()).chain(*b"\r\n"));
    }
    wire.extend(b"0\r\n\r\n");
    let (address, server) = answer(wire.chunks(23).map(<[u8]>::to_vec).collect(), Duration::ZERO);
    let turns = [(true, "Hi".into()), (false, "Hello".into()), (true, "Again".into())];
    let (text, speed, result) = ask(address, &turns, &AtomicBool::new(false));
    assert_eq!((text.as_str(), result), ("Grüße 🌍", Ok(())));
    assert_eq!(describe(speed), "21.4 tokens/s · 7 tokens");
    let sent: serde_json::Value = serde_json::from_str(&server.join().unwrap()).unwrap();
    let roles: Vec<_> = sent["messages"].as_array().unwrap().iter().map(|m| m["role"].as_str().unwrap()).collect();
    assert_eq!(roles, ["system", "user", "assistant", "user"]);
}

#[test]
fn errors_cut_off_replies_and_stopping_are_told_apart() {
    let turns = [(true, "Hi".into())];
    let body = r#"{"error":{"message":"too big","type":"exceed_context_size_error"}}"#;
    let refusal = format!("HTTP/1.1 400 Bad Request\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
    let (address, _server) = answer(vec![refusal.into_bytes()], Duration::ZERO);
    assert_eq!(ask(address, &turns, &AtomicBool::new(false)).2, Err("This message is too long for the model.".into()));

    let event = "data: {\"choices\":[{\"delta\":{\"content\":\"Half\"}}]}\n\n";
    let partial = format!("{HEAD}{:x}\r\n{event}\r\n", event.len());
    let (address, _server) = answer(vec![partial.clone().into_bytes()], Duration::ZERO);
    let (text, _, result) = ask(address, &turns, &AtomicBool::new(false));
    assert_eq!(text, "Half");
    assert!(result.is_err(), "a connection that ends without [DONE] is a failure");

    let (address, _server) = answer(vec![partial.into_bytes()], Duration::from_secs(3));
    let cancel = Arc::new(AtomicBool::new(false));
    let stop = cancel.clone();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(300));
        stop.store(true, Ordering::Relaxed);
    });
    let started = Instant::now();
    assert_eq!(ask(address, &turns, &cancel).2, Ok(()));
    assert!(started.elapsed() < Duration::from_secs(2), "stopping does not wait for the model");
}

#[test]
fn long_conversations_keep_the_newest_turns_and_start_with_the_person() {
    let turns: Vec<_> = (0..9).map(|index| (index % 2 == 0, "x".repeat(6000))).collect();
    let kept = stream::recent(&turns);
    assert!(kept.len() < turns.len() && kept.len() % 2 == 1);
    assert!(kept[0].0 && kept.last().unwrap().0);
    assert_eq!(stream::recent(&[(true, "x".repeat(90_000))]).len(), 1);
}

/// A stand-in for llama-server: answers /health and records its process ID.
const STAND_IN: &str = r#"#!/usr/bin/env python3
import http.server, os, sys
open(os.path.join(os.path.dirname(sys.argv[0]), "pid"), "w").write(str(os.getpid()))
class Handler(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        self.send_response(200); self.end_headers()
    def log_message(self, *_): pass
http.server.HTTPServer(("127.0.0.1", int(sys.argv[sys.argv.index("--port") + 1])), Handler).serve_forever()
"#;

fn stand_in(folder: &Path) -> (PathBuf, Model) {
    let program = folder.join("llama-server");
    fs::write(&program, STAND_IN).unwrap();
    fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).unwrap();
    let weights = folder.join("Tiny-1B-Q4_K_M.gguf");
    sized(&weights, 1);
    (program, models::discover(folder).remove(0))
}

fn gone(pid: &str) -> bool {
    let deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < deadline {
        // A killed child of a dead parent may linger as a zombie in some sandboxes.
        match fs::read_to_string(format!("/proc/{pid}/stat")) {
            Ok(stat) if !stat.contains(") Z ") => std::thread::sleep(Duration::from_millis(20)),
            _ => return true,
        }
    }
    false
}

#[test]
fn a_loaded_model_is_reused_and_stopping_ends_its_process() {
    let folder = Folder::new("server");
    let (program, model) = stand_in(&folder.0);
    let cancel = AtomicBool::new(false);
    let mut server = server::Server::default();
    let address = server.ensure(&program, &model, &cancel).unwrap();
    assert_eq!(server.ensure(&program, &model, &cancel), Ok(address));
    let pid = fs::read_to_string(folder.0.join("pid")).unwrap();
    assert!(Path::new(&format!("/proc/{pid}")).exists());
    server.stop();
    assert!(gone(&pid));
    let huge = Model { size: 1 << 50, ..model };
    assert!(server.ensure(&program, &huge, &cancel).unwrap_err().contains("free memory"));
}

#[test]
fn the_model_process_ends_when_the_desktop_dies_without_cleaning_up() {
    const PROBE: &str = "AGX_LOCAL_CHAT_PROBE";
    if let Some(folder) = std::env::var_os(PROBE) {
        let (program, model) = stand_in(Path::new(&folder));
        let mut server = server::Server::default();
        server.ensure(&program, &model, &AtomicBool::new(false)).unwrap();
        // No destructors run, as in a crash.
        unsafe { libc::_exit(0) };
    }
    let folder = Folder::new("orphan");
    let status = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "local_chat::tests::the_model_process_ends_when_the_desktop_dies_without_cleaning_up"])
        .env(PROBE, &folder.0)
        .stdout(std::process::Stdio::null())
        .status()
        .unwrap();
    assert!(status.success());
    let pid = fs::read_to_string(folder.0.join("pid")).unwrap();
    assert!(gone(&pid), "the model server outlived the desktop");
}

#[test]
fn change_requests_are_put_together_from_their_fragments() {
    let part = |index: usize, function: serde_json::Value| {
        let delta = serde_json::json!({"choices": [{"delta": {"tool_calls": [{"index": index, "function": function}]}}]});
        format!("data: {delta}\n\n")
    };
    let stream = [
        part(0, serde_json::json!({"name": "set_theme", "arguments": ""})),
        part(0, serde_json::json!({"arguments": "{\"theme\":"})),
        part(0, serde_json::json!({"arguments": "\"light\"}"})),
        part(1, serde_json::json!({"name": "undo", "arguments": "{\"which\":\"all\"}"})),
    ]
    .concat();
    let read = |text: String| {
        let mut calls = Vec::new();
        let result = stream::events(&mut BufReader::new(text.as_bytes()), &mut |piece| {
            if let Piece::Call(call) = piece {
                calls.push((call.name, call.arguments));
            }
        });
        (result.is_ok(), calls)
    };
    let (ok, calls) = read(format!("{stream}data: [DONE]\n\n"));
    assert!(ok);
    assert_eq!(calls[0], ("set_theme".into(), r#"{"theme":"light"}"#.into()));
    assert_eq!(calls[1].0, "undo");
    assert_eq!(read(stream), (false, Vec::new()), "a reply that was cut off must change nothing");
}
