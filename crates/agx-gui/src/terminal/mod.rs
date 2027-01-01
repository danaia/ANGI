//! Lazy, native terminal sessions composed into ANGI's existing window manager.
mod frame;
mod herdr;
mod input;
mod keys;
mod render;
mod session;
#[cfg(test)]
mod tests;
mod windows;
use crate::{
    App, AppWindow, Terminal, TerminalRow,
    wm::{BORDER, Full, HEADER, Kind, Rect},
};
use alacritty_terminal::{
    grid::{Dimensions, Scroll},
    index::{Column, Direction, Line, Point, Side},
    selection::{Selection, SelectionType},
    term::{TermMode, search::RegexSearch},
};
pub(crate) use session::AgentRun;
use session::{Session, Size};
use slint::{ComponentHandle, Model, ModelRc, Timer, TimerMode, VecModel};
use std::{
    cell::RefCell,
    rc::Rc,
    sync::{
        atomic::Ordering,
        mpsc::{Receiver, TryRecvError},
    },
    time::Duration,
};
#[derive(Default)]
pub(super) struct State {
    snapshot: Option<crate::TerminalView>,
    start_directory: Option<std::path::PathBuf>,
    sessions: Vec<Session>,
    active: usize,
    rows: Rc<VecModel<TerminalRow>>,
    previous: Vec<Vec<render::Run>>,
    viewport: Option<frame::Viewport>,
    pending_frame: Option<Receiver<Option<frame::Frame>>>,
    clipboard: String,
    pub captured: bool,
    mouse_button: Option<u8>,
    search_origin: Option<Point>,
    attempted: bool,
    last_focus: bool,
    scroll_fraction: f32,
}
fn geometry(rect: Rect, terminal: &Terminal<'_>) -> (Rect, Size) {
    let top = if terminal.get_search_visible() { 78. } else { 42. };
    let metrics = terminal.get_metrics();
    let area = Rect::new(
        rect.x + BORDER + 8.,
        rect.y + HEADER + top,
        (rect.w - 2. * BORDER - 16.).max(1.),
        (rect.h - HEADER - BORDER - top - 26.).max(1.),
    );
    (
        area,
        Size {
            cols: (area.w / metrics.cell_width as f32).floor().clamp(2., 400.) as usize,
            lines: (area.h / metrics.cell_height as f32).floor().clamp(1., 160.) as usize,
            cell_width: metrics.cell_width as u16,
            cell_height: metrics.cell_height as u16,
        },
    )
}
impl State {
    fn current(&self) -> Option<&Session> {
        self.sessions.get(self.active)
    }
    fn dirty(&self) {
        if let Some(s) = self.current() {
            s.signals.dirty.store(true, Ordering::Release);
        }
    }
    fn reset_frame(&mut self) {
        self.pending_frame = None;
        self.viewport = None;
    }

