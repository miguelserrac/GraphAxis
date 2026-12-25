//! Vista de mapa: sitúa los nodos por sus coordenadas, agrupa los que coinciden
//! y traza las aristas como arcos de círculo máximo.
//!
//! Todo se crea al abrir el mapa y se libera al cerrarlo. El motor de layout
//! conserva las posiciones del grafo, que se recuperan intactas al volver.

use crate::{
    app::{App, Cmd, Event},
    icons::Icon,
    names, scene,
    theme::{self, Tokens},
    widgets::{segmented, Btn},
};
use egui::{
    pos2, vec2, Align2, CursorIcon, FontId, Painter, Pos2, Rect, RichText, Sense, Stroke, Ui,
};
use graphaxis_core::{BitSet, Graph};
use graphaxis_geo::{
    arc, locate, unproject, Detail, GeoColumns, LatLon, MapMesh, Precision, WORLD,
};
use graphaxis_mcp::SharedGraphState;
use graphaxis_render::{
    camera::{self, map_node_zoom},
    edge_flag, node_flag, node_radius_px, Camera, EdgeInstance, NodeInstance, Scene,
};
use rayon::prelude::*;
use std::{collections::HashMap, sync::Arc};

/// Zoom a partir del cual se usa el mapa base detallado.
const FINE_ZOOM: f32 = 0.8;
/// Zoom a partir del cual se despliegan los nodos con las mismas coordenadas.
const UNFOLD_ZOOM: f32 = 14.0;
/// Trazos discontinuos por escena; a partir de ahí la línea es continua.
const MAX_DASHES: usize = 60_000;
/// Contadores de grupo que se escriben a la vez.
const MAX_BADGES: usize = 500;

const NOWHERE: [f32; 2] = [f32::NAN; 2];

/// Tramos de cada arista ya resueltos en pantalla.
#[derive(Default)]
struct Geometry {
    /// Nodos seguidos de los vértices intermedios de los arcos.
    positions: Arc<Vec<[f32; 2]>>,
    radii: Arc<Vec<f32>>,
    /// Nodo que representa al grupo de cada uno.
    rep: Vec<u32>,
    /// Miembros de cada grupo, en su representante.
    count: Vec<u32>,
    /// Extremos de cada tramo.
    segments: Vec<[u32; 2]>,
    /// Tramos de la arista `e`: `segments[ranges[e]..ranges[e + 1]]`.
    ranges: Vec<u32>,
}

/// Aquello de lo que depende la geometría.
#[derive(PartialEq)]
struct Key {
    coords: u64,
    bucket: i32,
    visible: BitSet,
    radii: usize,
}

pub struct MapState {
    revision: u64,
    columns: GeoColumns,
    /// Coordenadas de cada nodo proyectadas; no finitas si no tiene.
    base: Vec<[f32; 2]>,
    /// Nodos sin coordenadas.
    pub missing: Vec<u32>,
    /// Cambia con las coordenadas y mientras se arrastra un nodo.
    coords: u64,
    moving: Vec<(u32, [f32; 2])>,
    geometry: Geometry,
    key: Option<Key>,
    coarse: Arc<MapMesh>,
    fine: Option<Arc<MapMesh>>,
    loading: bool,
    /// Vista del grafo que se recupera al salir.
    graph: (Camera, bool),
    /// La física estaba en marcha al entrar.
    resume: bool,
    /// Bandeja desplegada. Sin tocarla, depende del espacio.
    tray_open: Option<bool>,
    /// Nodo de la bandeja que se está arrastrando.
    carry: Option<u32>,
}

impl MapState {
    /// Encuadre del grafo antes de abrir el mapa.
    pub fn graph_camera(&self) -> Camera {
        self.graph.0
    }
}

/// Escalón de zoom: la agrupación y los arcos se rehacen al cambiar de uno a otro.
fn bucket(zoom: f32) -> i32 {
    (zoom.log2() * 2.0).round() as i32
}

