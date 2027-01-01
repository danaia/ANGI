//! Draws the desktop and checks that the resize outline lies on the panel's own edge.
use crate::{App, AppWindow, keymap::Cmd, wm::Kind};
use slint::{
    ComponentHandle, ModelRc, PhysicalSize, Rgb8Pixel,
    platform::{
        Platform, PlatformError, WindowAdapter, WindowEvent,
        software_renderer::{MinimalSoftwareWindow, RepaintBufferType},
    },
};
use std::{cell::Cell, rc::Rc, time::Duration};

const SIZE: (u32, u32) = (1280, 720);

struct Headless(Rc<MinimalSoftwareWindow>);
impl Platform for Headless {
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, PlatformError> {
        Ok(self.0.clone())
    }
}

fn draw(window: &MinimalSoftwareWindow) -> Vec<Rgb8Pixel> {
    // Let the fade and the frame's own transitions finish.
    for _ in 0..5 {
        std::thread::sleep(Duration::from_millis(120));
        slint::platform::update_timers_and_animations();
    }
    let mut pixels = vec![Rgb8Pixel::default(); (SIZE.0 * SIZE.1) as usize];
    window.request_redraw();
    window.draw_if_needed(|renderer| {
        renderer.render(&mut pixels, SIZE.0 as usize);
    });
    pixels
}

#[test]
fn the_resize_outline_lies_on_the_edge_under_the_pointer() {
    let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    slint::platform::set_platform(Box::new(Headless(window.clone()))).unwrap();
    let ui = AppWindow::new().unwrap();
    ui.show().unwrap();
    let mut app = App::new();
    ui.set_wins(ModelRc::from(app.view.windows.clone()));
    ui.window().set_size(PhysicalSize::new(SIZE.0, SIZE.1));
    app.resized(&ui, SIZE.0 as f32, SIZE.1 as f32);
    app.run(&ui, Cmd::Open(Kind::Memory));
    for dark in [false, true] {
        ui.global::<crate::Theme>().set_dark(dark);
        let r = app.view.scene.borrow().rect_of(Kind::Memory).unwrap();
        let (mid_x, mid_y) = (r.x + r.w / 2.0, r.y + r.h / 2.0);
        for (name, x, y, left, right, up, down) in [
            ("left", r.x - 3.0, mid_y, true, false, false, false),
            ("right", r.right() + 3.0, mid_y, false, true, false, false),
            ("bottom", mid_x, r.bottom() + 3.0, false, false, false, true),
            ("top-left", r.x + 2.0, r.y + 2.0, true, false, true, false),
            ("top-right", r.right() - 2.0, r.y + 2.0, false, true, true, false),
            ("bottom-left", r.x + 4.0, r.bottom() - 4.0, true, false, false, true),
            ("bottom-right", r.right() - 4.0, r.bottom() - 4.0, false, true, false, true),
        ] {
            ui.set_edge_kind(-1);
            let before = draw(&window);
            app.last = (x, y);
            app.push_edge(&ui);
            assert!(
                (ui.get_edge_left(), ui.get_edge_right(), ui.get_edge_top(), ui.get_edge_bottom())
                    == (left, right, up, down),
                "{name}"
            );
            let after = draw(&window);
            if let Some(folder) = std::env::var_os("ANGI_EDGE_SCREENSHOTS") {
                let mut bytes = format!("P6\n{} {}\n255\n", SIZE.0, SIZE.1).into_bytes();
                bytes.extend(after.iter().flat_map(|p| [p.r, p.g, p.b]));
                let file = std::path::PathBuf::from(folder).join(format!("{name}-{dark}.ppm"));
                std::fs::write(file, bytes).unwrap();
            }
            let changed: Vec<_> = (0..before.len())
                .filter(|&i| before[i] != after[i])
                .map(|i| ((i as u32 % SIZE.0) as f32 + 0.5, (i as u32 / SIZE.0) as f32 + 0.5))
                .collect();
            assert!(changed.len() > 60, "{name}: nothing was drawn");
            let radius = 28.0_f32.min(r.h / 2.0);
            for (px, py) in changed {
                // Distance inside the rounded frame: every drawn pixel is on its 2px border.
                let qx = (px - mid_x).abs() - (r.w / 2.0 - radius);
                let qy = (py - mid_y).abs() - (r.h / 2.0 - radius);
                let inside = radius - qx.max(0.0).hypot(qy.max(0.0)) - qx.max(qy).min(0.0);
                assert!((-1.5..=3.5).contains(&inside), "{name}: stray pixel at {px},{py} ({inside})");
                assert!(!left || px < mid_x, "{name}: {px},{py}");
                assert!(!right || px > mid_x, "{name}: {px},{py}");
                assert!(!up || py < mid_y, "{name}: {px},{py}");
                assert!(!down || py > mid_y, "{name}: {px},{py}");
            }
        }
    }
    every_grab_zone_reaches_the_desktop(&ui, &app);
    ui.hide().unwrap();
}

/// No panel content or top bar control may take the pointer inside a grab zone.
fn every_grab_zone_reaches_the_desktop(ui: &AppWindow, app: &App) {
    let seen = Rc::new(Cell::new((0.0, 0.0)));
    let heard = seen.clone();
    ui.on_pointer(move |_, _, x, y, _, _, _, _| heard.set((x, y)));
    let mut missed = Vec::new();
    for win in &app.view.scene.borrow().windows {
        let r = win.rect;
        let (mid_x, mid_y) = (r.x + r.w / 2.0, r.y + r.h / 2.0);
        for d in [-4.0, 3.0] {
            let (left, right) = (r.x + d, r.right() - d);
            let (top, bottom) = (r.y + d, r.bottom() - d);
            for (x, y) in [
                (left, top),
                (mid_x, top),
                (right, top),
                (left, mid_y),
                (right, mid_y),
                (left, bottom),
                (mid_x, bottom),
                (right, bottom),
            ] {
                let position = slint::LogicalPosition::new(x, y);
                ui.window().dispatch_event(WindowEvent::PointerMoved { position });
                let (sx, sy) = seen.get();
                if (sx - x).abs() > 0.5 || (sy - y).abs() > 0.5 {
                    missed.push((win.kind, x - r.x, y - r.y));
                }
            }
        }
    }
    assert!(missed.is_empty(), "the desktop never heard the pointer at {missed:?}");
}
