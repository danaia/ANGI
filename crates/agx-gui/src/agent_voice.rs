//! Dictation for the Agent Angi message box: record, show the live waveform, transcribe.
//!
//! Click the microphone to start and again to stop; the words are appended to the message for the
//! person to edit before sending. Capture is in `audio`, calls to the agent runtime (which owns the
//! credentials and the saved engine) are in `cloud`, and the first-use choice between an OpenAI key
//! and an on-device model is `setup`. Every transcription carries its recording's number, so a
//! cancelled or replaced recording can never write into the message.
mod audio;
mod cloud;
mod setup;

use crate::{AgentChat, AgentScope, AgentVoice, AppWindow};
use audio::Heard;
use cloud::Refusal;
use setup::Update;
use slint::{ComponentHandle, ModelRc, SharedString, Timer, TimerMode, VecModel};
use std::{
    cell::RefCell,
    collections::VecDeque,
    rc::Rc,
    sync::mpsc::{self, Receiver, Sender, TryRecvError},
    time::{Duration, Instant},
};

/// Levels kept for the waveform; the bar draws as many of the newest as its width holds.
const COLUMNS: usize = 240;

struct Transcribed(u64, Result<String, Refusal>, Vec<u8>);

#[derive(Default)]
struct Recording {
    id: u64,
    stop_capture: Option<Sender<()>>,
    stop_transcription: Option<Sender<()>>,
    mode: SharedString,
    discarded: bool,
    started: Option<Instant>,
    heard: Option<Receiver<Heard>>,
    levels: VecDeque<f32>,
    /// The last recording, kept while the engine is chosen so nothing has to be said twice.
    retry: Option<Vec<u8>>,
}

pub(super) fn install(ui: &AppWindow) -> Timer {
    let state = Rc::new(RefCell::new(Recording::default()));
    let (transcripts, finished) = mpsc::channel::<Transcribed>();
    let (setups, updates) = mpsc::channel::<Update>();
    let voice = ui.global::<AgentVoice>();

    let (weak, shared, tx) = (ui.as_weak(), state.clone(), setups.clone());
    voice.on_toggle(move || {
        let Some(ui) = weak.upgrade() else {
            return;
        };
        let (voice, mut rec) = (ui.global::<AgentVoice>(), shared.borrow_mut());
        match voice.get_state().as_str() {
            // With nothing set up, the click opens the choice at once instead of recording.
            "idle" if !voice.get_configured() => setup::open(&voice, &tx),
            "idle" => begin(&voice, &mut rec, ui.global::<AgentScope>().get_mode()),
            "listening" => end_recording(&voice, &mut rec),
            _ => {}
        }
    });

    let (weak, shared) = (ui.as_weak(), state.clone());
    voice.on_cancel(move || {
        let Some(ui) = weak.upgrade() else {
            return;
        };
        discard(&ui.global::<AgentVoice>(), &mut shared.borrow_mut());
    });

    let (weak, tx) = (ui.as_weak(), setups.clone());
    voice.on_open_setup(move || {
        let Some(ui) = weak.upgrade() else {
            return;
        };
        setup::open(&ui.global::<AgentVoice>(), &tx);
    });

    let (weak, shared) = (ui.as_weak(), state.clone());
    voice.on_close_setup(move || {
        let Some(ui) = weak.upgrade() else {
            return;
        };
        let voice = ui.global::<AgentVoice>();
        if voice.get_working().is_empty() {
            voice.set_setup_open(false);
            voice.set_pending(false);
            shared.borrow_mut().retry = None;
        }
    });

    let (weak, tx) = (ui.as_weak(), setups.clone());
    voice.on_choose(move |id, key| {
        let Some(ui) = weak.upgrade() else {
            return;
        };
        setup::choose(&ui.global::<AgentVoice>(), &id, &key, &tx);
    });

    setup::refresh(&setups);
    let (weak, timer) = (ui.as_weak(), Timer::default());
    timer.start(TimerMode::Repeated, Duration::from_millis(50), move || {
        let Some(ui) = weak.upgrade() else {
            return;
        };
        let (voice, mut rec) = (ui.global::<AgentVoice>(), state.borrow_mut());
        pump_audio(&voice, &mut rec, &transcripts);
        while let Ok(Transcribed(id, result, wav)) = finished.try_recv() {
            if id == rec.id {
                rec.stop_transcription = None;
                if rec.discarded {
                    voice.set_state("idle".into());
                } else {
                    settle(&ui, &voice, &mut rec, result, wav, &setups);
                }
            }
        }
        while let Ok(update) = updates.try_recv() {
            apply(&voice, &mut rec, update, &transcripts);
        }
    });
    timer
}

