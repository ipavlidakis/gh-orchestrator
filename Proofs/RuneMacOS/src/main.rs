mod platform;
mod review;

use review::Viewer;
use rune::{
    App, AppHandle, AppSpec, Color, ColorScheme, Cx, DisplayTarget, El, OverlayPlacement,
    RunOptions, SystemMaterial, TextStyle, Tx, WindowOptions, WindowSpec, col, el, row, text,
};
use std::cell::RefCell;
use std::sync::OnceLock;

const DASHBOARD: (f32, f32) = (440.0, 152.0);
const SETTINGS: (f32, f32) = (820.0, 620.0);
const VIEWER: (f32, f32) = (960.0, 640.0);

fn fixture_appearance() -> ColorScheme {
    static APPEARANCE: OnceLock<ColorScheme> = OnceLock::new();
    *APPEARANCE.get_or_init(|| match std::env::var("GHO_PROOF_APPEARANCE").as_deref() {
        Ok("dark") => ColorScheme::Dark,
        Ok("light") => ColorScheme::Light,
        _ => ColorScheme::System,
    })
}

#[derive(Clone, Copy)]
struct Palette {
    background: Color,
    control: Color,
    border: Color,
    text: Color,
    secondary: Color,
}

impl Palette {
    fn new(system_dark: bool) -> Self {
        let dark = match fixture_appearance() {
            ColorScheme::Dark => true,
            ColorScheme::Light => false,
            ColorScheme::System => system_dark,
        };
        let gray = |value| Color::srgb_u8(value, value, value);
        if dark {
            Self {
                background: gray(33),
                control: gray(51),
                border: gray(99),
                text: gray(240),
                secondary: gray(184),
            }
        } else {
            Self {
                background: gray(250),
                control: gray(237),
                border: gray(184),
                text: gray(33),
                secondary: gray(89),
            }
        }
    }
}

fn label(value: &str, size: f32, weight: f32, color: Color) -> El {
    text(value).font(TextStyle::new(size, weight)).color(color)
}

fn surface(palette: Palette) -> El {
    col()
        .fill(palette.background)
        .w_full()
        .h_full()
        .px(14.0)
        .py(14.0)
        .gap(8.0)
}

fn button<S: 'static>(
    key: &'static str,
    title: &str,
    palette: Palette,
    activate: impl Fn(&mut S, &mut Tx) + 'static,
) -> El {
    row()
        .key(key)
        .role("button")
        .focusable(true)
        .press_on_return()
        .tab_always(true)
        .on_focus_change_any(move |focused, _| {
            if focused && std::env::var_os("GHO_PROOF_DRIVER").is_some() {
                eprintln!("rune-focus {key}");
            }
        })
        .label(title.to_owned())
        .center()
        .h(28.0)
        .px(10.0)
        .radius(8.0)
        .fill(palette.control)
        .border(1.0, palette.border)
        .on_press(activate)
        .child(label(title, 12.5, 500.0, palette.text))
}

#[derive(Default)]
struct Dashboard {
    more: bool,
}

fn dashboard_view(state: &Dashboard, cx: &mut Cx<Dashboard>) -> El {
    let palette = Palette::new(cx.system_dark());
    let mut body = surface(palette).radius(12.0).border(1.0, palette.border);
    if !platform::reduced_transparency() && std::env::var_os("GHO_PROOF_FLAT").is_none() {
        body = body
            .system_material(SystemMaterial::Popover)
            .fill(Color::TRANSPARENT);
    }
    body.child(
        row()
            .gap(8.0)
            .child(label("Needs my review", 13.0, 600.0, palette.text))
            .child(el().grow(1.0))
            .child(
                button::<Dashboard>("more", "More", palette, |state: &mut Dashboard, _| {
                    state.more = !state.more
                })
                .expanded(state.more),
            ),
    )
    .child(
        row()
            .gap(8.0)
            .child(button::<Dashboard>(
                "open-review",
                "Add a fixture line",
                palette,
                |_, _| open_viewer(false),
            ))
            .child(label(
                "fixture/project #1 · Ready",
                11.5,
                400.0,
                palette.secondary,
            )),
    )
    .child(if state.more {
        row()
            .gap(8.0)
            .child(button::<Dashboard>(
                "settings",
                "Settings…",
                palette,
                |_, _| open_settings(),
            ))
            .child(button::<Dashboard>("quit", "Quit", palette, |_, tx| {
                tx.quit()
            }))
    } else {
        el()
    })
}