    fn tabs(&self, ui: &AppWindow) {
        let labels = self
            .sessions
            .iter()
            .enumerate()
            .map(|(i, s)| {
                format!(
                    "{} · {}{}",
                    i + 1,
                    *s.signals.title.lock().unwrap(),
                    if s.signals.exited.load(Ordering::Acquire) {
                        " (exited)"
                    } else {
                        ""
                    }
                )
                .into()
            })
            .collect::<Vec<_>>();
        let global = ui.global::<Terminal>();
        if global.get_tabs().iter().collect::<Vec<_>>() != labels {
            global.set_tabs(ModelRc::new(VecModel::from(labels)));
        }
        global.set_active_tab(self.active as i32);
    }
}
impl App {
    fn terminal_tick(&mut self, ui: &AppWindow, renderer: &frame::Worker) -> bool {
        if !self.desk.is_open(self.terminal_kind) {
            if !self.terminal.sessions.is_empty() || self.terminal.attempted {
                self.terminal = State::default();
                ui.global::<Terminal>().set_rows(ModelRc::default());
            }
            return false;
        }
        let placed = self
            .view
            .scene
            .borrow()
            .windows
            .iter()
            .find(|w| w.kind == self.terminal_kind && !w.collapsed)
            .copied();
        let Some(placed) = placed else {
            if self.terminal.last_focus {
                if let Some(s) = self.terminal.current() {
                    let Some(term) = s.term.try_lock_unfair() else {
                        return false;
                    };
                    if term.mode().contains(TermMode::FOCUS_IN_OUT) {
                        s.write(b"\x1b[O".to_vec());
                    }
                }
                self.terminal.last_focus = false;
            }
            self.terminal.captured = false;
            self.terminal.mouse_button = None;
            return false;
        };
        if self.terminal.sessions.is_empty() && !self.terminal.attempted {
            self.terminal_action(ui, 0, 0);
        }
        let global = ui.global::<Terminal>();
        let (_, size) = geometry(placed.rect, &global);
        if let Some(session) = self.terminal.current()
            && self.hold_terminal_frame(self.terminal_kind, session.size != size)
        {
            return false;
        }
        let state = &mut self.terminal;
        let Some(session) = state.sessions.get_mut(state.active) else {
            return true;
        };
        if session.size != size {
            if !session.resize(size) {
                return false;
            }
            state.pending_frame = None;
            state.viewport = None;
        }
        let focused = self.desk.focused() == Some(self.terminal_kind) && !ui.get_menu_open();
        if focused != state.last_focus
            && let Some(term) = session.term.try_lock_unfair()
        {
            if term.mode().contains(TermMode::FOCUS_IN_OUT) {
                session.write(if focused { b"\x1b[I" } else { b"\x1b[O" }.to_vec());
            }
            state.last_focus = focused;
            session.signals.dirty.store(true, Ordering::Release);
        }
        global.set_focused(focused);
        let frame = match state.pending_frame.as_ref().map(Receiver::try_recv) {
            Some(Ok(frame)) => {
                state.pending_frame = None;
                if let Some(frame) = &frame {
                    state.viewport = Some(frame.viewport);
                } else {
                    session.signals.dirty.store(true, Ordering::Release);
                }
                frame
            }
            Some(Err(TryRecvError::Disconnected)) => {
                state.pending_frame = None;
                session.signals.dirty.store(true, Ordering::Release);
                None
            }
            _ => None,
        };
        if state.pending_frame.is_none()
            && (session.signals.dirty.swap(false, Ordering::AcqRel) || state.viewport.is_none())
        {
            state.pending_frame = renderer.request(session, state.viewport);
            if state.pending_frame.is_none() {
                session.signals.dirty.store(true, Ordering::Release);
            }
        }
        let Some(frame) = frame else {
            return false;
        };
        if session.starting
            && (session.signals.exited.load(Ordering::Acquire)
                || frame
                    .rows
                    .iter()
                    .flat_map(|(_, row)| row)
                    .any(|run| !run.text.trim().is_empty()))
        {
            session.starting = false;
        }
        global.set_busy(session.starting);
        let offset = frame.offset();
        if render::publish(
            &mut state.rows,
            &mut state.previous,
            frame.lines,
            frame.rows,
        ) {
            global.set_rows(ModelRc::from(state.rows.clone()));
        }
        let y = frame.cursor.line.0 + offset as i32;
        global.set_cursor_col(frame.cursor.column.0 as i32);
        global.set_cursor_row(y);
        global.set_cursor_visible(frame.show_cursor && y >= 0 && (y as usize) < frame.lines);
        global.set_title(format!("Terminal · {}", *session.signals.title.lock().unwrap()).into());
        global.set_status(
            format!(
                "{} × {}  ·  {}{}  ·  Ctrl+Shift+T new tab · Ctrl+Shift+F search",
                size.cols,
                size.lines,
                if session.signals.exited.load(Ordering::Acquire) {
                    "Exited"
                } else {
                    "Terminal"
                },
                if offset > 0 {
                    format!(" · ↑ {offset} lines")
                } else {
                    String::new()
                }
            )
            .into(),
        );
        state.tabs(ui);
        true
    }
    pub(crate) fn terminal_open_opencode(&mut self, ui: &AppWindow) {
        if !std::path::Path::new("/usr/bin/opencode").is_file() {
            self.toast(ui, "OpenCode is not installed.");
            return;
        }
        self.terminal_select(ui, crate::wm::Kind::Terminal);
        self.desk.open(self.terminal_kind);
        self.refresh(ui);
        self.terminal_action(ui, 10, 0);
    }
    /// Opens a terminal tab running an installed program, such as `btop`.
    pub(crate) fn terminal_open_program(&mut self, ui: &AppWindow, path: String, title: String) {
        self.terminal_launch(ui, |size| Session::program(size, &path, &title));
    }
    /// Shows a live btop tab, reusing it when one is already running; opens a new tab otherwise.
    /// The terminal is maximized so a full-screen monitor such as btop has at least 24 rows.
    pub(crate) fn terminal_open_btop(&mut self, ui: &AppWindow, path: &str) {
        self.terminal_select(ui, Kind::Terminal);
        self.desk.open(Kind::Terminal);
        if self.desk.fullscreen_of() != Some((Kind::Terminal, Full::Maximized)) {
            self.desk.toggle_fullscreen(Full::Maximized);
        }
        self.refresh(ui);
        // Maximized keeps the header visible; take the whole screen when the grid is too small
        // for a full-screen monitor such as btop (which wants at least 80x24).
        let grid = self
            .view
            .scene
            .borrow()
            .windows
            .iter()
            .find(|w| w.kind == Kind::Terminal)
            .map(|w| geometry(w.rect, &ui.global::<Terminal>()))
            .map(|(_, size)| size);
        if grid.is_some_and(|size| size.lines < 24 || size.cols < 80) {
            self.desk.toggle_fullscreen(Full::Screen);
            self.refresh(ui);
        }
        if let Some(index) = self.terminal.sessions.iter().position(|session| {
            session.program_path.as_deref() == Some(path)
                && !session.signals.exited.load(Ordering::Acquire)
        }) {
            self.terminal_action(ui, 1, index as i32);
            self.refresh(ui);
            return;
        }
        self.terminal_open_program(ui, path.into(), "btop".into());
    }
    pub(crate) fn terminal_open_agent(&mut self, ui: &AppWindow, prompt: String, run: AgentRun) {
        if prompt.trim().is_empty() {
            return;
        }
        self.terminal_launch(ui, |size| Session::agent(size, prompt, run));
    }
    pub(crate) fn terminal_open_tui(&mut self, ui: &AppWindow) {
        self.terminal_launch(ui, Session::tui);
    }