/// Agrupa los nodos que se pisarían a este zoom y despliega en espiral los que
/// tienen las mismas coordenadas cuando ya se está cerca.
fn arrange(
    base: &[[f32; 2]],
    visible: &BitSet,
    order: &[u32],
    radii: &[f32],
    zoom: f32,
) -> (Vec<[f32; 2]>, Vec<u32>, Vec<u32>) {
    let n = base.len();
    let mut at = base.to_vec();
    let mut rep: Vec<u32> = (0..n as u32).collect();
    let mut count = vec![1u32; n];
    let scale = map_node_zoom(zoom);
    let px = |u: u32| node_radius_px(radii[u as usize], scale);
    let shown = |u: u32| visible.get(u) && base[u as usize][0].is_finite();
    let mut free = BitSet::new(n);
    if zoom >= UNFOLD_ZOOM {
        let mut same: HashMap<[u32; 2], Vec<u32>> = HashMap::new();
        for &u in order.iter().filter(|&&u| shown(u)) {
            let p = base[u as usize].map(|x| (x * 512.0).round() as i32 as u32);
            same.entry(p).or_default().push(u);
        }
        // Un grupo enorme necesita más zoom para no invadir a los vecinos.
        let limit = (60.0 * zoom / UNFOLD_ZOOM) as usize;
        for v in same.values().filter(|v| v.len() > 1 && v.len() <= limit) {
            let step = v.iter().map(|&u| px(u)).fold(0.0, f32::max) * 2.0 + 7.0;
            for (i, &u) in v.iter().enumerate() {
                let (r, a) = (step * (i as f32).sqrt() / zoom, i as f32 * 2.399_963);
                let c = base[v[0] as usize];
                at[u as usize] = [c[0] + r * a.cos(), c[1] + r * a.sin()];
                free.insert(u);
            }
        }
    }
    let max = order.iter().map(|&u| px(u)).fold(0.0, f32::max);
    let cell = (max + 7.0) / zoom;
    let of = |p: [f32; 2]| p.map(|x| (x / cell).floor() as i32);
    let mut grid: HashMap<[i32; 2], Vec<u32>> = HashMap::new();
    for &u in order.iter().filter(|&&u| shown(u) && !free.get(u)) {
        grid.entry(of(base[u as usize])).or_default().push(u);
    }
    let mut taken = BitSet::new(n);
    for &u in order.iter().filter(|&&u| shown(u) && !free.get(u)) {
        if taken.get(u) {
            continue;
        }
        taken.insert(u);
        let (p, reach) = (base[u as usize], (px(u) + 7.0) / zoom);
        let c = of(p);
        for dx in -1..=1 {
            for dy in -1..=1 {
                let Some(list) = grid.get_mut(&[c[0] + dx, c[1] + dy]) else {
                    continue;
                };
                // Los ya agrupados salen de la lista: no se vuelven a mirar.
                list.retain(|&v| {
                    if taken.get(v) {
                        return v == u;
                    }
                    let q = base[v as usize];
                    if (q[0] - p[0]).hypot(q[1] - p[1]) > reach {
                        return true;
                    }
                    taken.insert(v);
                    rep[v as usize] = u;
                    at[v as usize] = p;
                    count[u as usize] += 1;
                    false
                });
            }
        }
    }
    (at, rep, count)
}

/// Error admitido al trazar un arco, en unidades del mapa.
fn tolerance(zoom: f32, edges: usize) -> f64 {
    // Con muchas aristas no se distingue la curvatura fina de ninguna.
    let (px, floor) = match edges {
        0..20_000 => (0.4, 0.02),
        20_000..80_000 => (1.0, 0.1),
        _ => (2.0, 0.3),
    };
    f64::from(px / zoom).max(floor)
}

fn point(p: [f32; 2]) -> LatLon {
    unproject(p)
}

/// Mismo desvío que las aristas paralelas del grafo.
fn bow(bend: i8) -> f64 {
    let k = f64::from(bend);
    k.signum() * 0.14 * k.abs().powf(0.8) * f64::from(u8::from(bend != 0))
}

impl Geometry {
    fn build(
        g: &Graph,
        (at, rep, count): (Vec<[f32; 2]>, Vec<u32>, Vec<u32>),
        visible: &BitSet,
        bends: &[i8],
        radii: &[f32],
        zoom: f32,
    ) -> Self {
        let t = &g.topo;
        let n = g.node_count();
        let tol = tolerance(zoom, g.edge_count());
        let arcs: Vec<Vec<Vec<[f32; 2]>>> = (0..g.edge_count())
            .into_par_iter()
            .map(|e| {
                let (a, b) = (t.edge_sources[e], t.edge_targets[e]);
                let (pa, pb) = (at[a as usize], at[b as usize]);
                let hidden = rep[a as usize] == rep[b as usize]
                    || !(visible.get(a) && visible.get(b))
                    || !(pa[0].is_finite() && pb[0].is_finite());
                if hidden {
                    return Vec::new();
                }
                arc(point(pa), point(pb), tol, bow(bends[e]))
            })
            .collect();
        let mut positions = at;
        let mut segments = Vec::new();
        let mut ranges = Vec::with_capacity(arcs.len() + 1);
        ranges.push(0);
        for (e, parts) in arcs.iter().enumerate() {
            let last = parts.len().saturating_sub(1);
            for (k, part) in parts.iter().enumerate() {
                let end = part.len() - 1;
                let mut from = u32::MAX;
                for (i, &p) in part.iter().enumerate() {
                    let id = if k == 0 && i == 0 {
                        rep[t.edge_sources[e] as usize]
                    } else if k == last && i == end {
                        rep[t.edge_targets[e] as usize]
                    } else {
                        positions.push(p);
                        positions.len() as u32 - 1
                    };
                    if i > 0 {
                        segments.push([from, id]);
                    }
                    from = id;
                }
            }
            ranges.push(segments.len() as u32);
        }
        let mut radii = radii.to_vec();
        radii.resize(positions.len().max(n), 0.0);
        Self {
            positions: Arc::new(positions),
            radii: Arc::new(radii),
            rep,
            count,
            segments,
            ranges,
        }
    }

