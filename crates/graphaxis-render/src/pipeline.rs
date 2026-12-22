//! Pipelines instanciados y su integración con `egui_wgpu`.

use crate::{
    camera::Camera,
    scene::{EdgeInstance, NodeInstance, Scene, Theme},
};
use bytemuck::{Pod, Zeroable};
use egui_wgpu::{CallbackResources, CallbackTrait, ScreenDescriptor};
use std::sync::Arc;
use wgpu::util::DeviceExt as _;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Globals {
    center: [f32; 2],
    viewport: [f32; 2],
    scale: f32,
    ppp: f32,
    edge_alpha: f32,
    srgb_target: f32,
    border: [f32; 4],
    accent: [f32; 4],
    alert: [f32; 4],
    background: [f32; 4],
    grid: [f32; 4],
}

/// Parámetros que cambian en cada fotograma.
#[derive(Clone, Copy, Debug)]
pub struct FrameParams {
    pub camera: Camera,
    /// Tamaño del lienzo en píxeles físicos.
    pub viewport: [f32; 2],
    pub pixels_per_point: f32,
    pub edge_alpha: f32,
    pub arrows: bool,
    pub theme: Theme,
}

/// Zoom mínimo (puntos por unidad) a partir del cual se dibujan flechas.
pub const ARROW_ZOOM: f32 = 0.45;
const CURVE_VERTICES: u32 = 22;

/// Buffer que solo crece y se reutiliza entre subidas.
struct Growable {
    buf: wgpu::Buffer,
    usage: wgpu::BufferUsages,
    label: &'static str,
}

impl Growable {
    fn new(device: &wgpu::Device, usage: wgpu::BufferUsages, label: &'static str) -> Self {
        let usage = usage | wgpu::BufferUsages::COPY_DST;
        Self {
            buf: Self::alloc(device, 256, usage, label),
            usage,
            label,
        }
    }

    fn alloc(d: &wgpu::Device, size: u64, usage: wgpu::BufferUsages, label: &str) -> wgpu::Buffer {
        d.create_buffer(&wgpu::BufferDescriptor {
            label: Some(label),
            size,
            usage,
            mapped_at_creation: false,
        })
    }

    /// Sube los datos; devuelve `true` si hubo que crear un buffer mayor.
    fn write(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, data: &[u8]) -> bool {
        let need = data.len() as u64;
        let grow =
            need > self.buf.size() || need * 4 < self.buf.size() && self.buf.size() > 1 << 20;
        if grow {
            let size = (need + need / 8).max(256).next_multiple_of(16);
            self.buf = Self::alloc(device, size, self.usage, self.label);
        }
        if !data.is_empty() {
            queue.write_buffer(&self.buf, 0, data);
        }
        grow
    }
}

/// Recursos GPU de la escena.
pub struct GraphRenderer {
    background: wgpu::RenderPipeline,
    edges: wgpu::RenderPipeline,
    arrows: wgpu::RenderPipeline,
    nodes: wgpu::RenderPipeline,
    layout: wgpu::BindGroupLayout,
    bind: wgpu::BindGroup,
    globals: wgpu::Buffer,
    positions: Growable,
    radii: Growable,
    node_buf: Growable,
    edge_buf: Growable,
    srgb: bool,
    scene_version: u64,
    position_version: u64,
    node_count: u32,
    straight: u32,
    edge_count: u32,
    draw_arrows: bool,
}

