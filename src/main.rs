// No console window in release builds (the harness build keeps it for output).
#![cfg_attr(all(not(debug_assertions), not(feature = "harness")), windows_subsystem = "windows")]

mod app;
#[cfg(feature = "harness")]
mod demo;
mod paint;
#[cfg(feature = "harness")]
mod shots;
mod style;
mod widgets;

use eframe::egui;

fn main() -> eframe::Result {
    // Test harness: `ivred --batch <in_dir> <out_dir>` (only with --features harness).
    #[cfg(feature = "harness")]
    {
        let args: Vec<_> = std::env::args_os().collect();
        if args.get(1).is_some_and(|a| a == "--batch") {
            let usage =
                "usage: ivred --batch <in_dir> <out_dir> [--dpi 150|200|300] [--jpeg|--lossless] [--hide-length]";
            let (Some(input), Some(output)) = (args.get(2), args.get(3)) else {
                eprintln!("{usage}");
                std::process::exit(2);
            };
            let rest: Vec<String> = args[4..].iter().map(|a| a.to_string_lossy().into_owned()).collect();
            let settings = ivred::batch::Settings::from_args(&rest).unwrap_or_else(|e| {
                eprintln!(
                    "{e}
{usage}"
                );
                std::process::exit(2);
            });
            match ivred::batch::run(std::path::Path::new(input), std::path::Path::new(output), settings) {
                Ok(summary) => println!("{summary}"),
                Err(e) => {
                    eprintln!("{e}");
                    std::process::exit(1);
                }
            }
            return Ok(());
        }
    }
    // Scripted README demo: `ivred --demo <image> <frames_dir>` (harness only).
    #[cfg(feature = "harness")]
    let demo = demo::Demo::from_args();
    #[cfg(feature = "harness")]
    let shots = shots::Shots::from_args();
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("IVRed")
            .with_inner_size([1200.0, 780.0])
            .with_min_inner_size([720.0, 420.0])
            .with_drag_and_drop(true)
            .with_icon(window_icon()),
        // Ctrl+C / Ctrl+V reach the app as key presses; we read the
        // clipboard ourselves (egui's own clipboard support is compiled out).
        clipboard_shortcuts: false,
        ..Default::default()
    };
    eframe::run_native(
        "ivred",
        options,
        Box::new(|cc| {
            cc.egui_ctx.options_mut(|o| o.zoom_with_keyboard = false);
            let window = window_id(cc);
            ivred::platform::set_window_icon(window);
            let look = style::Look::new(&cc.egui_ctx);
            let mut app = app::IvredApp::new(window, look);
            #[cfg(feature = "harness")]
            if let Some(shots) = shots {
                app.use_shots(&cc.egui_ctx, shots);
                return Ok(Box::new(app));
            }
            #[cfg(feature = "harness")]
            if let Some(demo) = demo {
                app.use_demo(&cc.egui_ctx, demo);
                return Ok(Box::new(app));
            }
            // `ivred.exe <file>` (also used by Explorer's "Open with").
            if let Some(path) = std::env::args_os().nth(1) {
                app.open_path(&cc.egui_ctx, std::path::Path::new(&path));
            }
            Ok(Box::new(app))
        }),
    )
}

#[cfg(windows)]
fn window_id(cc: &eframe::CreationContext<'_>) -> ivred::platform::WindowId {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    match cc.window_handle().map(|h| h.as_raw()) {
        Ok(RawWindowHandle::Win32(h)) => h.hwnd.get(),
        _ => 0,
    }
}

#[cfg(not(windows))]
fn window_id(_cc: &eframe::CreationContext<'_>) -> ivred::platform::WindowId {
    0
}

/// On Windows the icons come from the exe's icon resource, set right after the
/// window is created (`platform::set_window_icon`, hand-tuned small sizes).
/// An empty icon tells eframe not to set its own: it would otherwise replace
/// them on the first frames with a rescaled PNG (or egui's default logo).
#[cfg(windows)]
fn window_icon() -> std::sync::Arc<egui::IconData> {
    std::sync::Arc::new(egui::IconData::default())
}

/// Window icon on other platforms.
#[cfg(not(windows))]
fn window_icon() -> std::sync::Arc<egui::IconData> {
    let img = image::load_from_memory_with_format(include_bytes!("../assets/icon.png"), image::ImageFormat::Png)
        .expect("valid embedded icon")
        .into_rgba8();
    let (width, height) = img.dimensions();
    std::sync::Arc::new(egui::IconData { rgba: img.into_raw(), width, height })
}
