//! Pipelines instanciados y su integración con `egui_wgpu`.

use crate::{
    camera::Camera,
    scene::{EdgeInstance, NodeInstance, Scene, Theme},
};
use bytemuck::{Pod, Zeroable};
use egui_wgpu::{CallbackResources, CallbackTrait, ScreenDescriptor};
use graphaxis_geo::MapMesh;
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
    land: [f32; 4],
    coast: [f32; 4],
    boundary: [f32; 4],
    node_scale: f32,
    // La alineación de `vec4` redondea el bloque a múltiplos de 16 bytes.
    pad: [f32; 3],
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
const CURVE_VERTICES: u32 = 50;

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

#[allow(clippy::too_many_arguments)]
fn pipeline(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    module: &wgpu::ShaderModule,
    format: wgpu::TextureFormat,
    name: &str,
    (vs, fs): (&str, &str),
    buffers: &[Option<wgpu::VertexBufferLayout<'_>>],
    strip: bool,
) -> wgpu::RenderPipeline {
    let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("graphaxis"),
        bind_group_layouts: &[Some(layout)],
        immediate_size: 0,
    });
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some(name),
        layout: Some(&pipeline_layout),
        vertex: wgpu::VertexState {
            module,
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
            module,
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
}

/// Mapa base en la GPU. Solo existe mientras se muestra.
struct BaseMap {
    source: Arc<MapMesh>,
    vertices: wgpu::Buffer,
    triangles: wgpu::Buffer,
    /// Segmentos de costa seguidos de los de frontera.
    lines: wgpu::Buffer,
}

impl BaseMap {
    fn new(device: &wgpu::Device, m: &Arc<MapMesh>) -> Self {
        let make = |label, contents: &[u8], usage| {
            device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some(label),
                contents,
                usage,
            })
        };
        let mut lines: Vec<u8> = bytemuck::cast_slice(&m.coast).to_vec();
        lines.extend_from_slice(bytemuck::cast_slice(&m.borders));
        Self {
            vertices: make(
                "graphaxis land",
                bytemuck::cast_slice(&m.vertices),
                wgpu::BufferUsages::VERTEX,
            ),
            triangles: make(
                "graphaxis land index",
                bytemuck::cast_slice(&m.triangles),
                wgpu::BufferUsages::INDEX,
            ),
            lines: make("graphaxis coast", &lines, wgpu::BufferUsages::VERTEX),
            source: m.clone(),
        }
    }
}

struct MapPipelines {
    land: wgpu::RenderPipeline,
    coast: wgpu::RenderPipeline,
    boundary: wgpu::RenderPipeline,
}

/// Recursos GPU de la escena.
pub struct GraphRenderer {
    background: wgpu::RenderPipeline,
    edges: wgpu::RenderPipeline,
    arrows: wgpu::RenderPipeline,
    nodes: wgpu::RenderPipeline,
    /// Se crean al abrir el mapa por primera vez.
    map_pipelines: Option<MapPipelines>,
    map: Option<BaseMap>,
    module: wgpu::ShaderModule,
    format: wgpu::TextureFormat,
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
        let make = |name, vs, fs, buffers: &[Option<wgpu::VertexBufferLayout<'_>>], strip| {
            pipeline(
                device,
                &layout,
                &module,
                format,
                name,
                (vs, fs),
                buffers,
                strip,
            )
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
            module: module.clone(),
            map_pipelines: None,
            map: None,
            format,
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

    fn make_map(&self, device: &wgpu::Device) -> MapPipelines {
        let point = [Some(wgpu::VertexBufferLayout {
            array_stride: size_of::<[f32; 2]>() as u64,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &wgpu::vertex_attr_array![0 => Float32x2],
        })];
        let segment = [Some(wgpu::VertexBufferLayout {
            array_stride: size_of::<[f32; 4]>() as u64,
            step_mode: wgpu::VertexStepMode::Instance,
            attributes: &wgpu::vertex_attr_array![0 => Float32x4],
        })];
        let make = |name, entries, buffers: &[Option<wgpu::VertexBufferLayout<'_>>], strip| {
            pipeline(
                device,
                &self.layout,
                &self.module,
                self.format,
                name,
                entries,
                buffers,
                strip,
            )
        };
        MapPipelines {
            land: make("graphaxis land", ("vs_land", "fs_land"), &point, false),
            coast: make("graphaxis coast", ("vs_coast", "fs_line"), &segment, true),
            boundary: make(
                "graphaxis boundary",
                ("vs_boundary", "fs_line"),
                &segment,
                true,
            ),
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
        (positions, position_version): (&[[f32; 2]], u64),
        map: Option<&Arc<MapMesh>>,
        p: &FrameParams,
    ) {
        match map {
            Some(m) => {
                if self
                    .map
                    .as_ref()
                    .is_none_or(|old| !Arc::ptr_eq(&old.source, m))
                {
                    self.map = Some(BaseMap::new(device, m));
                }
                if self.map_pipelines.is_none() {
                    self.map_pipelines = Some(self.make_map(device));
                }
            }
            None => self.map = None,
        }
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
        self.draw_arrows = p.arrows && p.camera.node_zoom() >= ARROW_ZOOM;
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
            // La retícula no significa nada sobre un mapa.
            grid: if p.camera.map { [0.0; 4] } else { p.theme.grid },
            land: p.theme.land,
            coast: p.theme.coast,
            boundary: p.theme.boundary,
            node_scale: p.camera.node_zoom() * p.pixels_per_point,
            pad: [0.0; 3],
        };
        queue.write_buffer(&self.globals, 0, bytemuck::bytes_of(&g));
    }

    pub fn draw(&self, pass: &mut wgpu::RenderPass<'_>) {
        pass.set_bind_group(0, &self.bind, &[]);
        pass.set_pipeline(&self.background);
        pass.draw(0..3, 0..1);
        if let (Some(m), Some(p)) = (&self.map, &self.map_pipelines) {
            let (coast, borders) = (m.source.coast.len() as u32, m.source.borders.len() as u32);
            pass.set_pipeline(&p.land);
            pass.set_vertex_buffer(0, m.vertices.slice(..));
            pass.set_index_buffer(m.triangles.slice(..), wgpu::IndexFormat::Uint32);
            pass.draw_indexed(0..m.source.triangles.len() as u32, 0, 0..1);
            pass.set_vertex_buffer(0, m.lines.slice(..));
            pass.set_pipeline(&p.boundary);
            pass.draw(0..4, coast..coast + borders);
            pass.set_pipeline(&p.coast);
            pass.draw(0..4, 0..coast);
        }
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
    /// Mapa base, si se está viendo el mapa.
    pub map: Option<Arc<MapMesh>>,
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
                (&self.positions, self.position_version),
                self.map.as_ref(),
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
