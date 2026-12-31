//! One Action mode turn: ask the model for changes, apply the ones that pass `actions::plan`, and undo them.
use super::{
    Event, State, Turn,
    actions::{self, desktop, journal::Journal},
    describe, row, stream,
};
use crate::{AppWindow, LocalChat};
use slint::{ComponentHandle, Model as _};
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    time::Instant,
};

/// What a turn did, and whether to offer Agent Angi the request.
struct Outcome {
    text: String,
    change: i32,
    handoff: bool,
}

/// Earlier requests the model is reminded of, for "make it green instead". A request and its result each.
const REMEMBERED: usize = 6;

impl State {
    pub(super) fn act(&mut self, ui: &AppWindow, text: &str) {
        let (chat, text) = (ui.global::<LocalChat>(), text.trim());
        if text.is_empty() || self.turn.is_some() {
            return;
        }
        let Some(model) = self.models.get(chat.get_model_index() as usize).cloned() else { return };
        self.rows.push(row(true, false, text, String::new()));
        if let Some(all) = actions::plain_undo(text) {
            let result = self.undo_latest(ui, all);
            return self.answer(ui, text, result, 0, String::new());
        }
        let now = match desktop::read(ui, None) {
            Ok(now) => now,
            Err(error) => return self.rows.push(row(false, true, &error, String::new())),
        };
        let (sender, events) = mpsc::channel();
        let cancel = Arc::new(AtomicBool::new(false));
        let (server, program, stop) = (self.server.clone(), self.program.clone(), cancel.clone());
        let mut turns = self.acted.clone();
        let request = text.to_string();
        std::thread::spawn(move || {
            let address = server
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .ensure(&program, &model, &stop);
            let result = address.and_then(|address| {
                let _ = sender.send(Event::Loaded);
                let (mut now, volume) = (now, crate::sound::level());
                if let Some(volume) = volume {
                    now.insert("volume".into(), volume.into());
                }
                let _ = sender.send(Event::Volume(volume));
                turns.push((true, actions::with_state(&request, &now)));
                stream::act(address, &turns, &stop, &mut |piece| {
                    let _ = sender.send(Event::Piece(piece));
                })
            });
            let _ = sender.send(Event::Done(result));
        });
        self.turn = Some(Turn { request: Some(text.into()), ..Turn::new(cancel, events) });
        self.last_used = Instant::now();
        chat.set_phase("loading".into());
    }

    /// The model has finished choosing. Nothing is changed when the person pressed Stop.
    pub(super) fn acted(&mut self, ui: &AppWindow, turn: Turn, request: &str, result: Result<(), String>) {
        if turn.cancel.load(Ordering::Relaxed) {
            return self.answer(ui, request, "Stopped. Nothing was changed.".into(), 0, String::new());
        }
        if let Err(error) = result {
            return self.rows.push(row(false, true, &error, String::new()));
        }
        let mut calls = turn.calls;
        let outcome = match actions::check(request, &mut calls) {
            Ok(()) => self.carry_out(ui, &calls, turn.volume),
            Err((text, handoff)) => Ok(Outcome { text, change: 0, handoff }),
        };
        match outcome {
            Ok(done) => {
                self.answer(ui, request, done.text, done.change, describe(turn.speed));
                let last = self.rows.row_count() - 1;
                if let Some(mut message) = self.rows.row_data(last).filter(|_| done.handoff) {
                    message.handoff = request.into();
                    self.rows.set_row_data(last, message);
                }
            }
            Err(error) => self.rows.push(row(false, true, &error, String::new())),
        }
    }

    fn carry_out(
        &mut self,
        ui: &AppWindow,
        calls: &[actions::Call],
        volume: Option<i32>,
    ) -> Result<Outcome, String> {
        if calls.is_empty() {
            return Err("I couldn't work out that change, so nothing was changed. Try saying it another way.".into());
        }
        let mut text = Vec::new();
        let mut now = desktop::read(ui, volume)?;
        let mut plan = actions::plan(calls, &now);
        if let Some(all) = plan.undo {
            text.push(self.undo_latest(ui, all));
            now = desktop::read(ui, volume)?;
            plan = actions::plan(calls, &now);
        }
        let mut change = 0;
        if !plan.changes.is_empty() {
            let unsaved = |error| format!("I changed nothing, because the undo record can't be saved: {error}.");
            let mut journal = Journal::load().map_err(unsaved)?;
            // Record first: a change that could not be undone must not be made.
            change = journal.add(&plan.done.join(" "), &now, plan.changes.clone());
            journal.save().map_err(unsaved)?;
            if let Err(error) = desktop::apply(ui, &plan.changes) {
                journal.changes.retain(|entry| entry.id != change);
                let _ = journal.save();
                return Err(error);
            }
        }
        text.extend(plan.done);
        text.extend(plan.refused);
        Ok(Outcome { text: text.join("\n\n"), change, handoff: plan.handoff })
    }

