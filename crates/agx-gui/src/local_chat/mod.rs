//! Local Chat: talk to the language models stored on this device. The desktop keeps the conversation in
//! memory; `server.rs` owns the model process, `stream.rs` the replies, `models.rs` the model list, and
//! `guide.rs` what the models are told about ANGI. In Action mode `acting.rs` runs the turn and `actions/`
//! decides what a model may change.
mod acting;
mod actions;
mod guide;
#[cfg(test)]
mod guide_tests;
mod models;
mod server;
mod stream;
#[cfg(test)]
mod tests;

use crate::{App, AppWindow, LocalChat, LocalMessage, wm::Kind};
use models::Model;
use slint::{ComponentHandle, Model as _, ModelRc, Timer, TimerMode, VecModel};
use std::{
    cell::RefCell,
    path::PathBuf,
    rc::Rc,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    time::{Duration, Instant},
};
use stream::{Piece, Speed};

const MODELS: &str = "/var/lib/agx-data/models";
const SERVER: &str = "/var/lib/agx-data/llama/llama-server";
/// Repaint a growing reply a few times a second; the model needs the GPU more than the text does.
const TICK: Duration = Duration::from_millis(125);
/// Give the memory back when the window stays open but unused. The next message loads the model again.
const IDLE: Duration = Duration::from_secs(10 * 60);

enum Event {
    Loaded,
    /// The output volume when an Action turn began; `None` without a sound output.
    Volume(Option<i32>),
    Piece(Piece),
    Done(Result<(), String>),
}

struct Turn {
    cancel: Arc<AtomicBool>,
    events: mpsc::Receiver<Event>,
    text: String,
    speed: Speed,
    /// The request, when this is an Action turn.
    request: Option<String>,
    calls: Vec<actions::Call>,
    volume: Option<i32>,
}

impl Turn {
    fn new(cancel: Arc<AtomicBool>, events: mpsc::Receiver<Event>) -> Self {
        Self {
            cancel,
            events,
            text: String::new(),
            speed: Speed::default(),
            request: None,
            calls: Vec::new(),
            volume: None,
        }
    }
}

struct State {
    models: Vec<Model>,
    folder: PathBuf,
    program: PathBuf,
    server: Arc<Mutex<server::Server>>,
    rows: Rc<VecModel<LocalMessage>>,
    /// What the model is told: only completed exchanges and the message being answered.
    history: Vec<(bool, String)>,
    /// The latest Action requests and results.
    acted: Vec<(bool, String)>,
    turn: Option<Turn>,
    open: bool,
    loaded: bool,
    last_used: Instant,
}

fn path(variable: &str, default: &str) -> PathBuf {
    std::env::var_os(variable).map_or_else(|| default.into(), PathBuf::from)
}

fn row(mine: bool, failed: bool, text: &str, note: String) -> LocalMessage {
    LocalMessage {
        mine,
        failed,
        text: text.into(),
        markdown: if mine || failed { ModelRc::default() } else { crate::agent_markdown::parse(text) },
        note: note.into(),
        change: 0,
        undone: false,
        handoff: Default::default(),
    }
}

fn describe(speed: Speed) -> String {
    if speed.tokens == 0 {
        return String::new();
    }
    let unit = if speed.tokens == 1 { "token" } else { "tokens" };
    format!("{:.1} tokens/s · {} {unit}", speed.per_second, speed.tokens)
}

impl State {
    fn new() -> Self {
        Self {
            models: Vec::new(),
            folder: path("AGX_LOCAL_MODELS", MODELS),
            program: path("AGX_LLAMA_SERVER", SERVER),
            server: Arc::default(),
            rows: Rc::default(),
            history: Vec::new(),
            acted: Vec::new(),
            turn: None,
            open: false,
            loaded: false,
            last_used: Instant::now(),
        }
    }