    fn of(&self, e: u32) -> &[[u32; 2]] {
        let i = e as usize;
        &self.segments[self.ranges[i] as usize..self.ranges[i + 1] as usize]
    }

    /// Traduce la escena del grafo a la del mapa.
    fn scene(
        &self,
        nodes: &[NodeInstance],
        edges: &[(u32, EdgeInstance)],
        zoom: f32,
        version: u64,
    ) -> (Scene, Arc<Vec<[f32; 2]>>) {
        // El representante hereda las marcas de los que agrupa.
        let mut marks = vec![(0u32, 0u8); self.rep.len()];
        let shared = node_flag::SELECTED | node_flag::FOCUS | node_flag::ALERT;
        let alpha = |c: u32| c.to_le_bytes()[3];
        let placed = |u: u32| self.positions[u as usize][0].is_finite();
        for x in nodes {
            let m = &mut marks[self.rep[x.id as usize] as usize];
            m.0 |= x.flags & shared;
            m.1 = m.1.max(alpha(x.color));
        }
        let (mut plain, mut front) = (Vec::with_capacity(nodes.len()), Vec::new());
        for x in nodes {
            if self.rep[x.id as usize] != x.id || !placed(x.id) {
                continue;
            }
            let m = marks[x.id as usize];
            let [r, g, b, _] = x.color.to_le_bytes();
            let y = NodeInstance {
                id: x.id,
                color: u32::from_le_bytes([r, g, b, m.1]),
                flags: x.flags | m.0,
            };
            if y.flags == 0 {
                plain.push(y);
            } else {
                front.push(y);
            }
        }
        plain.append(&mut front);

        let mut out = Vec::with_capacity(edges.len() * 2);
        let mut extra: Option<Vec<[f32; 2]>> = None;
        let mut dashes = 0;
        for (e, x) in edges {
            if x.width_flags & edge_flag::LOOP != 0 {
                if self.count[x.src as usize] == 1 && self.rep[x.src as usize] == x.src {
                    out.push(*x);
                }
                continue;
            }
            let parts = self.of(*e);
            let style = x.width_flags
                & !(edge_flag::CURVED | edge_flag::DIRECTED | edge_flag::DASHED | BEND);
            let seg = |[a, b]: [u32; 2], more: u32| EdgeInstance {
                src: a,
                dst: b,
                color: x.color,
                width_flags: style | more,
            };
            let Some((&end, body)) = parts.split_last() else {
                continue;
            };
            let arrow = x.width_flags & edge_flag::DIRECTED;
            if x.width_flags & edge_flag::DASHED != 0 && dashes < MAX_DASHES {
                let v = extra.get_or_insert_with(|| self.positions.to_vec());
                let ends = dash(v, parts, zoom, &mut |s| {
                    dashes += 1;
                    out.push(seg(s, 0));
                });
                // El último trazo llega al nodo y lleva la flecha.
                if let Some(s) = ends {
                    out.push(seg(s, edge_flag::ARC | arrow));
                }
                continue;
            }
            out.extend(body.iter().map(|&s| seg(s, 0)));
            out.push(seg(end, edge_flag::ARC | arrow));
        }
        let positions = extra.map_or_else(|| self.positions.clone(), Arc::new);
        let mut radii = self.radii.clone();
        if positions.len() > radii.len() {
            Arc::make_mut(&mut radii).resize(positions.len(), 0.0);
        }
        let mut scene = Scene {
            version,
            nodes: plain,
            radii,
            ..Default::default()
        };
        scene.set_edges(out);
        (scene, positions)
    }
}

/// Bits de separación de una arista paralela, que el arco ya trae aplicada.
const BEND: u32 = 31 << 16;

/// Corta un trazado en trazos de 5,4 puntos cada 9. Devuelve el último, que
/// termina en el nodo de destino.
fn dash(
    v: &mut Vec<[f32; 2]>,
    parts: &[[u32; 2]],
    zoom: f32,
    add: &mut impl FnMut([u32; 2]),
) -> Option<[u32; 2]> {
    let (on, period) = (5.4 / zoom, 9.0 / zoom);
    let mut last = None;
    let mut run = 0.0f32;
    for &[a, b] in parts {
        let (p, q) = (v[a as usize], v[b as usize]);
        let d = [q[0] - p[0], q[1] - p[1]];
        let len = d[0].hypot(d[1]);
        let mut s = 0.0;
        // Un tramo larguísimo a mucho zoom no se corta en miles de trazos.
        if len / period > 2000.0 {
            add([a, b]);
            last = None;
            continue;
        }
        while s < len {
            let phase = (run + s) % period;
            let step = if phase < on {
                on - phase
            } else {
                period - phase
            };
            let e = (s + step.max(period * 1e-3)).min(len);
            if phase < on {
                if let Some(x) = last.take() {
                    add(x);
                }
                let mut vertex = |t: f32, end: u32, whole: bool| {
                    if whole {
                        return end;
                    }
                    v.push([p[0] + d[0] * t / len, p[1] + d[1] * t / len]);
                    v.len() as u32 - 1
                };
                let i = vertex(s, a, s == 0.0);
                let j = vertex(e, b, e >= len);
                last = Some([i, j]);
            }
            s = e;
        }
        run += len;
    }
    let end = parts.last()?[1];
    match last {
        // El hueco final se cierra con un trazo para que la flecha tenga base.
        Some([a, b]) if b != end => {
            add([a, b]);
            let p = v[b as usize];
            let q = v[end as usize];
            let len = (q[0] - p[0]).hypot(q[1] - p[1]).max(f32::MIN_POSITIVE);
            let t = (len - on * 0.5).max(0.0) / len;
            v.push([p[0] + (q[0] - p[0]) * t, p[1] + (q[1] - p[1]) * t]);
            Some([v.len() as u32 - 1, end])
        }
        x => x,
    }
}

