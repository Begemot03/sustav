// В релизной сборке под Windows не показываем консольное окно.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod export;
mod model;
mod runtime_export;
mod theme;
#[cfg(test)]
mod demo;
#[cfg(test)]
mod icon_gen;

fn main() -> eframe::Result<()> {
    #[allow(unused_mut)]
    let mut options = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_title("Sustav")
            .with_icon(app_icon())
            .with_app_id("sustav")
            .with_inner_size([1400.0, 860.0])
            .with_min_inner_size([900.0, 560.0]),
        ..Default::default()
    };

    // Отладочный снимок экрана: окно не забирает фокус клавиатуры.
    #[cfg(debug_assertions)]
    if std::env::var_os("SPINE_SCREENSHOT").is_some() {
        options.viewport = options.viewport.with_active(false);
    }

    // В WSLg Wayland-соединение нестабильно («Broken pipe»), поэтому там используем X11.
    // Принудительно включить Wayland: SPINE_WAYLAND=1.
    #[cfg(target_os = "linux")]
    {
        let wsl = std::env::var_os("WSL_DISTRO_NAME").is_some() || std::env::var_os("WSL_INTEROP").is_some();
        if wsl && std::env::var_os("SPINE_WAYLAND").is_none() && std::env::var_os("DISPLAY").is_some() {
            use winit::platform::x11::EventLoopBuilderExtX11;
            options.event_loop_builder = Some(Box::new(|builder| {
                builder.with_x11();
            }));
        }
    }

    eframe::run_native("Sustav", options, Box::new(|cc| Ok(Box::new(app::App::new(cc)))))
}

/// Иконка окна (та же, что вшита в exe).
fn app_icon() -> eframe::egui::IconData {
    let img = image::load_from_memory(include_bytes!("../assets/icon.png")).expect("assets/icon.png").to_rgba8();
    eframe::egui::IconData { width: img.width(), height: img.height(), rgba: img.into_raw() }
}