    /// Look for models whenever the window opens, keeping the current choice if it is still there.
    fn opened(&mut self, chat: &LocalChat) {
        self.open = true;
        let current = self.models.get(chat.get_model_index() as usize).map(|model| model.path.clone());
        self.models = if self.program.is_file() { models::discover(&self.folder) } else { Vec::new() };
        let index = current
            .and_then(|path| self.models.iter().position(|model| model.path == path))
            .unwrap_or_else(|| models::preferred(&self.models, models::available_memory()));
        let names: Vec<slint::SharedString> = self.models.iter().map(|model| model.name.as_str().into()).collect();
        chat.set_models(ModelRc::new(VecModel::from(names)));
        chat.set_model_index(index as i32);
        self.show_changes(chat);
    }

    /// Free the model's memory. The process may still be loading, so never wait for it on the UI thread.
    fn unload(&mut self) {
        self.loaded = false;
        let server = self.server.clone();
        crate::session_refresh::spawn_cleanup(move || {
            server.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).stop();
        });
    }

    fn send(&mut self, chat: &LocalChat, text: &str) {
        let text = text.trim();
        let Some(model) = self.models.get(chat.get_model_index() as usize).cloned() else { return };
        if text.is_empty() || self.turn.is_some() {
            return;
        }
        self.history.push((true, text.into()));
        self.rows.push(row(true, false, text, String::new()));
        let (sender, events) = mpsc::channel();
        let cancel = Arc::new(AtomicBool::new(false));
        let (server, program, turns, stop) =
            (self.server.clone(), self.program.clone(), self.history.clone(), cancel.clone());
        std::thread::spawn(move || {
            let address = server
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .ensure(&program, &model, &stop);
            let result = address.and_then(|address| {
                let _ = sender.send(Event::Loaded);
                stream::reply(address, &turns, &stop, &mut |piece| {
                    let _ = sender.send(Event::Piece(piece));
                })
            });
            let _ = sender.send(Event::Done(result));
        });
        self.turn = Some(Turn::new(cancel, events));
        self.last_used = Instant::now();
        chat.set_phase("loading".into());
    }

    fn stop(&self) {
        if let Some(turn) = &self.turn {
            turn.cancel.store(true, Ordering::Relaxed);
        }
    }

    fn clear(&mut self, chat: &LocalChat) {
        self.stop();
        // Dropping the receiver discards whatever the stopped reply still sends.
        self.turn = None;
        self.history.clear();
        self.acted.clear();
        self.rows.set_vec(Vec::new());
        chat.set_phase("".into());
        self.show_changes(chat);
    }

    /// Apply what the worker has sent since the last tick.
    fn advance(&mut self, ui: &AppWindow) {
        let chat = ui.global::<LocalChat>();
        let Some(turn) = &mut self.turn else { return };
        let started = !turn.text.is_empty();
        let (mut grew, mut done) = (false, None);
        loop {
            match turn.events.try_recv() {
                Ok(Event::Loaded) => {
                    self.loaded = true;
                    chat.set_phase("replying".into());
                }
                Ok(Event::Piece(Piece::Text(text))) => {
                    turn.text.push_str(&text);
                    grew = true;
                }
                Ok(Event::Piece(Piece::Speed(speed))) => turn.speed = speed,
                Ok(Event::Piece(Piece::Call(call))) => turn.calls.push(call),
                Ok(Event::Volume(volume)) => turn.volume = volume,
                Ok(Event::Done(result)) => done = Some(result),
                Err(mpsc::TryRecvError::Empty) => break,
                Err(mpsc::TryRecvError::Disconnected) => {
                    done.get_or_insert_with(|| Err("The reply stopped unexpectedly.".into()));
                    break;
                }
            }
        }
        if !grew && done.is_none() {
            return;
        }
        // Action mode words its own results; anything the model writes there is not shown.
        if !turn.text.is_empty() && turn.request.is_none() {
            let message = row(false, false, &turn.text, describe(turn.speed));
            if started {
                self.rows.set_row_data(self.rows.row_count() - 1, message);
            } else {
                self.rows.push(message);
            }
        }
        let Some(result) = done else { return };
        let mut turn = self.turn.take().expect("a turn is in progress");
        self.last_used = Instant::now();
        chat.set_phase("".into());
        if let Some(request) = turn.request.take() {
            return self.acted(ui, turn, &request, result);
        }
        if turn.text.is_empty() {
            // Nothing was answered; do not leave two questions in a row for the model.
            self.history.pop();
        } else {
            self.history.push((false, turn.text));
        }
        if let Err(error) = result
            && !error.is_empty()
        {
            self.rows.push(row(false, true, &error, String::new()));
        }
    }
}