impl GraphRenderer {
    pub fn new(device: &wgpu::Device, format: wgpu::TextureFormat) -> Self {
        let module = device.create_shader_module(wgpu::include_wgsl!("graph.wgsl"));
        let storage = |binding| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::VERTEX,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Storage { read_only: true },
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        };
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("graphaxis"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                storage(1),
                storage(2),
            ],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("graphaxis"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let make = |name: &str, vs, fs, buffers: &[Option<wgpu::VertexBufferLayout<'_>>], strip| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(name),
                layout: Some(&pipeline_layout),
                vertex: wgpu::VertexState {
                    module: &module,
                    entry_point: Some(vs),
                    compilation_options: Default::default(),
                    buffers,
                },
                primitive: wgpu::PrimitiveState {
                    topology: if strip {
                        wgpu::PrimitiveTopology::TriangleStrip
                    } else {
                        wgpu::PrimitiveTopology::TriangleList
                    },
                    ..Default::default()
                },
                depth_stencil: None,
                multisample: Default::default(),
                fragment: Some(wgpu::FragmentState {
                    module: &module,
                    entry_point: Some(fs),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format,
                        blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                multiview_mask: None,
                cache: None,
            })
        };
        let edge_layout = [Some(wgpu::VertexBufferLayout {
            array_stride: size_of::<EdgeInstance>() as u64,
            step_mode: wgpu::VertexStepMode::Instance,
            attributes: &wgpu::vertex_attr_array![0 => Uint32, 1 => Uint32, 2 => Uint32, 3 => Uint32],
        })];
        let node_layout = [Some(wgpu::VertexBufferLayout {
            array_stride: size_of::<NodeInstance>() as u64,
            step_mode: wgpu::VertexStepMode::Instance,
            attributes: &wgpu::vertex_attr_array![0 => Uint32, 1 => Uint32, 2 => Uint32],
        })];
        let globals = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("graphaxis globals"),
            contents: bytemuck::bytes_of(&Globals::zeroed()),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });
        let positions = Growable::new(device, wgpu::BufferUsages::STORAGE, "graphaxis positions");
        let radii = Growable::new(device, wgpu::BufferUsages::STORAGE, "graphaxis radii");
        Self {
            background: make("graphaxis bg", "vs_background", "fs_background", &[], false),
            edges: make("graphaxis edges", "vs_edge", "fs_edge", &edge_layout, true),
            arrows: make(
                "graphaxis arrows",
                "vs_arrow",
                "fs_arrow",
                &edge_layout,
                false,
            ),
            nodes: make("graphaxis nodes", "vs_node", "fs_node", &node_layout, true),
            bind: Self::bind_group(device, &layout, &globals, &positions, &radii),
            layout,
            globals,
            positions,
            radii,
            node_buf: Growable::new(device, wgpu::BufferUsages::VERTEX, "graphaxis nodes"),
            edge_buf: Growable::new(device, wgpu::BufferUsages::VERTEX, "graphaxis edges"),
            srgb: format.is_srgb(),
            scene_version: u64::MAX,
            position_version: u64::MAX,
            node_count: 0,
            straight: 0,
            edge_count: 0,
            draw_arrows: false,
        }
    }

    fn bind_group(
        device: &wgpu::Device,
        layout: &wgpu::BindGroupLayout,
        globals: &wgpu::Buffer,
        positions: &Growable,
        radii: &Growable,
    ) -> wgpu::BindGroup {
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("graphaxis"),
            layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: globals.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: positions.buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: radii.buf.as_entire_binding(),
                },
            ],
        })
    }

    /// Sube solo lo que haya cambiado desde el fotograma anterior.
    pub fn upload(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        scene: &Scene,
        positions: &[[f32; 2]],
        position_version: u64,
        p: &FrameParams,
    ) {
        let mut rebind = false;
        if self.position_version != position_version {
            rebind |= self
                .positions
                .write(device, queue, bytemuck::cast_slice(positions));
            self.position_version = position_version;
        }
        if self.scene_version != scene.version {
            rebind |= self
                .radii
                .write(device, queue, bytemuck::cast_slice(&scene.radii));
            self.node_buf
                .write(device, queue, bytemuck::cast_slice(&scene.nodes));
            self.edge_buf
                .write(device, queue, bytemuck::cast_slice(&scene.edges));
            self.node_count = scene.nodes.len() as u32;
            self.edge_count = scene.edges.len() as u32;
            self.straight = scene.straight_edges;
            self.scene_version = scene.version;
        }
        if rebind {
            self.bind = Self::bind_group(
                device,
                &self.layout,
                &self.globals,
                &self.positions,
                &self.radii,
            );
        }
        self.draw_arrows = p.arrows && p.camera.zoom >= ARROW_ZOOM;
        let g = Globals {
            center: p.camera.center,
            viewport: p.viewport,
            scale: p.camera.zoom * p.pixels_per_point,
            ppp: p.pixels_per_point,
            edge_alpha: p.edge_alpha,
            srgb_target: f32::from(u8::from(self.srgb)),
            border: p.theme.border,
            accent: p.theme.accent,
            alert: p.theme.alert,
            background: p.theme.background,
            grid: p.theme.grid,
        };
        queue.write_buffer(&self.globals, 0, bytemuck::bytes_of(&g));
    }

    pub fn draw(&self, pass: &mut wgpu::RenderPass<'_>) {
        pass.set_bind_group(0, &self.bind, &[]);
        pass.set_pipeline(&self.background);
        pass.draw(0..3, 0..1);
        if self.edge_count > 0 {
            pass.set_vertex_buffer(0, self.edge_buf.buf.slice(..));
            pass.set_pipeline(&self.edges);
            pass.draw(0..4, 0..self.straight);
            pass.draw(0..CURVE_VERTICES, self.straight..self.edge_count);
            if self.draw_arrows {
                pass.set_pipeline(&self.arrows);
                pass.draw(0..3, 0..self.edge_count);
            }
        }
        if self.node_count > 0 {
            pass.set_vertex_buffer(0, self.node_buf.buf.slice(..));
            pass.set_pipeline(&self.nodes);
            pass.draw(0..4, 0..self.node_count);
        }
    }
}

/// Orden de pintado para el lienzo de `egui`. Requiere un [`GraphRenderer`]
/// registrado en `callback_resources`.
pub struct GraphCallback {
    pub scene: Arc<Scene>,
    pub positions: Arc<Vec<[f32; 2]>>,
    pub position_version: u64,
    pub params: FrameParams,
}

impl CallbackTrait for GraphCallback {
    fn prepare(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        _screen: &ScreenDescriptor,
        _encoder: &mut wgpu::CommandEncoder,
        resources: &mut CallbackResources,
    ) -> Vec<wgpu::CommandBuffer> {
        if let Some(r) = resources.get_mut::<GraphRenderer>() {
            r.upload(
                device,
                queue,
                &self.scene,
                &self.positions,
                self.position_version,
                &self.params,
            );
        }
        Vec::new()
    }

    fn paint(
        &self,
        _info: egui::PaintCallbackInfo,
        pass: &mut wgpu::RenderPass<'static>,
        resources: &CallbackResources,
    ) {
        if let Some(r) = resources.get::<GraphRenderer>() {
            r.draw(pass);
        }
    }
}
