//! Carry blocking swarm questions to the desktop without running agent I/O on the UI thread.
use crate::{AppWindow, SwarmQuestion};
use serde::Deserialize;
use serde_json::{Value, json};
use slint::{ComponentHandle, ModelRc, VecModel};
use std::{
    io::{self, BufRead, BufReader, Write},
    process::{Command, Stdio},
    sync::mpsc::{self, Receiver, RecvTimeoutError},
    time::Duration,
};

#[derive(Deserialize, PartialEq)]
struct Question {
    id: String,
    run: String,
    role: String,
    project: String,
    question: String,
    options: Vec<String>,
}

struct Answer {
    id: String,
    text: Option<String>,
}

pub(super) fn install(ui: &AppWindow) {
    let (send, receive) = mpsc::channel();
    let weak = ui.as_weak();
    let submit = move |text| {
        let Some(ui) = weak.upgrade() else { return };
        let dialog = ui.global::<SwarmQuestion>();
        if dialog.get_working() || dialog.get_id().is_empty() {
            return;
        }
        dialog.set_error("".into());
        dialog.set_working(true);
        if send
            .send(Answer {
                id: dialog.get_id().into(),
                text,
            })
            .is_err()
        {
            dialog.set_working(false);
            dialog.set_error("The connection to the agent was lost.".into());
        }
    };
    let answer = submit.clone();
    let dialog = ui.global::<SwarmQuestion>();
    dialog.on_answer(move |text: slint::SharedString| {
        let text = text.trim();
        if !text.is_empty() {
            answer(Some(text.to_owned()));
        }
    });
    dialog.on_skip(move || submit(None));

    let weak = ui.as_weak();
    std::thread::spawn(move || {
        if let Err(error) = listen(&weak, receive) {
            eprintln!("ANGI swarm questions: {error}");
        }
    });
}

fn listen(weak: &slint::Weak<AppWindow>, answers: Receiver<Answer>) -> io::Result<()> {
    let mut child = Command::new("/usr/bin/agent")
        .args(["questions", "listen"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()?;
    let mut input = child.stdin.take().unwrap();
    let mut output = BufReader::new(child.stdout.take().unwrap());
    let mut exchange = |request: Value| -> io::Result<Value> {
        serde_json::to_writer(&mut input, &request)?;
        input.write_all(b"\n")?;
        input.flush()?;
        let mut line = String::new();
        output.read_line(&mut line)?;
        Ok(serde_json::from_str(&line)?)
    };
    let result = relay(weak, answers, &mut exchange);
    drop(input);
    let _ = child.wait();
    result
}

fn relay(
    weak: &slint::Weak<AppWindow>,
    answers: Receiver<Answer>,
    mut exchange: impl FnMut(Value) -> io::Result<Value>,
) -> io::Result<()> {
    let mut current: Option<Question> = None;
    loop {
        let next: Option<Question> = serde_json::from_value(exchange(Value::Null)?)?;
        if next != current {
            current = next;
            let presentation = current.as_ref().map(|q| {
                (
                    q.id.clone(),
                    format!("{} · {}", q.role, q.project),
                    q.question.clone(),
                    q.options.clone(),
                )
            });
            let weak = weak.clone();
            if slint::invoke_from_event_loop(move || {
                if let Some(ui) = weak.upgrade() {
                    let dialog = ui.global::<SwarmQuestion>();
                    let (id, context, question, options) = presentation.unwrap_or_default();
                    dialog.set_context(context.into());
                    dialog.set_question(question.into());
                    dialog.set_options(ModelRc::new(VecModel::from(
                        options.into_iter().map(Into::into).collect::<Vec<_>>(),
                    )));
                    dialog.set_working(false);
                    dialog.set_error("".into());
                    let closed = id.is_empty();
                    dialog.set_id(id.into());
                    if closed {
                        ui.invoke_focus_desktop();
                    }
                }
            })
            .is_err()
            {
                return Ok(());
            }
        }
        match answers.recv_timeout(Duration::from_millis(750)) {
            Ok(answer) => {
                if let Some(question) = current.as_ref().filter(|q| q.id == answer.id) {
                    let result = exchange(
                        json!({"id": answer.id, "run": question.run, "answer": answer.text}),
                    )?;
                    if let Some(error) = result["error"].as_str() {
                        let weak = weak.clone();
                        let error = error.to_owned();
                        let _ = slint::invoke_from_event_loop(move || {
                            if let Some(ui) = weak.upgrade() {
                                let dialog = ui.global::<SwarmQuestion>();
                                if dialog.get_id() == answer.id.as_str() {
                                    dialog.set_working(false);
                                    dialog.set_error(error.into());
                                }
                            }
                        });
                    }
                }
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use slint::{
        PhysicalSize,
        platform::{
            Key, Platform, PlatformError, WindowAdapter, WindowEvent,
            software_renderer::{MinimalSoftwareWindow, RepaintBufferType},
        },
    };
    use std::{cell::RefCell, rc::Rc};

    #[test]
    fn desktop_accepts_a_typed_reply_and_clears_it_for_the_next_question() {
        struct Headless(Rc<MinimalSoftwareWindow>);
        impl Platform for Headless {
            fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, PlatformError> {
                Ok(self.0.clone())
            }
        }
        let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
        slint::platform::set_platform(Box::new(Headless(window.clone()))).unwrap();
        let ui = AppWindow::new().unwrap();
        ui.show().unwrap();
        let question = ui.global::<SwarmQuestion>();
        let submitted = Rc::new(RefCell::new(Vec::new()));
        let replies = submitted.clone();
        question.on_answer(move |answer| replies.borrow_mut().push(answer.to_string()));
        let key = |text: slint::SharedString| {
            ui.window()
                .dispatch_event(WindowEvent::KeyPressed { text: text.clone() });
            ui.window()
                .dispatch_event(WindowEvent::KeyReleased { text });
        };
        question.set_context("Builder · Demo".into());
        question.set_question("Which label should the demo use?".into());
        question.set_options(ModelRc::new(VecModel::from(vec![
            "Rose".into(),
            "Moss".into(),
        ])));
        for (dark, width, height) in [(false, 1280, 720), (true, 640, 480)] {
            ui.window().set_size(PhysicalSize::new(width, height));
            ui.global::<crate::Theme>().set_dark(dark);
            question.set_id(format!("test-{dark}").into());
            slint::platform::update_timers_and_animations();
            window.draw_if_needed(|renderer| {
                let mut pixels = vec![slint::Rgb8Pixel::default(); (width * height) as usize];
                renderer.render(&mut pixels, width as usize);
                if let Some(folder) = std::env::var_os("AGX_SWARM_QUESTION_SCREENSHOTS") {
                    let image =
                        std::path::PathBuf::from(folder).join(format!("question-{dark}.ppm"));
                    let mut bytes = format!("P6\n{width} {height}\n255\n").into_bytes();
                    bytes.extend(pixels.into_iter().flat_map(|p| [p.r, p.g, p.b]));
                    std::fs::write(image, bytes).unwrap();
                }
            });
            assert!(ui.get_native_overlay_open());
            key(Key::Return.into());
            let letters = if dark { "Rose" } else { "Moss" };
            for letter in letters.chars() {
                key(letter.to_string().into());
            }
            key(Key::Return.into());
        }
        assert_eq!(*submitted.borrow(), ["Moss", "Rose"]);
        question.set_id("".into());
        assert!(!ui.get_native_overlay_open());
    }
}