impl App {
    pub fn on_map(&self) -> bool {
        self.map.is_some()
    }

    /// Mapa base con el detalle que corresponde al zoom.
    pub fn base_map(&self) -> Option<Arc<MapMesh>> {
        let m = self.map.as_ref()?;
        let fine = m.fine.as_ref().filter(|_| self.camera.zoom >= FINE_ZOOM);
        Some(fine.unwrap_or(&m.coarse).clone())
    }

    /// Escalón de zoom y versión de las coordenadas; en el grafo no cambian.
    pub(crate) fn map_key(&self) -> (i32, u64) {
        self.map
            .as_ref()
            .map_or((i32::MAX, 0), |m| (bucket(self.camera.zoom), m.coords))
    }

    /// Posición propia de un nodo, sin agrupar. `None` si no está en el mapa.
    pub fn place_of(&self, u: u32) -> Option<[f32; 2]> {
        let p = match &self.map {
            Some(m) => m.base.get(u as usize),
            None => self.positions.get(u as usize),
        };
        p.copied().filter(|p| p[0].is_finite())
    }

    /// El nodo se dibuja con su propio círculo.
    pub fn is_drawn(&self, u: u32) -> bool {
        self.map.as_ref().is_none_or(|m| {
            let g = &m.geometry;
            g.rep.get(u as usize) == Some(&u) && g.positions[u as usize][0].is_finite()
        })
    }

    /// Nodos agrupados bajo `u`, él incluido.
    pub fn members(&self, s: &SharedGraphState, u: u32) -> Vec<u32> {
        let grouped = self
            .map
            .as_ref()
            .map(|m| &m.geometry)
            .filter(|g| g.count.get(u as usize).is_some_and(|&c| c > 1));
        match grouped {
            Some(g) => (0..g.rep.len() as u32)
                .filter(|&v| {
                    g.rep[v as usize] == u
                        && s.masks.is_node_visible(v)
                        && g.positions[v as usize][0].is_finite()
                })
                .collect(),
            None => vec![u],
        }
    }

    pub fn group_size(&self, u: u32) -> usize {
        self.map
            .as_ref()
            .and_then(|m| m.geometry.count.get(u as usize))
            .map_or(1, |&c| c as usize)
    }

    /// Entra o sale del mapa y pone al día sus coordenadas.
    pub(crate) fn sync_map(&mut self, s: &mut SharedGraphState) {
        let on = s.map_mode && s.graph.is_some();
        if on && self.map.is_none() {
            self.enter_map(s);
        } else if !on && self.map.is_some() {
            self.leave_map();
        }
        let zoom = self.camera.zoom;
        let Some(m) = &mut self.map else { return };
        let columns = s.geo_columns();
        let Some(g) = &s.graph else { return };
        if m.revision != s.graph_revision || m.columns != columns {
            m.revision = s.graph_revision;
            let at = locate(&columns, g);
            m.base = at
                .iter()
                .map(|p| p.map_or(NOWHERE, graphaxis_geo::project))
                .collect();
            m.missing = (0..at.len() as u32)
                .filter(|&u| at[u as usize].is_none())
                .collect();
            m.columns = columns;
            m.moving.clear();
            m.carry = None;
            m.coords += 1;
        }
        if zoom >= FINE_ZOOM && m.fine.is_none() && !m.loading {
            m.loading = true;
            self.spawn("map", || {
                Some(Event::MapReady(Arc::new(MapMesh::load(Detail::Fine))))
            });
        }
    }

    pub(crate) fn map_ready(&mut self, mesh: Arc<MapMesh>) {
        if let Some(m) = &mut self.map {
            m.fine = Some(mesh);
            m.loading = false;
        }
    }

