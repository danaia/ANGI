//! Capture Alacritty damage and prepare changed rows on one desktop worker.
use super::{
    render::{self, Run},
    session::{Proxy, Session},
};
use alacritty_terminal::{
    Term,
    grid::Dimensions,
    index::{Column, Line, Point},
    selection::SelectionRange,
    sync::FairMutex,
    term::{TermDamage, TermMode, cell::Cell, color::Colors},
};
use std::sync::{
    Arc,
    mpsc::{self, Receiver, SyncSender},
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct Viewport {
    offset: usize,
    selection: Option<SelectionRange>,
}

pub(super) struct Frame {
    pub viewport: Viewport,
    pub cursor: Point,
    pub show_cursor: bool,
    pub lines: usize,
    pub rows: Vec<(usize, Vec<Run>)>,
}

impl Frame {
    pub fn offset(&self) -> usize {
        self.viewport.offset
    }
}

struct Snapshot {
    viewport: Viewport,
    colors: Colors,
    cursor: Point,
    show_cursor: bool,
    lines: usize,
    rows: Vec<(usize, Vec<Cell>)>,
}

impl Snapshot {
    fn capture(term: &mut Term<Proxy>, previous: Option<Viewport>) -> Self {
        let content = term.renderable_content();
        let viewport = Viewport {
            offset: content.display_offset,
            selection: content.selection,
        };
        let (colors, cursor) = (*content.colors, content.cursor.point);
        let show_cursor = content.mode.contains(TermMode::SHOW_CURSOR);
        let lines = term.screen_lines();
        let damaged = match term.damage() {
            TermDamage::Partial(rows) if previous == Some(viewport) => {
                rows.map(|row| row.line).collect::<Vec<_>>()
            }
            _ => (0..lines).collect(),
        };
        term.reset_damage();
        let grid = term.grid();
        let rows = damaged
            .into_iter()
            .map(|y| {
                let line = Line(y as i32 - viewport.offset as i32);
                (y, grid[line][..Column(term.columns())].to_vec())
            })
            .collect();
        Self {
            viewport,
            colors,
            cursor,
            show_cursor,
            lines,
            rows,
        }
    }

    fn render(self) -> Frame {
        let rows = self
            .rows
            .into_iter()
            .map(|(y, cells)| {
                let line = Line(y as i32 - self.viewport.offset as i32);
                (
                    y,
                    render::row_runs(&cells, line, &self.colors, self.viewport.selection),
                )
            })
            .collect();
        Frame {
            viewport: self.viewport,
            cursor: self.cursor,
            show_cursor: self.show_cursor,
            lines: self.lines,
            rows,
        }
    }
}

struct Job {
    terminal: Arc<FairMutex<Term<Proxy>>>,
    previous: Option<Viewport>,
    reply: SyncSender<Option<Frame>>,
}

pub(super) struct Worker(SyncSender<Job>);

impl Worker {
    pub fn start() -> Self {
        let (requests, jobs) = mpsc::sync_channel::<Job>(4);
        std::thread::spawn(move || {
            for job in jobs {
                let snapshot = job
                    .terminal
                    .try_lock_unfair()
                    .map(|mut term| Snapshot::capture(&mut term, job.previous));
                let _ = job.reply.send(snapshot.map(Snapshot::render));
            }
        });
        Self(requests)
    }

    pub fn request(
        &self,
        session: &Session,
        previous: Option<Viewport>,
    ) -> Option<Receiver<Option<Frame>>> {
        let (reply, frame) = mpsc::sync_channel(1);
        self.0
            .try_send(Job {
                terminal: session.term.clone(),
                previous,
                reply,
            })
            .ok()?;
        Some(frame)
    }
}

#[cfg(test)]
pub(super) fn all_rows(term: &Term<Proxy>) -> Vec<Vec<Run>> {
    let content = term.renderable_content();
    (0..term.screen_lines())
        .map(|y| {
            let line = Line(y as i32 - content.display_offset as i32);
            render::row_runs(
                &term.grid()[line][..Column(term.columns())],
                line,
                content.colors,
                content.selection,
            )
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::terminal::session::Size;
    use alacritty_terminal::{
        grid::Scroll,
        index::Side,
        selection::{Selection, SelectionType},
        term::Config,
        vte::ansi::Processor,
    };

    #[test]
    fn damage_updates_preserve_the_screen_through_selection_and_scrollback() {
        let size = Size {
            cols: 100,
            lines: 30,
        };
        let mut term = Term::new(Config::default(), &size, Proxy::new(size));
        let mut parser: Processor = Processor::new();
        parser.advance(&mut term, b"first\r\nsecond\r\nthird");
        let initial = Snapshot::capture(&mut term, None).render();
        let mut rows: Vec<_> = initial.rows.into_iter().map(|(_, row)| row).collect();
        let mut previous = initial.viewport;

        let mut update = |term: &mut Term<Proxy>| {
            let frame = Snapshot::capture(term, Some(previous)).render();
            previous = frame.viewport;
            let count = frame.rows.len();
            for (y, row) in frame.rows {
                rows[y] = row;
            }
            assert_eq!(rows, all_rows(term));
            count
        };

        parser.advance(&mut term, b" line");
        assert_eq!(update(&mut term), 1);

        let mut selection = Selection::new(
            SelectionType::Simple,
            Point::new(Line(0), Column(0)),
            Side::Left,
        );
        selection.update(Point::new(Line(1), Column(5)), Side::Right);
        term.selection = Some(selection);
        assert_eq!(update(&mut term), size.lines);

        for _ in 0..size.lines {
            parser.advance(&mut term, b"\r\nnew line");
        }
        term.scroll_display(Scroll::Top);
        assert_eq!(update(&mut term), size.lines);
        term.scroll_display(Scroll::Bottom);
        assert_eq!(update(&mut term), size.lines);
    }
}
