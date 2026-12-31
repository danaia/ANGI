//! A small HTTP client for the llama.cpp chat API: one request per connection, streamed replies.
use super::{
    actions::{self, Call},
    guide,
    server::connect,
};
use serde_json::{Value, json};
use std::{
    io::{self, BufRead, BufReader, ErrorKind, Read, Write},
    net::{SocketAddr, TcpStream},
    sync::atomic::{AtomicBool, Ordering},
    time::Duration,
};

const MAX_REPLY: u32 = 2048;
/// Several changes fit in this; a model that rambles is cut off.
const MAX_ACTIONS: u32 = 400;
/// Leave room for the reply and what the model is told about ANGI. Three characters a token is a cautious estimate for English and code.
const MAX_HISTORY: usize = (super::server::CONTEXT - MAX_REPLY) as usize * 3 - guide::ROOM;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Speed {
    pub tokens: u64,
    pub per_second: f64,
}

#[derive(Debug, PartialEq)]
pub(super) enum Piece {
    Text(String),
    Speed(Speed),
    /// A complete change request from the model, in Action mode.
    Call(Call),
}

pub(super) fn healthy(address: SocketAddr) -> bool {
    let check = || -> io::Result<bool> {
        let mut stream = connect(address)?;
        stream.set_read_timeout(Some(Duration::from_secs(2)))?;
        stream.write_all(b"GET /health HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n")?;
        let mut status = [0; 12];
        stream.read_exact(&mut status)?;
        Ok(status.ends_with(b" 200"))
    };
    check().unwrap_or(false)
}

/// The newest turns that fit the context. `turns` alternates, starting and ending with the person.
pub(super) fn recent(turns: &[(bool, String)]) -> &[(bool, String)] {
    let mut used = 0;
    let mut start = turns.len().saturating_sub(1);
    for (index, (mine, text)) in turns.iter().enumerate().rev() {
        used += text.chars().count();
        if used > MAX_HISTORY {
            break;
        }
        if *mine {
            start = index;
        }
    }
    &turns[start..]
}

/// Read that gives up only when the person stops the reply; a slow prompt is not an error.
struct Cancellable<'a>(TcpStream, &'a AtomicBool);

impl Read for Cancellable<'_> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        loop {
            if self.1.load(Ordering::Relaxed) {
                return Err(io::Error::other("stopped"));
            }
            match self.0.read(buffer) {
                Err(error) if matches!(error.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {}
                result => return result,
            }
        }
    }
}

/// Undo HTTP chunked transfer encoding.
struct Chunked<R> {
    inner: R,
    left: usize,
    started: bool,
}

impl<R: BufRead> Read for Chunked<R> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        if self.left == 0 {
            let mut line = String::new();
            if self.started {
                self.inner.read_line(&mut line)?;
                line.clear();
            }
            self.started = true;
            if self.inner.read_line(&mut line)? == 0 {
                return Err(ErrorKind::UnexpectedEof.into());
            }
            let size = line.split(';').next().unwrap_or("").trim();
            self.left = usize::from_str_radix(size, 16).map_err(|_| ErrorKind::InvalidData)?;
            if self.left == 0 {
                return Ok(0);
            }
        }
        let wanted = buffer.len().min(self.left);
        let count = self.inner.read(&mut buffer[..wanted])?;
        if count == 0 && wanted > 0 {
            return Err(ErrorKind::UnexpectedEof.into());
        }
        self.left -= count;
        Ok(count)
    }
}

/// What the model reads: ANGI's description, the recent conversation, and notes for the newest question.
pub(super) fn messages(turns: &[(bool, String)]) -> Vec<Value> {
    let recent = recent(turns);
    let earlier = recent.iter().rev().filter(|(mine, _)| *mine).nth(1).map_or("", |(_, text)| text);
    let mut messages = vec![json!({"role": "system", "content": guide::about()})];
    messages.extend(recent.iter().enumerate().map(|(index, (mine, text))| {
        let content = if index + 1 == recent.len() { guide::with_notes(text, earlier) } else { text.clone() };
        json!({"role": if *mine { "user" } else { "assistant" }, "content": content})
    }));
    messages
}

/// Stream the reply to `turns`. Ends early without an error when `cancel` is set; dropping the
/// connection makes the server stop generating.
pub(super) fn reply(
    address: SocketAddr,
    turns: &[(bool, String)],
    cancel: &AtomicBool,
    emit: &mut dyn FnMut(Piece),
) -> Result<(), String> {
    let body = json!({
        "messages": messages(turns),
        "stream": true,
        "timings_per_token": true,
        "max_tokens": MAX_REPLY,
        "chat_template_kwargs": {"enable_thinking": false},
    })
    .to_string();
    ask(address, &body, cancel, emit)
}