    fn enter_map(&mut self, s: &SharedGraphState) {
        let resume = self.engine.as_ref().is_some_and(|e| e.status.running());
        if let Some(e) = &self.engine {
            e.set_running(false);
        }
        self.map = Some(Box::new(MapState {
            revision: u64::MAX,
            columns: GeoColumns::default(),
            base: Vec::new(),
            missing: Vec::new(),
            coords: 0,
            moving: Vec::new(),
            geometry: Geometry::default(),
            key: None,
            coarse: Arc::new(MapMesh::load(Detail::Coarse)),
            fine: None,
            loading: false,
            graph: (self.camera, self.auto_fit),
            resume,
            tray_open: None,
            carry: None,
        }));
        self.editing.cancel();
        self.camera = self
            .map_camera
            .take()
            .unwrap_or_else(|| Camera::new([0.0, -220.0], 0.25, true));
        if s.graph_revision != self.map_seen {
            // La primera vez se encuadra lo que haya.
            self.map_seen = s.graph_revision;
            self.auto_fit = true;
            self.sync_map_and_fit(s);
        } else {
            self.auto_fit = false;
        }
    }

    fn sync_map_and_fit(&mut self, s: &SharedGraphState) {
        let columns = s.geo_columns();
        if let (Some(m), Some(g)) = (&mut self.map, &s.graph) {
            m.base = locate(&columns, g)
                .iter()
                .map(|p| p.map_or(NOWHERE, graphaxis_geo::project))
                .collect();
        }
        self.fit(s);
        self.camera.jump();
    }

    fn leave_map(&mut self) {
        let Some(m) = self.map.take() else { return };
        self.map_camera = Some(self.camera);
        (self.camera, self.auto_fit) = m.graph;
        if let Some(e) = &self.engine {
            self.positions = Arc::new(e.frames.snapshot());
            self.position_version += 1;
            if m.resume {
                e.set_running(true);
            }
        }
        self.hover = None;
    }

    /// Escena del mapa a partir de la del grafo. Rehace los arcos solo si
    /// cambian las coordenadas, los nodos visibles, sus radios o el zoom.
    pub(crate) fn map_scene(
        &mut self,
        g: &Graph,
        nodes: &[NodeInstance],
        edges: &[(u32, EdgeInstance)],
        version: u64,
    ) -> Option<Scene> {
        let m = self.map.as_mut()?;
        let step = bucket(self.camera.zoom);
        let zoom = 2f32.powf(step as f32 / 2.0);
        let n = g.node_count();
        let mut visible = BitSet::new(n);
        nodes.iter().for_each(|x| visible.insert(x.id));
        let key = Key {
            coords: m.coords,
            bucket: step,
            visible,
            radii: Arc::as_ptr(&self.radii) as usize,
        };
        if m.key.as_ref() != Some(&key) {
            let mut base = m.base.clone();
            for &(u, p) in &m.moving {
                base[u as usize] = p;
            }
            let placed = arrange(&base, &key.visible, &self.ranking, &self.radii, zoom);
            m.geometry = Geometry::build(g, placed, &key.visible, &self.bends, &self.radii, zoom);
            m.key = Some(key);
        }
        let (scene, positions) = m.geometry.scene(nodes, edges, zoom, version);
        self.positions = positions;
        self.position_version += 1;
        Some(scene)
    }

    /// Arista más cercana a un punto de pantalla, a menos de 6 puntos.
    pub(crate) fn arc_at(&self, s: &SharedGraphState, g: &Graph, p: [f32; 2]) -> Option<u32> {
        let geo = &self.map.as_ref()?.geometry;
        if geo.ranges.len() != g.edge_count() + 1 {
            return None;
        }
        let at = |u: u32| self.camera.to_screen(geo.positions[u as usize]);
        let mut best = (6.0f32, None);
        for e in 0..g.edge_count() as u32 {
            if !s.masks.is_edge_visible(&g.topo, e) {
                continue;
            }
            let i = e as usize;
            let (a, b) = (g.topo.edge_sources[i], g.topo.edge_targets[i]);
            if a == b && self.is_drawn(a) {
                let x = scene::edge_instance(g, &self.bends, e, 0, 1.0, 0);
                let c = at(a);
                let shape = graphaxis_render::geometry::EdgeShape::new(&x, c, c, self.node_px(a));
                let d = shape.distance(p);
                if d < best.0 {
                    best = (d, Some(e));
                }
                continue;
            }
            for &[a, b] in geo.of(e) {
                let d = to_segment(p, at(a), at(b));
                if d < best.0 {
                    best = (d, Some(e));
                }
            }
        }
        best.1
    }

    /// Trazado en pantalla del arco entre dos nodos cualesquiera.
    pub(crate) fn arc_paths(&self, rect: Rect, a: u32, b: u32) -> Vec<Vec<Pos2>> {
        let drawn = |u: u32| {
            let p = self.positions[u as usize];
            p[0].is_finite().then_some(p)
        };
        let (Some(pa), Some(pb)) = (drawn(a), drawn(b)) else {
            return Vec::new();
        };
        if pa == pb {
            return Vec::new();
        }
        let tol = f64::from(0.6 / self.camera.zoom).max(0.02);
        let screen = |p: &[f32; 2]| {
            let c = self.camera.to_screen(*p);
            rect.center() + vec2(c[0], c[1])
        };
        arc(point(pa), point(pb), tol, 0.0)
            .iter()
            .map(|part| part.iter().map(screen).collect::<Vec<_>>())
            .filter(|part| {
                let area = Rect::from_points(part);
                area.expand(2.0).intersects(rect)
            })
            .collect()
    }

