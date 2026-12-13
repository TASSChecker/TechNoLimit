#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod dxvk;
mod framegen;
mod launcher;
mod settings;
mod updater;
mod win;

use eframe::{egui, egui_wgpu, wgpu};

/// Выбор графического API, на котором рисуется интерфейс лаунчера.
/// Берём предпочтительный (Vulkan или DX12), если для него есть видеоадаптер, иначе второй.
fn pick_backends(pref: &str) -> wgpu::Backends {
    let has = |b: wgpu::Backends| {
        let inst = wgpu::Instance::new(wgpu::InstanceDescriptor { backends: b, ..Default::default() });
        !inst.enumerate_adapters(b).is_empty()
    };
    let order = match pref {
        "vulkan" => vec![wgpu::Backends::VULKAN, wgpu::Backends::DX12],
        _ => vec![wgpu::Backends::DX12, wgpu::Backends::VULKAN],
    };
    for b in order {
        if has(b) {
            return b;
        }
    }
    wgpu::Backends::VULKAN | wgpu::Backends::DX12
}

fn main() -> eframe::Result<()> {
    // Фреймген запускается отдельным процессом (тем же exe) и только по кнопке в лаунчере.
    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|a| a == "--framegen") {
        framegen::run(&args);
    }

    let s = settings::Settings::load();
    let pref = std::env::var("TNL_GFX").unwrap_or_else(|_| s.ui_api.clone());
    let backends = pick_backends(&pref);

    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1000.0, 700.0])
            .with_resizable(false)
            .with_decorations(false)
            .with_title("TechNoLimit Launcher"),
        renderer: eframe::Renderer::Wgpu,
        centered: true,
        wgpu_options: egui_wgpu::WgpuConfiguration {
            supported_backends: backends,
            ..Default::default()
        },
        ..Default::default()
    };

    eframe::run_native(
        "TechNoLimit Launcher",
        options,
        Box::new(move |cc| Box::new(app::App::new(cc, s))),
    )
}