fn raise(voice: &AgentVoice<'_>, message: &str) {
    voice.set_alert(message.into());
}

fn show_levels(voice: &AgentVoice<'_>, levels: &VecDeque<f32>) {
    voice.set_levels(ModelRc::new(VecModel::from(
        levels.iter().copied().collect::<Vec<_>>(),
    )));
}

fn begin(voice: &AgentVoice<'_>, rec: &mut Recording, mode: SharedString) {
    voice.set_alert("".into());
    rec.id += 1;
    rec.retry = None;
    rec.mode = mode;
    rec.discarded = false;
    let (heard, hear) = mpsc::channel();
    rec.stop_capture = Some(audio::record(heard));
    rec.heard = Some(hear);
    rec.started = Some(Instant::now());
    rec.levels = VecDeque::from(vec![0.0; COLUMNS]);
    show_levels(voice, &rec.levels);
    voice.set_seconds(0);
    voice.set_state("listening".into());
}

fn end_recording(voice: &AgentVoice<'_>, rec: &mut Recording) {
    // Disconnect the stop channel. Keep waiting for cleanup before allowing another capture.
    rec.stop_capture = None;
    voice.set_state("transcribing".into());
}

fn discard(voice: &AgentVoice<'_>, rec: &mut Recording) {
    rec.discarded = true;
    rec.retry = None;
    voice.set_pending(false);
    if rec.heard.is_some() {
        end_recording(voice, rec);
    }
    rec.stop_transcription = None;
}

fn transcribe(
    voice: &AgentVoice<'_>,
    rec: &mut Recording,
    wav: Vec<u8>,
    transcripts: &Sender<Transcribed>,
) {
    voice.set_state("transcribing".into());
    let (stop, requests) = mpsc::channel();
    rec.stop_transcription = Some(stop);
    let (id, tx) = (rec.id, transcripts.clone());
    std::thread::spawn(move || {
        let result = cloud::transcribe(&wav, &requests);
        let _ = tx.send(Transcribed(id, result, wav));
    });
}

/// Move the waveform along, keep the clock, and take the finished recording when there is one.
fn pump_audio(voice: &AgentVoice<'_>, rec: &mut Recording, transcripts: &Sender<Transcribed>) {
    let Some(heard) = rec.heard.take() else {
        return;
    };
    let mut moved = false;
    let result = loop {
        match heard.try_recv() {
            Ok(Heard::Level(level)) => {
                // Quick to rise, slow to fall, so the dots ripple instead of flicker.
                let smoothed = level.max(rec.levels.back().copied().unwrap_or(0.0) * 0.55);
                rec.levels.pop_front();
                rec.levels.push_back(smoothed);
                moved = true;
            }
            Ok(Heard::Finished(result)) => break Some(result),
            Err(TryRecvError::Disconnected) => {
                break Some(Err(std::io::ErrorKind::BrokenPipe.into()));
            }
            Err(TryRecvError::Empty) => break None,
        }
    };
    if moved {
        show_levels(voice, &rec.levels);
    }
    let Some(result) = result else {
        rec.heard = Some(heard);
        if let Some(started) = rec.started.filter(|_| voice.get_state() == "listening") {
            voice.set_seconds(started.elapsed().as_secs() as i32);
        }
        return;
    };
    rec.stop_capture = None;
    rec.started = None;
    if rec.discarded {
        voice.set_state("idle".into());
        return;
    }
    let message = match result {
        Err(_) => {
            "The microphone stopped responding. Check the input in Sound settings and try again."
        }
        Ok(samples) if samples.len() < audio::MIN_SAMPLES => {
            "That was too short. Click the microphone, speak, then click it again."
        }
        Ok(samples) if audio::is_silent(&samples) => {
            "No sound was picked up. Check that your microphone is connected and unmuted."
        }
        Ok(samples) => {
            transcribe(voice, rec, audio::wav(&samples), transcripts);
            return;
        }
    };
    voice.set_state("idle".into());
    raise(voice, message);
}