    // --- Edición -----------------------------------------------------------------

    /// Muestra nodos en otro punto mientras se arrastran.
    pub(crate) fn preview_move(&mut self, s: &mut SharedGraphState, nodes: Vec<(u32, [f32; 2])>) {
        if let Some(m) = &mut self.map {
            m.moving = nodes;
            m.coords += 1;
            self.refresh(s);
        }
    }

    /// Escribe como coordenadas el punto en el que se han soltado los nodos.
    pub(crate) fn drop_moved(&mut self, s: &mut SharedGraphState) {
        let Some(m) = &mut self.map else { return };
        m.coords += 1;
        let moved = std::mem::take(&mut m.moving);
        let spots: Vec<_> = moved
            .into_iter()
            .map(|(u, p)| (u, point(p), Precision::Manual))
            .collect();
        if !spots.is_empty() {
            self.locate_nodes(s, &spots);
        }
    }

    /// Escribe las coordenadas de unos nodos en sus columnas.
    pub fn locate_nodes(&mut self, s: &mut SharedGraphState, spots: &[(u32, LatLon, Precision)]) {
        let l = self.lang();
        match s.locate(spots) {
            Ok(()) => {
                self.refresh(s);
                self.notify_undo(format!(
                    "{}: {}",
                    l.t("Situado en el mapa", "Placed on the map"),
                    names::nodes(spots.len(), l)
                ));
            }
            Err(e) => {
                self.error(e.text(l));
                self.refresh(s);
            }
        }
    }

    // --- Lienzo --------------------------------------------------------------------

    /// Contadores de los grupos y atribución del mapa base.
    pub fn paint_map(&self, p: &Painter, rect: Rect, t: &Tokens) {
        let Some(m) = &self.map else { return };
        self.paint_zone(p, rect, t);
        let mut left = MAX_BADGES;
        for x in &self.scene.nodes {
            let n = m.geometry.count[x.id as usize];
            if n < 2 {
                continue;
            }
            let c = self.screen(rect, x.id);
            if !rect.contains(c) {
                continue;
            }
            let r = self.node_px(x.id);
            let text = if n > 999 {
                "999+".to_owned()
            } else {
                n.to_string()
            };
            let g = p.layout_no_wrap(text, theme::mono(9.5), t.text);
            let size = vec2((g.size().x + 7.0).max(14.0), 14.0);
            let at = Rect::from_center_size(c + vec2(r * 0.75 + 4.0, -r * 0.75 - 4.0), size);
            p.rect(
                at,
                7.0,
                t.panel,
                Stroke::new(1.0, t.muted),
                egui::StrokeKind::Inside,
            );
            p.galley(at.center() - g.size() / 2.0, g, t.text);
            left -= 1;
            if left == 0 {
                break;
            }
        }
        p.text(
            rect.right_bottom() - vec2(8.0, 0.0),
            Align2::RIGHT_BOTTOM,
            format!(
                "{}: {}",
                self.t("Mapa base", "Base map"),
                graphaxis_geo::ATTRIBUTION
            ),
            FontId::proportional(9.0),
            t.muted,
        );
    }

    /// Selector entre el grafo y el mapa.
    pub fn mode_switch(&mut self, ui: &mut Ui, s: &mut SharedGraphState, rect: Rect) {
        let l = self.lang();
        // Si no cabe junto a la barra de edición, baja una fila.
        let y = if rect.width() < 620.0 { 74.0 } else { 28.0 };
        let area =
            Rect::from_center_size(pos2(rect.left() + 84.0, rect.top() + y), vec2(144.0, 36.0));
        let mut on = s.map_mode;
        Self::floating(ui, area, "mode", |ui| {
            segmented(
                ui,
                &mut on,
                &[(false, l.t("Grafo", "Graph")), (true, l.t("Mapa", "Map"))],
            );
        });
        if on != s.map_mode {
            self.later(Cmd::Map(on));
        }
    }