pub(super) fn install(ui: &AppWindow, app: &Rc<RefCell<App>>) -> Timer {
    let state = Rc::new(RefCell::new(State::new()));
    let chat = ui.global::<LocalChat>();
    chat.set_messages(ModelRc::from(state.borrow().rows.clone()));
    macro_rules! on {
        ($callback:ident, |$state:ident, $chat:ident $(, $arg:ident)*| $body:expr) => {{
            let (weak, state) = (ui.as_weak(), state.clone());
            chat.$callback(move |$($arg),*| {
                if let (Some(ui), Ok(mut $state)) = (weak.upgrade(), state.try_borrow_mut()) {
                    let $chat = ui.global::<LocalChat>();
                    $body;
                }
            });
        }};
    }
    {
        let (weak, state) = (ui.as_weak(), state.clone());
        chat.on_send(move |text| {
            let (Some(ui), Ok(mut state)) = (weak.upgrade(), state.try_borrow_mut()) else { return };
            let chat = ui.global::<LocalChat>();
            if chat.get_acting() { state.act(&ui, &text) } else { state.send(&chat, &text) }
        });
    }
    {
        let (weak, state) = (ui.as_weak(), state.clone());
        chat.on_undo(move |change| {
            if let (Some(ui), Ok(mut state)) = (weak.upgrade(), state.try_borrow_mut()) {
                state.undo_one(&ui, change);
            }
        });
    }
    {
        let state = state.clone();
        chat.on_stop(move || state.borrow().stop());
    }
    on!(on_new_chat, |state, chat| state.clear(&chat));
    // The next message loads the chosen model; until then the old one only holds memory.
    on!(on_model_selected, |state, _chat| state.unload());
    {
        let (weak, app) = (ui.as_weak(), app.clone());
        chat.on_activate(move || {
            if let (Some(ui), Ok(mut app)) = (weak.upgrade(), app.try_borrow_mut())
                && app.desk.focused() != Some(Kind::LocalChat)
            {
                app.desk.focus(Kind::LocalChat);
                app.refresh(&ui);
            }
        });
    }
    {
        let (weak, app) = (ui.as_weak(), app.clone());
        chat.on_hand_off(move |request| {
            if let (Some(ui), Ok(mut app)) = (weak.upgrade(), app.try_borrow_mut()) {
                acting::hand_off(&ui, &request);
                app.desk.open(Kind::AgentAngi);
                app.refresh(&ui);
            }
        });
    }
    let timer = Timer::default();
    let (weak, app) = (ui.as_weak(), app.clone());
    timer.start(TimerMode::Repeated, TICK, move || {
        let (Some(ui), Ok(app), Ok(mut state)) = (weak.upgrade(), app.try_borrow(), state.try_borrow_mut()) else {
            return;
        };
        let (chat, open) = (ui.global::<LocalChat>(), app.desk.is_open(Kind::LocalChat));
        if open && !state.open {
            state.opened(&chat);
        } else if !open && state.open {
            state.open = false;
            state.stop();
            state.unload();
        }
        drop(app);
        state.advance(&ui);
        if state.loaded && state.turn.is_none() && state.last_used.elapsed() > IDLE {
            state.unload();
        }
    });
    timer
}