fn append_transcript(ui: &AppWindow, voice: &AgentVoice<'_>, mode: &str, text: &str) {
    let scope = ui.global::<AgentScope>();
    let chat = ui.global::<AgentChat>();
    let draft = match mode {
        "chat" => chat.get_draft(),
        "project" => scope.get_project_draft(),
        _ => scope.get_os_draft(),
    };
    let updated = if draft.is_empty() || draft.ends_with(char::is_whitespace) {
        format!("{draft}{text}")
    } else {
        format!("{draft} {text}")
    };
    match mode {
        "chat" => chat.set_draft(updated.into()),
        "project" => scope.set_project_draft(updated.into()),
        _ => scope.set_os_draft(updated.into()),
    }
    if scope.get_mode() == mode {
        voice.set_serial(voice.get_serial() + 1);
    }
}

/// A transcription came back: the words, the setup overlay when no engine is chosen, or an alert.
fn settle(
    ui: &AppWindow,
    voice: &AgentVoice<'_>,
    rec: &mut Recording,
    result: Result<String, Refusal>,
    wav: Vec<u8>,
    setups: &Sender<Update>,
) {
    voice.set_state("idle".into());
    match result {
        Ok(text) if text.is_empty() => {
            rec.retry = None;
            raise(
                voice,
                "No words were recognised. Try again a little closer to the microphone.",
            );
        }
        Ok(text) => {
            rec.retry = None;
            append_transcript(ui, voice, rec.mode.as_str(), &text);
        }
        Err(refusal) if matches!(refusal.code.as_str(), "choose-engine" | "needs-key") => {
            // Keep the recording and let the person choose how it is transcribed.
            rec.retry = Some(wav);
            voice.set_pending(true);
            setup::open(voice, setups);
            if refusal.code == "needs-key" {
                voice.set_setup_error(refusal.message.into());
            }
        }
        Err(refusal) => {
            rec.retry = None;
            raise(voice, &refusal.message);
        }
    }
}

fn apply(
    voice: &AgentVoice<'_>,
    rec: &mut Recording,
    update: Update,
    transcripts: &Sender<Transcribed>,
) {
    match update {
        Update::Options(Ok(options)) => setup::show(voice, &options),
        Update::Options(Err(refusal)) => voice.set_setup_error(refusal.message.into()),
        Update::Progress(fraction) => voice.set_progress(fraction),
        Update::Chosen(result) => {
            voice.set_working("".into());
            voice.set_progress(0.0);
            match result {
                Err(refusal) => voice.set_setup_error(refusal.message.into()),
                Ok(()) => {
                    voice.set_configured(true);
                    voice.set_setup_open(false);
                    voice.set_pending(false);
                    if let Some(wav) = rec.retry.take() {
                        transcribe(voice, rec, wav, transcripts);
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use slint::platform::{
        Platform, PlatformError, WindowAdapter,
        software_renderer::{MinimalSoftwareWindow, RepaintBufferType},
    };

    struct Headless;

    impl Platform for Headless {
        fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, PlatformError> {
            Ok(MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer))
        }
    }

    #[test]
    fn repeated_transcripts_join_only_the_drafts_that_started_them() {
        slint::platform::set_platform(Box::new(Headless)).unwrap();
        let ui = AppWindow::new().unwrap();
        let voice = ui.global::<AgentVoice>();
        let scope = ui.global::<AgentScope>();
        let chat = ui.global::<AgentChat>();
        scope.set_mode("chat".into());
        scope.set_project_draft("Project ".into());

        for mode in ["os", "project", "chat"] {
            for text in ["one", "two", "three"] {
                append_transcript(&ui, &voice, mode, &format!("{mode} {text}"));
            }
        }

        assert_eq!(scope.get_os_draft(), "os one os two os three");
        assert_eq!(
            scope.get_project_draft(),
            "Project project one project two project three"
        );
        assert_eq!(chat.get_draft(), "chat one chat two chat three");
        assert_eq!(voice.get_serial(), 3);
    }
}