    /// Opens the Terminal window and adds a tab running the selected program.
    fn terminal_launch(
        &mut self,
        ui: &AppWindow,
        start: impl FnOnce(Size) -> std::io::Result<Session>,
    ) {
        self.terminal_select(ui, crate::wm::Kind::Terminal);
        self.desk.open(self.terminal_kind);
        self.refresh(ui);
        let global = ui.global::<Terminal>();
        let rect = self
            .view
            .scene
            .borrow()
            .windows
            .iter()
            .find(|w| w.kind == self.terminal_kind)
            .map(|w| w.rect)
            .unwrap_or(Rect::new(0., 0., 800., 500.));
        let (_, size) = geometry(rect, &global);
        self.terminal.attempted = true;
        match start(size) {
            Ok(session) => {
                self.terminal.sessions.push(session);
                self.terminal.active = self.terminal.sessions.len() - 1;
                self.terminal.reset_frame();
                global.set_error("".into());
                global.set_busy(true);
            }
            Err(error) => global.set_error(format!("Unable to start this tab: {error}").into()),
        }
    }
    fn terminal_action(&mut self, ui: &AppWindow, action: i32, index: i32) {
        let global = ui.global::<Terminal>();
        if matches!(action, 0..=2 | 10) && self.terminal.last_focus {
            if let Some(s) = self.terminal.current() {
                if s.term.lock().mode().contains(TermMode::FOCUS_IN_OUT) {
                    s.write(b"\x1b[O".to_vec());
                }
            }
            self.terminal.last_focus = false;
        }
        match action {
            0 | 10 => {
                self.terminal.attempted = true;
                let rect = self
                    .view
                    .scene
                    .borrow()
                    .windows
                    .iter()
                    .find(|w| w.kind == self.terminal_kind)
                    .map(|w| w.rect)
                    .unwrap_or(Rect::new(0., 0., 800., 500.));
                let (_, size) = geometry(rect, &global);
                match if action == 10 {
                    Session::opencode(size)
                } else {
                    match self
                        .terminal
                        .current()
                        .and_then(Session::working_directory)
                        .or_else(|| self.terminal.start_directory.clone())
                    {
                        Some(directory) => Session::in_directory(size, Some(directory)),
                        None => Session::new(size),
                    }
                } {
                    Ok(s) => {
                        self.terminal.sessions.push(s);
                        self.terminal.active = self.terminal.sessions.len() - 1;
                        global.set_error("".into());
                        global.set_busy(action == 10);
                    }
                    Err(e) => {
                        global.set_error(format!("Unable to start shell: {e}").into());
                        return;
                    }
                }
            }
            1 if index >= 0 && (index as usize) < self.terminal.sessions.len() => {
                self.terminal.active = index as usize
            }
            2 if index >= 0 && (index as usize) < self.terminal.sessions.len() => {
                self.terminal.sessions.remove(index as usize);
                if self.terminal.sessions.is_empty() {
                    self.desk.close(self.terminal_kind);
                    self.terminal = State::default();
                    global.set_rows(ModelRc::default());
                    self.refresh(ui);
                    return;
                }
                if (index as usize) < self.terminal.active {
                    self.terminal.active -= 1;
                }
                self.terminal.active = self.terminal.active.min(self.terminal.sessions.len() - 1);
            }
            3 => {
                if let Some(s) = self.terminal.sessions.get(self.terminal.active) {
                    if let Some(text) = s.term.lock().selection_to_string() {
                        self.terminal.clipboard = text.clone();
                        global.set_clipboard(text.into());
                        global.set_copy_serial(global.get_copy_serial() + 1);
                    }
                }
                return;
            }
            4 => {
                global.set_paste_serial(global.get_paste_serial() + 1);
                return;
            }
            5 => {
                global.set_search_visible(!global.get_search_visible());
                if !global.get_search_visible() {
                    ui.invoke_focus_desktop();
                }
                self.terminal.search_origin = None;
            }
            6 => {
                if let Some(s) = self.terminal.sessions.get(self.terminal.active) {
                    s.term.lock().scroll_display(Scroll::Bottom);
                }
            }
            7 => global.set_font_size((global.get_font_size() + index as f32).clamp(10., 26.)),
            8 | 9 => {
                self.terminal_search(ui, global.get_query().as_str(), action == 8);
                return;
            }
            _ => return,
        }
        self.terminal.reset_frame();
        self.terminal.captured = false;
        self.terminal.search_origin = None;
        self.terminal.dirty();
        self.terminal.tabs(ui);
    }
    /// Selects the scrollback and the screen.
    fn terminal_select_all(&mut self) {
        if let Some(s) = self.terminal.sessions.get(self.terminal.active) {
            let mut term = s.term.lock();
            let mut selection = Selection::new(SelectionType::Simple, Point::new(term.topmost_line(), Column(0)), Side::Left);
            selection.update(Point::new(term.bottommost_line(), term.last_column()), Side::Right);
            term.selection = Some(selection);
            drop(term);
            self.terminal.dirty();
        }
    }
    fn terminal_paste(&mut self, text: &str) {
        let text = if text.is_empty() {
            &self.terminal.clipboard
        } else {
            text
        };
        if let Some(s) = self.terminal.sessions.get(self.terminal.active) {
            let bracketed = s.term.lock().mode().contains(TermMode::BRACKETED_PASTE);
            s.write(keys::paste(text, bracketed));
        }
    }
    fn terminal_search(&mut self, ui: &AppWindow, query: &str, backwards: bool) {
        let Some(s) = self.terminal.sessions.get(self.terminal.active) else {
            return;
        };
        let mut regex = match RegexSearch::new(query) {
            Ok(regex) => regex,
            Err(_) => {
                ui.global::<Terminal>()
                    .set_status("Invalid search expression".into());
                return;
            }
        };
        let mut term = s.term.lock();
        let origin = self
            .terminal
            .search_origin
            .unwrap_or_else(|| Point::new(Line(-(term.grid().display_offset() as i32)), Column(0)));
        if let Some(found) = term.search_next(
            &mut regex,
            origin,
            if backwards {
                Direction::Left
            } else {
                Direction::Right
            },
            if backwards { Side::Left } else { Side::Right },
            None,
        ) {
            let (start, end) = (*found.start(), *found.end());
            let mut selection = Selection::new(SelectionType::Simple, start, Side::Left);
            selection.update(end, Side::Right);
            term.selection = Some(selection);
            term.scroll_to_point(start);
            self.terminal.search_origin = Some(if backwards { start } else { end });
            s.signals.dirty.store(true, Ordering::Release);
        } else {
            ui.global::<Terminal>()
                .set_status("No matching text in scrollback".into());
        }
    }
}
pub(super) fn install(ui: &AppWindow, app: &Rc<RefCell<App>>) -> Timer {
    ui.global::<Terminal>()
        .set_windows(ModelRc::from(app.borrow().terminal_views.clone()));
    let (weak, state) = (ui.as_weak(), app.clone());
    ui.global::<Terminal>().on_action(move |action, index| {
        if let (Some(ui), Ok(mut app)) = (weak.upgrade(), state.try_borrow_mut()) {
            app.terminal_action(&ui, action, index);
        }
    });
    let (weak, state) = (ui.as_weak(), app.clone());
    ui.global::<crate::EditMenu>().on_terminal_command(move |command| {
        if let (Some(ui), Ok(mut app)) = (weak.upgrade(), state.try_borrow_mut()) {
            match command.as_str() {
                "copy" => app.terminal_action(&ui, 3, 0),
                "paste" => app.terminal_action(&ui, 4, 0),
                _ => app.terminal_select_all(),
            }
        }
    });
    let state = app.clone();
    ui.global::<Terminal>().on_paste(move |text| {
        if let Ok(mut app) = state.try_borrow_mut() {
            app.terminal_paste(&text);
        }
    });
    let (weak, state) = (ui.as_weak(), app.clone());
    ui.global::<Terminal>().on_search(move |query, back| {
        if let (Some(ui), Ok(mut app)) = (weak.upgrade(), state.try_borrow_mut()) {
            app.terminal_search(&ui, &query, back);
        }
    });
    let timer = Timer::default();
    let renderer = frame::Worker::start();
    let (weak, state) = (ui.as_weak(), app.clone());
    timer.start(TimerMode::Repeated, Duration::from_millis(16), move || {
        if let (Some(ui), Ok(mut app)) = (weak.upgrade(), state.try_borrow_mut()) {
            app.terminal_windows_tick(&ui, &renderer);
        }
    });
    timer
}