#[derive(Default)]
struct Settings {
    dock: bool,
}

fn settings_view(state: &Settings, cx: &mut Cx<Settings>) -> El {
    let palette = Palette::new(cx.system_dark());
    surface(palette)
        .child(label("General", 15.0, 600.0, palette.text))
        .child(
            row()
                .gap(8.0)
                .child(label("Show Dock icon", 12.5, 500.0, palette.text))
                .child(
                    button::<Settings>(
                        "dock",
                        if state.dock { "On" } else { "Off" },
                        palette,
                        |state: &mut Settings, _| {
                            state.dock = !state.dock;
                            platform::sync_dock(state.dock);
                        },
                    )
                    .label("Show Dock icon")
                    .checked(state.dock),
                ),
        )
        .child(label(
            "Closing the last window restores this setting.",
            11.5,
            400.0,
            palette.secondary,
        ))
        .child(button::<Settings>(
            "close-settings",
            "Close",
            palette,
            |_: &mut Settings, tx| tx.close_window(),
        ))
}

#[derive(Default)]
struct Shell {
    dashboard: Option<AppHandle<Dashboard>>,
    settings: Option<AppHandle<Settings>>,
    viewer: Option<AppHandle<Viewer>>,
}

thread_local! {
    static SHELL: RefCell<Shell> = RefCell::new(Shell::default());
}

fn with_shell<R>(read: impl FnOnce(&Shell) -> R) -> R {
    SHELL.with(|shell| read(&shell.borrow()))
}

fn dismiss_dashboard() {
    with_shell(|shell| {
        if let Some(dashboard) = &shell.dashboard {
            if dashboard.is_visible() {
                platform::log(c"dashboard-dismissed");
            }
            dashboard.hide();
            dashboard.update(|state, _| state.more = false);
        }
    });
}

fn toggle_dashboard() {
    let Some(dashboard) = with_shell(|shell| shell.dashboard.clone()) else {
        return;
    };
    if dashboard.is_visible() {
        dismiss_dashboard();
        return;
    }
    let anchor = platform::anchor(DASHBOARD.0.into(), DASHBOARD.1.into());
    if !anchor.valid {
        platform::log(c"status-anchor-unavailable");
        return;
    }
    dashboard.place(
        DisplayTarget::Primary,
        OverlayPlacement::Rect {
            x: anchor.x as f32,
            y: anchor.y as f32,
            width: DASHBOARD.0,
            height: DASHBOARD.1,
        },
    );
    dashboard.open();
}

fn open_settings() {
    dismiss_dashboard();
    with_shell(|shell| {
        if let Some(settings) = &shell.settings {
            platform::log(c"settings-requested");
            settings.open();
        }
    });
}

fn open_viewer(files: bool) {
    dismiss_dashboard();
    with_shell(|shell| {
        if let Some(viewer) = &shell.viewer {
            platform::log(c"viewer-requested");
            viewer.open();
            viewer.update(move |state, _| state.open(files));
        }
    });
}

#[derive(Clone, Copy)]
struct DocumentEvent {
    action: i32,
    revision: u64,
    source: i32,
    values: [i32; 4],
}

fn capture_frame<S: 'static>(tx: &mut Tx, name: &'static str) {
    let Some(directory) = std::env::var_os("GHO_PROOF_SHOTS") else {
        return;
    };
    let path = std::path::PathBuf::from(directory).join(name);
    tx.capture_frame(move |_: &mut S, result, _| match result {
        Ok(frame) => {
            if let Some(png) = frame.to_png() {
                match std::fs::write(&path, png) {
                    Ok(()) => eprintln!(
                        "captured-rune-frame {name} {}x{}",
                        frame.width, frame.height
                    ),
                    Err(error) => eprintln!("fixture-capture-failed {name}: {error}"),
                }
            }
        }
        Err(error) => eprintln!("fixture-capture-failed {name}: {error:?}"),
    });
}

fn capture_visible() {
    with_shell(|shell| {
        if let Some(dashboard) = shell
            .dashboard
            .as_ref()
            .filter(|window| window.is_visible())
        {
            dashboard.update(|_, tx| capture_frame::<Dashboard>(tx, "rune-dashboard.png"));
        }
        if let Some(settings) = shell.settings.as_ref().filter(|window| window.is_visible()) {
            settings.update(|_, tx| capture_frame::<Settings>(tx, "rune-settings.png"));
        }
        if let Some(viewer) = shell.viewer.as_ref().filter(|window| window.is_visible()) {
            viewer.update(Viewer::capture);
        }
    });
}