/// Ask which changes `turns` calls for. The server holds the model to the listed tools and their values.
pub(super) fn act(
    address: SocketAddr,
    turns: &[(bool, String)],
    cancel: &AtomicBool,
    emit: &mut dyn FnMut(Piece),
) -> Result<(), String> {
    let mut messages = vec![json!({"role": "system", "content": actions::about()})];
    messages.extend(
        turns.iter().map(|(mine, text)| json!({"role": if *mine { "user" } else { "assistant" }, "content": text})),
    );
    let body = json!({
        "messages": messages,
        "tools": actions::tools(),
        "tool_choice": "required",
        "parallel_tool_calls": true,
        "temperature": 0,
        "stream": true,
        "timings_per_token": true,
        "max_tokens": MAX_ACTIONS,
        "chat_template_kwargs": {"enable_thinking": false},
    })
    .to_string();
    ask(address, &body, cancel, emit)
}

fn ask(
    address: SocketAddr,
    body: &str,
    cancel: &AtomicBool,
    emit: &mut dyn FnMut(Piece),
) -> Result<(), String> {
    match exchange(address, body, cancel, emit) {
        Ok(result) => result,
        Err(_) if cancel.load(Ordering::Relaxed) => Ok(()),
        Err(_) => Err("The model stopped responding. Send the message again to restart it.".into()),
    }
}

fn exchange(
    address: SocketAddr,
    body: &str,
    cancel: &AtomicBool,
    emit: &mut dyn FnMut(Piece),
) -> io::Result<Result<(), String>> {
    let mut stream = connect(address)?;
    stream.set_read_timeout(Some(Duration::from_millis(100)))?;
    write!(
        stream,
        "POST /v1/chat/completions HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Type: application/json\r\n\
         Connection: close\r\nContent-Length: {}\r\n\r\n{body}",
        body.len()
    )?;
    let mut reader = BufReader::new(Cancellable(stream, cancel));
    let mut status = String::new();
    reader.read_line(&mut status)?;
    let mut chunked = false;
    loop {
        let mut header = String::new();
        if reader.read_line(&mut header)? == 0 {
            return Err(ErrorKind::UnexpectedEof.into());
        }
        if header.trim().is_empty() {
            break;
        }
        chunked |= header.trim().eq_ignore_ascii_case("transfer-encoding: chunked");
    }
    let mut body: Box<dyn BufRead> = if chunked {
        Box::new(BufReader::new(Chunked { inner: reader, left: 0, started: false }))
    } else {
        Box::new(reader)
    };
    if status.split_whitespace().nth(1) != Some("200") {
        let mut text = String::new();
        body.read_to_string(&mut text)?;
        return Ok(Err(server_error(&text)));
    }
    events(&mut body, emit)
}

fn server_error(text: &str) -> String {
    serde_json::from_str::<Value>(text)
        .ok()
        .and_then(|value| match value["error"]["type"].as_str() {
            Some("exceed_context_size_error") => Some("This message is too long for the model.".to_string()),
            _ => value["error"]["message"].as_str().map(|message| format!("The model could not reply: {message}")),
        })
        .unwrap_or_else(|| "The model could not reply.".into())
}

/// Parse server-sent events until `[DONE]`. A stream that ends without it was cut off.
pub(super) fn events(body: &mut dyn BufRead, emit: &mut dyn FnMut(Piece)) -> io::Result<Result<(), String>> {
    let mut line = String::new();
    let mut calls: Vec<Call> = Vec::new();
    loop {
        line.clear();
        if body.read_line(&mut line)? == 0 {
            return Err(ErrorKind::UnexpectedEof.into());
        }
        let Some(data) = line.trim_end().strip_prefix("data: ") else { continue };
        if data == "[DONE]" {
            calls.into_iter().for_each(|call| emit(Piece::Call(call)));
            return Ok(Ok(()));
        }
        let Ok(value) = serde_json::from_str::<Value>(data) else { continue };
        if !value["error"].is_null() {
            return Ok(Err(server_error(data)));
        }
        if let Some(text) = value["choices"][0]["delta"]["content"].as_str().filter(|text| !text.is_empty()) {
            emit(Piece::Text(text.into()));
        }
        // A call arrives as its name, then its arguments in fragments.
        for part in value["choices"][0]["delta"]["tool_calls"].as_array().into_iter().flatten() {
            let index = part["index"].as_u64().unwrap_or(0).min(15) as usize;
            if calls.len() <= index {
                calls.resize(index + 1, Call::default());
            }
            calls[index].name.push_str(part["function"]["name"].as_str().unwrap_or(""));
            calls[index].arguments.push_str(part["function"]["arguments"].as_str().unwrap_or(""));
        }
        let timings = &value["timings"];
        if let (Some(tokens), Some(per_second)) =
            (timings["predicted_n"].as_u64(), timings["predicted_per_second"].as_f64())
        {
            emit(Piece::Speed(Speed { tokens, per_second }));
        }
    }
}