    /// Nodos sin coordenadas, para arrastrarlos a su sitio.
    pub fn tray(&mut self, ui: &mut Ui, s: &mut SharedGraphState, rect: Rect) {
        let (Some(m), Some(g)) = (&self.map, s.graph.clone()) else {
            return;
        };
        if m.missing.is_empty() {
            return;
        }
        let l = self.lang();
        let t = Tokens::of(ui);
        let n = m.missing.len();
        let open = m.tray_open.unwrap_or(rect.width() >= 620.0);
        let missing = &m.missing;
        let rows = n.min(7);
        let h = if open {
            78.0 + rows as f32 * 24.0
        } else {
            34.0
        };
        // Baja lo necesario para no tapar el selector ni la barra de edición.
        let top = match rect.width() {
            w if w < 380.0 => 100.0,
            w if w < 730.0 => 56.0,
            _ => 12.0,
        };
        let area = Rect::from_min_size(
            pos2(rect.right() - 212.0, rect.top() + top),
            vec2(200.0, h.min(rect.height() - top - 60.0).max(34.0)),
        );
        let (mut toggle, mut carry, mut find) = (false, None, false);
        ui.interact(area, ui.scope_id().with("tray"), Sense::click_and_drag());
        ui.painter().rect(
            area,
            theme::RADIUS,
            t.panel,
            Stroke::new(1.0, t.border),
            egui::StrokeKind::Inside,
        );
        let mut ui2 = ui.new_child(
            egui::UiBuilder::new()
                .id_salt("tray-content")
                .max_rect(area.shrink2(vec2(8.0, 4.0))),
        );
        let u = &mut ui2;
        u.spacing_mut().item_spacing.y = 2.0;
        u.horizontal(|ui| {
            let text = format!("{} ({n})", l.t("Sin ubicación", "No location"));
            ui.label(RichText::new(text).font(theme::strong(12.0)));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let icon = if open { Icon::Up } else { Icon::Down };
                let hint = if open {
                    l.t("Plegar", "Collapse")
                } else {
                    l.t("Desplegar", "Expand")
                };
                toggle = Btn::icon(icon).height(22.0).hint(hint).show(ui).clicked();
            });
        });
        if open {
            let list = area.height() - 72.0;
            egui::ScrollArea::vertical()
                .id_salt("tray-list")
                .max_height(list.max(24.0))
                .auto_shrink(false)
                .show_rows(u, 22.0, n, |ui, range| {
                    for &v in &missing[range] {
                        let (r, resp) = ui.allocate_exact_size(
                            vec2(ui.available_width(), 22.0),
                            Sense::click_and_drag(),
                        );
                        if resp.hovered() {
                            ui.painter().rect_filled(r, 3.0, t.hover);
                        }
                        let c = r.left_center() + vec2(8.0, 0.0);
                        ui.painter()
                            .circle_stroke(c, 3.5, Stroke::new(1.2, t.text2));
                        let label = crate::widgets::elide(
                            ui,
                            g.label(v),
                            FontId::proportional(12.0),
                            t.text,
                            r.width() - 24.0,
                        );
                        let at = pos2(c.x + 10.0, r.center().y - label.size().y / 2.0);
                        ui.painter().galley(at, label, t.text);
                        if resp.drag_started() {
                            carry = Some(v);
                        }
                        if resp.clicked() {
                            s.selection = vec![v];
                            s.selected_edge = None;
                            s.version += 1;
                        }
                        resp.on_hover_cursor(CursorIcon::Grab).on_hover_text(l.t(
                            "Arrástralo al mapa para situarlo",
                            "Drag it onto the map to place it",
                        ));
                    }
                });
            find = Btn::new(l.t("Buscar ubicaciones", "Find locations"))
                .with(Icon::Search)
                .full()
                .height(26.0)
                .show(u)
                .clicked();
        }
        if find {
            self.later(Cmd::Resolve);
        }
        let Some(m) = &mut self.map else { return };
        if toggle {
            m.tray_open = Some(!open);
        }
        m.carry = carry.or(m.carry);
        let Some(v) = m.carry else { return };
        let (at, down) = ui.input(|i| (i.pointer.latest_pos(), i.pointer.any_down()));
        let Some(at) = at.filter(|_| down || ui.input(|i| i.pointer.any_released())) else {
            m.carry = None;
            return;
        };
        let inside = rect.contains(at) && !area.contains(at);
        if down {
            ui.set_cursor_icon(CursorIcon::Grabbing);
            let p = ui.painter();
            let line = Stroke::new(2.0, if inside { t.accent } else { t.muted });
            p.circle(at, 7.0, t.canvas, line);
            let g = p.layout_no_wrap(g.label(v).to_owned(), theme::strong(12.0), t.text);
            let c = at + vec2(-g.size().x / 2.0, 12.0);
            crate::canvas::halo(p, c, &g, t.canvas);
            p.galley(c, g, t.text);
            ui.ctx().request_repaint();
            return;
        }
        m.carry = None;
        if inside {
            let d = at - rect.center();
            let w = self.camera.to_world([d.x, d.y]);
            if on_earth(w) {
                self.locate_nodes(s, &[(v, point(w), Precision::Manual)]);
                self.select(s, Some(v), false);
            }
        }
    }

    /// Encuadre de unos nodos en el mapa; sin ninguno, el mundo habitado.
    pub(crate) fn map_bounds(&self, nodes: impl Iterator<Item = u32>) -> ([f32; 2], [f32; 2]) {
        camera::bounds(nodes.filter_map(|u| self.place_of(u)))
            .unwrap_or(([-1900.0, -1350.0], [1900.0, 800.0]))
    }

    /// Lo que se está arrastrando en el mapa y dónde estaba.
    pub(crate) fn map_base(&self, nodes: &[u32]) -> Vec<(u32, [f32; 2])> {
        nodes
            .iter()
            .filter_map(|&u| Some((u, self.place_of(u)?)))
            .collect()
    }
}

