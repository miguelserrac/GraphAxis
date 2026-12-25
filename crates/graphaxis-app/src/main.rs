//! GraphAxis: análisis y visualización de grafos acelerados por GPU.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod build;
mod canvas;
mod chart;
mod compare;
mod dialogs;
mod edit;
mod editors;
mod export;
mod help;
mod icons;
mod interact;
mod map;
mod names;
mod palette;
mod panels;
mod scene;
mod settings;
mod svg;
mod theme;
mod widgets;

use std::{path::PathBuf, sync::Arc};

/// Decodifica un PNG RGBA de 8 bits.
fn load_png(bytes: &[u8]) -> Option<egui::IconData> {
    let mut r = png::Decoder::new(std::io::Cursor::new(bytes))
        .read_info()
        .ok()?;
    let mut rgba = vec![0; r.output_buffer_size()?];
    let info = r.next_frame(&mut rgba).ok()?;
    (info.color_type == png::ColorType::Rgba && info.bit_depth == png::BitDepth::Eight).then_some(
        egui::IconData {
            rgba,
            width: info.width,
            height: info.height,
        },
    )
}

/// API gráfica nativa si hay una tarjeta que la admita. Probarlas todas carga
/// en memoria un controlador por cada una, y solo se usa el de la elegida.
fn native_backend() -> Option<wgpu::Backends> {
    let native = if cfg!(windows) {
        wgpu::Backends::DX12
    } else if cfg!(target_os = "macos") {
        wgpu::Backends::METAL
    } else {
        wgpu::Backends::VULKAN
    };
    let mut d = wgpu::InstanceDescriptor::new_without_display_handle();
    d.backends = native;
    let found = pollster::block_on(wgpu::Instance::new(d).enumerate_adapters(native));
    let real = |a: &wgpu::Adapter| a.get_info().device_type != wgpu::DeviceType::Cpu;
    found.iter().any(real).then_some(native)
}

fn options() -> eframe::NativeOptions {
    let mut viewport = egui::ViewportBuilder::default()
        .with_title("GraphAxis")
        .with_app_id("GraphAxis")
        .with_inner_size([1440.0, 900.0])
        .with_min_inner_size([900.0, 580.0])
        .with_drag_and_drop(true);
    if let Some(i) = load_png(include_bytes!("../../../assets/icon.png")) {
        viewport = viewport.with_icon(i);
    }
    let mut setup = egui_wgpu::WgpuSetupCreateNew::without_display_handle();
    setup.power_preference = wgpu::PowerPreference::HighPerformance;
    if wgpu::Backends::from_env().is_none() {
        if let Some(b) = native_backend() {
            setup.instance_descriptor.backends = b;
        }
    }
    // Los límites reales del adaptador permiten buffers grandes y, en OpenGL,
    // los buffers de almacenamiento que usa el sombreador de vértices.
    setup.device_descriptor = Arc::new(|adapter| wgpu::DeviceDescriptor {
        label: Some("graphaxis"),
        required_limits: adapter.limits(),
        memory_hints: wgpu::MemoryHints::MemoryUsage,
        ..Default::default()
    });
    eframe::NativeOptions {
        viewport,
        centered: true,
        wgpu_options: egui_wgpu::WgpuConfiguration {
            wgpu_setup: egui_wgpu::WgpuSetup::CreateNew(setup),
            ..Default::default()
        },
        ..Default::default()
    }
}

fn main() {
    let open = std::env::args_os().nth(1).map(PathBuf::from);
    let result = eframe::run_native(
        "GraphAxis",
        options(),
        Box::new(|cc| Ok(Box::new(app::App::new(cc, open)?))),
    );
    if let Err(e) = result {
        // Sin consola en Windows: el error debe verse en una ventana.
        rfd::MessageDialog::new()
            .set_level(rfd::MessageLevel::Error)
            .set_title("GraphAxis")
            .set_description(format!(
                "No se pudo iniciar GraphAxis / GraphAxis could not start\n\n{e}"
            ))
            .show();
        std::process::exit(1);
    }
}
