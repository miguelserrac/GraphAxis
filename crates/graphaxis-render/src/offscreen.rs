//! Render fuera de pantalla a PNG de alta resolución.

use crate::{
    pipeline::{FrameParams, GraphRenderer},
    scene::Scene,
};
use graphaxis_geo::MapMesh;
use std::{path::Path, sync::Arc};

pub struct Image {
    pub width: u32,
    pub height: u32,
    /// RGBA8 sin relleno entre filas.
    pub rgba: Vec<u8>,
}

/// Dibuja la escena en una textura propia y la copia a memoria.
pub fn render(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    scene: &Scene,
    positions: &[[f32; 2]],
    map: Option<&Arc<MapMesh>>,
    params: &FrameParams,
) -> Result<Image, String> {
    let limit = device.limits().max_texture_dimension_2d;
    let [w, h] = params.viewport.map(|v| v.round().max(1.0) as u32);
    if w > limit || h > limit {
        return Err(format!("{w}×{h} px > GPU max. {limit} px"));
    }
    let format = wgpu::TextureFormat::Rgba8Unorm;
    let mut r = GraphRenderer::new(device, format);
    r.upload(device, queue, scene, (positions, 0), map, params);
    let rgba = capture(device, queue, w, h, format, |encoder, view| {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("graphaxis export"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                    store: wgpu::StoreOp::Store,
                },
                depth_slice: None,
            })],
            depth_stencil_attachment: None,
            occlusion_query_set: None,
            timestamp_writes: None,
            multiview_mask: None,
        });
        r.draw(&mut pass);
        Vec::new()
    })?;
    Ok(Image {
        width: w,
        height: h,
        rgba,
    })
}

/// Ejecuta `draw` sobre una textura nueva y devuelve sus píxeles sin relleno.
/// `draw` puede devolver órdenes que deban ejecutarse antes que las suyas.
pub fn capture(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    w: u32,
    h: u32,
    format: wgpu::TextureFormat,
    draw: impl FnOnce(&mut wgpu::CommandEncoder, &wgpu::TextureView) -> Vec<wgpu::CommandBuffer>,
) -> Result<Vec<u8>, String> {
    let size = wgpu::Extent3d {
        width: w,
        height: h,
        depth_or_array_layers: 1,
    };
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("graphaxis export"),
        size,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let stride = (w * 4).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
    let buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("graphaxis export"),
        size: u64::from(stride) * u64::from(h),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut encoder = device.create_command_encoder(&Default::default());
    let first = draw(&mut encoder, &texture.create_view(&Default::default()));
    encoder.copy_texture_to_buffer(
        texture.as_image_copy(),
        wgpu::TexelCopyBufferInfo {
            buffer: &buffer,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(stride),
                rows_per_image: None,
            },
        },
        size,
    );
    queue.submit(first.into_iter().chain([encoder.finish()]));
    let (tx, rx) = std::sync::mpsc::channel();
    buffer.slice(..).map_async(wgpu::MapMode::Read, move |r| {
        // El receptor solo desaparece si esta función ya terminó.
        let _ = tx.send(r);
    });
    device
        .poll(wgpu::PollType::wait_indefinitely())
        .map_err(|e| e.to_string())?;
    rx.recv()
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())?;
    let data = buffer
        .slice(..)
        .get_mapped_range()
        .map_err(|e| e.to_string())?;
    let mut rgba = Vec::with_capacity((w * h * 4) as usize);
    for row in data.chunks(stride as usize) {
        rgba.extend_from_slice(&row[..(w * 4) as usize]);
    }
    Ok(rgba)
}

impl Image {
    pub fn save_png(&self, path: &Path) -> Result<(), String> {
        let f = std::fs::File::create(path).map_err(|e| e.to_string())?;
        self.encode(std::io::BufWriter::new(f))
    }

    /// Contenido de un archivo PNG.
    pub fn png(&self) -> Result<Vec<u8>, String> {
        let mut v = Vec::new();
        self.encode(&mut v)?;
        Ok(v)
    }

    fn encode(&self, out: impl std::io::Write) -> Result<(), String> {
        let mut enc = png::Encoder::new(out, self.width, self.height);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        let mut w = enc.write_header().map_err(|e| e.to_string())?;
        w.write_image_data(&self.rgba).map_err(|e| e.to_string())
    }
}