// This function is called by the native adapter only on the main thread.
extern "C" fn native_action(
    action: i32,
    source: i32,
    revision: u64,
    a: i32,
    b: i32,
    c: i32,
    d: i32,
) {
    match action {
        platform::STATUS | platform::DRIVE_OPEN => toggle_dashboard(),
        platform::DRIVE_FILES => open_viewer(true),
        platform::DRIVE_CONVERSATION => open_viewer(false),
        platform::DRIVE_CAPTURE => capture_visible(),
        platform::DRIVE_REPLACE => with_shell(|shell| {
            if let Some(viewer) = &shell.viewer {
                viewer.update(|viewer, _| viewer.replace());
            }
        }),
        platform::DRIVE_REVIEW => with_shell(|shell| {
            if let Some(viewer) = &shell.viewer {
                viewer.update(Viewer::open_composer);
            }
        }),
        platform::DRIVE_CLOSE => with_shell(|shell| {
            if let Some(viewer) = &shell.viewer {
                viewer.update(|viewer, tx| {
                    viewer.hold();
                    tx.close_window();
                });
            }
        }),
        platform::DRIVE_QUIT => with_shell(|shell| {
            if let Some(dashboard) = &shell.dashboard {
                dashboard.quit();
            }
        }),
        platform::SETTINGS => open_settings(),
        platform::DISMISS => dismiss_dashboard(),
        platform::APPEARANCE => with_shell(|shell| {
            if let Some(dashboard) = &shell.dashboard {
                dashboard.update(|_, _| {});
            }
        }),
        _ => with_shell(|shell| {
            if let Some(viewer) = &shell.viewer {
                let event = DocumentEvent {
                    action,
                    revision,
                    source,
                    values: [a, b, c, d],
                };
                viewer.update_if(move |viewer, tx| viewer.event(event, tx));
            }
        }),
    }
}

fn main() {
    let smoke = std::env::args().any(|arg| arg == "--metal-smoke");
    let appearance = fixture_appearance();
    rune::run_windows_with(RunOptions { accessory: true }, move |_| {
        let dashboard = App::new(AppSpec::new(
            "Toolkit dashboard",
            DASHBOARD,
            Dashboard::default,
            dashboard_view,
        ))
        .keep_running()
        .on_window(|window| platform::watch(window, platform::Window::Dashboard))
        .on_ready(move |window| {
            eprintln!("dashboard-gpu {:?}", window.gpu_adapter_info());
            platform::log(c"dashboard-prewarmed");
            if smoke {
                window.open();
                open_viewer(true);
            }
        })
        .on_open_failed(|_, reason, _| eprintln!("dashboard-open-failed {reason}"))
        .on_display_close(platform::remove_status_item);
        let settings = App::new(AppSpec::new(
            "Toolkit Settings",
            SETTINGS,
            Settings::default,
            settings_view,
        ))
        .windowless()
        .on_window(|window| platform::watch(window, platform::Window::Settings));
        let viewer = App::new(AppSpec::new(
            "Toolkit pull request",
            VIEWER,
            Viewer::new,
            review::view,
        ))
        .windowless()
        .on_window(|window| platform::watch(window, platform::Window::Viewer))
        .on_ready(|window| eprintln!("viewer-gpu {:?}", window.gpu_adapter_info()))
        .on_close(|viewer, _| viewer.close())
        .on_open_failed(|_, reason, _| eprintln!("viewer-open-failed {reason}"));

        SHELL.with(|shell| {
            *shell.borrow_mut() = Shell {
                dashboard: Some(dashboard.handle()),
                settings: Some(settings.handle()),
                viewer: Some(viewer.handle()),
            };
        });
        dashboard.handle().set_color_scheme(appearance);
        platform::install_status_item(native_action);
        let windows: Vec<rune::AnyWindowSpec> = vec![
            WindowSpec::from_app("dashboard", dashboard)
                .options(WindowOptions::launcher_panel())
                .into(),
            WindowSpec::from_app("settings", settings).into(),
            WindowSpec::from_app("viewer", viewer).into(),
        ];
        windows
    });
}