    fn undo_latest(&mut self, ui: &AppWindow, all: bool) -> String {
        let ids = match Journal::load() {
            Ok(journal) if all => {
                journal.changes.iter().filter(|change| !change.undone).map(|change| change.id).collect()
            }
            Ok(journal) => journal.last().map(|change| vec![change.id]).unwrap_or_default(),
            Err(error) => return format!("I can't read the undo record: {error}."),
        };
        self.undo(ui, &ids)
    }

    /// Put back what the changes `ids` replaced, and say what happened.
    fn undo(&mut self, ui: &AppWindow, ids: &[i32]) -> String {
        if ids.is_empty() {
            return "There is nothing to undo.".into();
        }
        let attempt = || -> Result<String, String> {
            let failed = |error| format!("I couldn't undo that: {error}.");
            let mut journal = Journal::load().map_err(failed)?;
            let named = journal.changes.iter().rev().find(|change| ids.contains(&change.id));
            let named = named.map(|change| change.text.clone()).unwrap_or_default();
            let (restore, kept) = journal.undo(ids, &desktop::read(ui, None)?);
            desktop::apply(ui, &restore)?;
            journal.save().map_err(failed)?;
            let mut text = match (restore.is_empty(), ids.len()) {
                (true, _) => "I left things as they are.".to_string(),
                (_, 1) => format!("Undone: {named}"),
                (_, count) => format!("Undid {count} changes."),
            };
            if kept > 0 {
                text.push_str(" Something was changed again since, so I kept the newer setting.");
            }
            Ok(text)
        };
        let text = attempt().unwrap_or_else(|error| error);
        self.show_changes(&ui.global::<LocalChat>());
        text
    }

    /// The Undo button under a change.
    pub(super) fn undo_one(&mut self, ui: &AppWindow, id: i32) {
        if self.turn.is_some() {
            return;
        }
        let text = self.undo(ui, &[id]);
        self.remember("Undo that change.", &text);
        if !text.starts_with("Undone:") || self.rows.row_count() == 0 {
            self.rows.push(row(false, false, &text, String::new()));
        }
    }

    fn remember(&mut self, request: &str, text: &str) {
        for turns in [&mut self.acted, &mut self.history] {
            turns.extend([(true, request.to_string()), (false, text.to_string())]);
        }
        let extra = self.acted.len().saturating_sub(REMEMBERED);
        self.acted.drain(..extra);
    }

    fn answer(&mut self, ui: &AppWindow, request: &str, text: String, change: i32, note: String) {
        self.remember(request, &text);
        let mut message = row(false, false, &text, note);
        message.change = change;
        self.rows.push(message);
        self.show_changes(&ui.global::<LocalChat>());
    }

    /// Match the Undo buttons to the record, which another desktop or an earlier session may have changed.
    pub(super) fn show_changes(&self, chat: &LocalChat) {
        let journal = Journal::load().unwrap_or_default();
        for index in 0..self.rows.row_count() {
            let Some(mut message) = self.rows.row_data(index).filter(|message| message.change != 0) else { continue };
            let undone = journal.changes.iter().find(|change| change.id == message.change).is_none_or(|c| c.undone);
            if message.undone != undone {
                message.undone = undone;
                self.rows.set_row_data(index, message);
            }
        }
        let last = journal.last();
        chat.set_last_change(last.map_or(0, |change| change.id));
        chat.set_last_change_text(last.map(|change| change.text.as_str()).unwrap_or_default().into());
    }
}

/// Put a request Action mode can't carry out in Agent Angi's OS composer. The person reviews and sends it.
pub(super) fn hand_off(ui: &AppWindow, request: &str) {
    let scope = ui.global::<crate::AgentScope>();
    let draft = scope.get_os_draft();
    if !draft.contains(request) {
        let text = if draft.trim().is_empty() { request.into() } else { format!("{draft}\n\n{request}") };
        scope.set_os_draft(text.into());
    }
    scope.set_mode("os".into());
}
