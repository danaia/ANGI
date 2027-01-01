//! Launcher interaction tests, including the shared right-click text menu.
use super::*;
use slint::platform::{
    Clipboard, Platform, PlatformError, PointerEventButton, WindowAdapter, WindowEvent,
    software_renderer::{MinimalSoftwareWindow, RepaintBufferType},
};

struct TestPlatform(Rc<MinimalSoftwareWindow>, RefCell<Option<String>>);
impl Platform for TestPlatform {
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, PlatformError> {
        Ok(self.0.clone())
    }
    fn set_clipboard_text(&self, text: &str, _: Clipboard) {
        *self.1.borrow_mut() = Some(text.into());
    }
    fn clipboard_text(&self, _: Clipboard) -> Option<String> {
        self.1.borrow().clone()
    }
}

#[test]
fn right_click_menu_pastes_selects_and_cuts_text() {
    const SIZE: (u32, u32) = (1280, 720);
    let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    slint::platform::set_platform(Box::new(TestPlatform(window.clone(), RefCell::new(Some("hello".into()))))).unwrap();
    let ui = AppWindow::new().unwrap();
    ui.window().set_size(slint::PhysicalSize::new(SIZE.0, SIZE.1));
    ui.show().unwrap();
    ui.set_menu_open(true);
    let typed = Rc::new(RefCell::new(String::new()));
    let query = typed.clone();
    ui.on_menu_query(move |text| *query.borrow_mut() = text.into());
    let render = |name: &str| {
        slint::platform::update_timers_and_animations();
        let mut pixels = vec![slint::Rgb8Pixel::default(); (SIZE.0 * SIZE.1) as usize];
        window.request_redraw();
        window.draw_if_needed(|renderer| {
            renderer.render(&mut pixels, SIZE.0 as usize);
        });
        if let Some(dir) = std::env::var_os("AGX_SHOTS") {
            let bytes = pixels.iter().flat_map(|p| [p.r, p.g, p.b]);
            let file = format!("P6 {} {} 255\n", SIZE.0, SIZE.1).into_bytes().into_iter().chain(bytes).collect::<Vec<_>>();
            std::fs::write(std::path::Path::new(&dir).join(format!("{name}.ppm")), file).unwrap();
        }
    };
    let click = |x: f32, y: f32, button| {
        let position = slint::LogicalPosition::new(x, y);
        ui.window().dispatch_event(WindowEvent::PointerMoved { position });
        ui.window().dispatch_event(WindowEvent::PointerPressed { position, button });
        ui.window().dispatch_event(WindowEvent::PointerReleased { position, button });
    };
    let menu = ui.global::<EditMenu>();
    let (x, y) = FIELD;
    // Rows are 40px below an 8px inset; the divider after the clipboard actions takes 17px.
    let row = |y: f32| (x + 60.0, y);

    render("closed");
    click(x, y, PointerEventButton::Right);
    render("empty");
    assert!(menu.get_open() && menu.get_can_paste());
    assert!(!menu.get_can_cut() && !menu.get_can_copy(), "nothing is selected yet");
    let (px, py) = row(y + 28.0);
    click(px, py, PointerEventButton::Left);
    render("pasted");
    assert!(!menu.get_open());
    assert_eq!(*typed.borrow(), "hello");

    click(x, y, PointerEventButton::Right);
    render("again");
    let (px, py) = row(y + 28.0 + 40.0 + 17.0);
    click(px, py, PointerEventButton::Left);
    render("selected");
    click(x, y, PointerEventButton::Right);
    render("full");
    assert!(menu.get_can_cut() && menu.get_can_copy(), "select all leaves a selection to cut");
    let (px, py) = row(y + 28.0);
    click(px, py, PointerEventButton::Left);
    render("cut");
    assert_eq!(*typed.borrow(), "");

    // A click elsewhere closes the menu and changes nothing.
    click(x, y, PointerEventButton::Right);
    render("dismiss");
    ui.global::<Theme>().set_dark(false);
    render("light");
    click(20.0, 700.0, PointerEventButton::Left);
    render("dismissed");
    assert!(!menu.get_open() && ui.get_menu_open());
}

/// A point in the launcher's search field at 1280×720.
const FIELD: (f32, f32) = (640.0, 177.0);

#[test]
fn grid_navigation_and_tab_switching() {
    use slint::platform::Key;
    let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    slint::platform::set_platform(Box::new(TestPlatform(window.clone(), RefCell::new(None))))
        .unwrap();
    let ui = AppWindow::new().unwrap();
    ui.show().unwrap();
    let entries = [
        ("Web", 12),
        ("Files", 15),
        ("Terminal", 7),
        ("Local Chat", 17),
        ("Agent Angi", 10),
        ("Camera", 18),
        ("Blender", 16),
        ("VS Code", 16),
        ("VLC", 16),
        ("Google Chrome", 16),
        ("Steam", 16),
        ("Tailscale", 16),
        ("Neovim", 16),
    ];
    ui.set_menu_rows(slint::ModelRc::new(slint::VecModel::from(
        entries
            .iter()
            .map(|&(name, icon)| MenuRow {
                label: name.into(),
                icon,
                initials: "NE".into(),
                ..Default::default()
            })
            .collect::<Vec<_>>(),
    )));
    ui.set_menu_open(true);
    let press = |key: Key| {
        ui.window()
            .dispatch_event(WindowEvent::KeyPressed { text: key.into() });
        ui.window()
            .dispatch_event(WindowEvent::KeyReleased { text: key.into() });
    };
    for (width, columns) in [(320, 2), (620, 4), (1280, 5)] {
        ui.window().set_size(slint::PhysicalSize::new(width, 720));
        for dark in [false, true] {
            ui.global::<Theme>().set_dark(dark);
            slint::platform::update_timers_and_animations();
            let mut pixels = vec![slint::Rgb8Pixel::default(); (width * 720) as usize];
            window.request_redraw();
            window.draw_if_needed(|renderer| {
                renderer.render(&mut pixels, width as usize);
            });
            if let Some(dir) = std::env::var_os("AGX_SHOTS") {
                let bytes = pixels.iter().flat_map(|p| [p.r, p.g, p.b]);
                let file = format!("P6 {width} 720 255\n")
                    .into_bytes()
                    .into_iter()
                    .chain(bytes)
                    .collect::<Vec<_>>();
                std::fs::write(
                    std::path::Path::new(&dir).join(format!("grid-{width}-{dark}.ppm")),
                    file,
                )
                .unwrap();
            }
        }
        press(Key::RightArrow);
        press(Key::DownArrow);
        assert_eq!(ui.get_menu_index(), columns + 1);
        press(Key::UpArrow);
        press(Key::LeftArrow);
        assert_eq!(ui.get_menu_index(), 0);
    }
    press(Key::Tab);
    assert_eq!(ui.get_menu_section(), 1);
    press(Key::DownArrow);
    assert_eq!(ui.get_menu_index(), 1);
}
