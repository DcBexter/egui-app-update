//! Opens the window of a program: in OpenGL, under Windows without a graphics driver in DirectX 12, with a title bar in
//! the colours of the program.
use eframe::egui::ThemePreference;
use eframe::{AppCreator, NativeOptions, Renderer};
use winit::window::Theme;

#[cfg(windows)]
mod title_bar;

/// Runs the program like [`eframe::run_native`] until its window closes. `options` is asked once more for the second
/// try, because a clone of [`NativeOptions`] loses its hooks. Their `renderer` does not count.
///
/// The title bar takes its colour from [`eframe::egui::Context::set_theme`], which `app` calls first.
pub fn run(name: &str, options: impl Fn() -> NativeOptions, app: AppCreator<'_>) -> eframe::Result {
    #[cfg(windows)]
    let mut title_bars = None;
    let app: AppCreator<'_> = Box::new(|cc| {
        let app = app(cc)?;
        // before the window shows: set later, Windows may keep the title bar half dark
        if let Some(window) = cc.winit_window() {
            window.set_theme(match cc.egui_ctx.options(|o| o.theme_preference) {
                ThemePreference::Dark => Some(Theme::Dark),
                ThemePreference::Light => Some(Theme::Light),
                ThemePreference::System => None,
            });
        }
        #[cfg(windows)]
        {
            title_bars = Some(title_bar::Keeper::new(&cc.egui_ctx));
        }
        Ok(app)
    });
    open(options, app, |options, app| eframe::run_native(name, options, app))
}

/// Without a graphics driver Windows has only OpenGL 1.1, but DirectX 12 in software.
fn open<'app>(
    options: impl Fn() -> NativeOptions,
    app: AppCreator<'app>,
    mut window: impl FnMut(NativeOptions, AppCreator<'_>) -> eframe::Result,
) -> eframe::Result {
    let mut app = Some(app);
    let mut with = |renderer, app: &mut Option<AppCreator<'app>>| {
        window(NativeOptions { renderer, ..options() }, Box::new(|cc| app.take().ok_or("opened once")?(cc)))
    };
    let done = with(Renderer::Glow, &mut app);
    #[cfg(windows)]
    if let Err(eframe::Error::OpenGL(_) | eframe::Error::Glutin(_) | eframe::Error::NoGlutinConfigs(..)) = done
        && app.is_some()
    {
        return with(Renderer::Wgpu, &mut app);
    }
    done
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::Error;
    use std::cell::Cell;

    fn options() -> NativeOptions {
        NativeOptions {
            event_loop_builder: Some(Box::new(|_| ())),
            window_builder: Some(Box::new(|viewport| viewport)),
            persistence_path: Some("app.ron".into()),
            ..Default::default()
        }
    }

    fn no_opengl() -> eframe::Result {
        Err(Error::OpenGL("egui_glow requires opengl 2.0+".to_owned().into()))
    }

    struct Empty;

    impl eframe::App for Empty {
        fn ui(&mut self, _: &mut eframe::egui::Ui, _: &mut eframe::Frame) {}
    }

    #[test]
    fn without_opengl_the_second_try_gets_everything() {
        let started = Cell::new(false);
        let app: AppCreator<'_> = Box::new(|_| {
            started.set(true);
            Ok(Box::new(Empty))
        });
        let mut tries = vec![];
        let done = open(options, app, |options, app| {
            assert!(options.event_loop_builder.is_some() && options.window_builder.is_some());
            assert_eq!(options.persistence_path, Some("app.ron".into()));
            tries.push(options.renderer.to_string());
            if tries.len() == 1 {
                return no_opengl();
            }
            app(&eframe::CreationContext::_new_kittest(Default::default())).map(|_| ()).map_err(Error::AppCreation)
        });
        // elsewhere there is no second way to draw
        assert_eq!((done.is_ok(), started.get()), (cfg!(windows), cfg!(windows)));
        assert_eq!(tries, if cfg!(windows) { &["glow", "wgpu"][..] } else { &["glow"] });
    }

    /// Our `wgpu` only switches this on in that of eframe while both are the same version.
    #[cfg(windows)]
    #[test]
    fn the_second_try_has_directx() {
        use eframe::wgpu::{Backends, Instance};
        assert!(Instance::enabled_backend_features().contains(Backends::DX12));
    }

    #[test]
    fn once_the_program_has_started_its_error_stays() {
        let mut tries = 0;
        let done = open(options, Box::new(|_| Ok(Box::new(Empty))), |_, app| {
            tries += 1;
            assert!(app(&eframe::CreationContext::_new_kittest(Default::default())).is_ok());
            no_opengl()
        });
        assert!(matches!(done, Err(Error::OpenGL(_))));
        assert_eq!(tries, 1);
    }

    #[test]
    fn other_errors_are_not_tried_again() {
        let mut tries = 0;
        let done = open(options, Box::new(|_| Ok(Box::new(Empty))), |_, _| {
            tries += 1;
            Err(Error::AppCreation("no settings".into()))
        });
        assert!(matches!(done, Err(Error::AppCreation(_))));
        assert_eq!(tries, 1);
    }
}