/// El punto está dentro del mapa.
pub fn on_earth([x, y]: [f32; 2]) -> bool {
    let half = WORLD as f32 / 2.0;
    x.abs() <= half && y.abs() <= half
}

/// Coordenadas de un punto del lienzo en modo mapa.
pub fn coordinates(w: [f32; 2]) -> LatLon {
    point(w)
}

fn to_segment(p: [f32; 2], a: [f32; 2], b: [f32; 2]) -> f32 {
    let d = [b[0] - a[0], b[1] - a[1]];
    let len = d[0] * d[0] + d[1] * d[1];
    let t = if len > 0.0 {
        (((p[0] - a[0]) * d[0] + (p[1] - a[1]) * d[1]) / len).clamp(0.0, 1.0)
    } else {
        0.0
    };
    (p[0] - a[0] - d[0] * t).hypot(p[1] - a[1] - d[1] * t)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all(n: usize) -> BitSet {
        let mut v = BitSet::new(n);
        (0..n as u32).for_each(|u| {
            v.insert(u);
        });
        v
    }

    #[test]
    fn coincident_nodes_group_far_away_and_unfold_nearby() {
        let base = [[0.0, 0.0], [0.0, 0.0], [3.0, 0.0], [500.0, 0.0], NOWHERE];
        let (order, radii) = ([0, 1, 2, 3, 4], [4.0; 5]);
        let run = |zoom| arrange(&base, &all(5), &order, &radii, zoom);

        let (at, rep, count) = run(0.3);
        assert_eq!(rep, [0, 0, 0, 3, 4]);
        assert_eq!((count[0], count[3]), (3, 1));
        assert!(!at[4][0].is_finite());

        // Más cerca se separa el que solo estaba al lado.
        let (_, rep, count) = run(12.0);
        assert_eq!(rep, [0, 0, 2, 3, 4]);
        assert_eq!(count[0], 2);

        // Y a partir de cierto zoom, también los que comparten coordenadas.
        let (at, rep, count) = run(20.0);
        assert_eq!(rep, [0, 1, 2, 3, 4]);
        assert!(count.iter().all(|&c| c == 1));
        let gap = (at[1][0] - at[0][0]).hypot(at[1][1] - at[0][1]) * 20.0;
        assert!(
            gap > 2.0 * node_radius_px(4.0, map_node_zoom(20.0)),
            "{gap}"
        );
    }

    #[test]
    fn hidden_nodes_do_not_join_a_group() {
        let mut visible = all(3);
        visible.remove(1);
        let (_, rep, count) = arrange(&[[0.0; 2]; 3], &visible, &[1, 0, 2], &[4.0; 3], 0.3);
        assert_eq!((rep[2], count[0], count[1]), (0, 2, 1));
    }

    #[test]
    fn arcs_start_and_end_at_their_nodes() {
        let g = graphaxis_core::demos::Demo::GeoSupply.build();
        let cols = GeoColumns::detect(&g.nodes);
        let base: Vec<_> = locate(&cols, &g)
            .into_iter()
            .map(|p| p.map_or(NOWHERE, graphaxis_geo::project))
            .collect();
        let n = g.node_count();
        let order: Vec<u32> = (0..n as u32).collect();
        let (visible, radii) = (all(n), vec![4.0; n]);
        let arranged = arrange(&base, &visible, &order, &radii, 0.3);
        let m = Geometry::build(
            &g,
            arranged,
            &visible,
            &vec![0; g.edge_count()],
            &radii,
            0.3,
        );
        assert_eq!(m.radii.len(), m.positions.len());
        for e in 0..g.edge_count() as u32 {
            let ends = [
                g.topo.edge_sources[e as usize],
                g.topo.edge_targets[e as usize],
            ];
            let [a, b] = ends.map(|u| m.rep[u as usize]);
            let placed = ends.iter().all(|&u| base[u as usize][0].is_finite());
            let parts = m.of(e);
            assert_eq!(!parts.is_empty(), placed && a != b, "arista {e}");
            if let (Some(first), Some(last)) = (parts.first(), parts.last()) {
                assert_eq!((first[0], last[1]), (a, b));
            }
            // Ningún tramo cruza el mapa de lado a lado.
            for &[x, y] in parts {
                let dx = m.positions[x as usize][0] - m.positions[y as usize][0];
                assert!(dx.abs() < 1000.0, "arista {e}: {dx}");
            }
        }
    }

    #[test]
    fn the_screen_point_becomes_the_same_coordinates() {
        let p = coordinates(graphaxis_geo::project(LatLon {
            lat: 40.4168,
            lon: -3.7038,
        }));
        assert!((p.lat - 40.4168).abs() < 1e-4 && (p.lon + 3.7038).abs() < 1e-4);
    }
}
