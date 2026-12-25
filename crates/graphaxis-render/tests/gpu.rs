//! Render real en GPU (o en un adaptador por software). Se omite sin adaptador.

use graphaxis_geo::{project, Detail, LatLon, MapMesh};
use graphaxis_render::{
    edge_flag, geometry::EdgeShape, node_flag, offscreen, pipeline::FrameParams, scene::pack_rgba,
    Camera, EdgeInstance, NodeInstance, Scene, Theme,
};
use std::sync::Arc;

fn device() -> Option<(wgpu::Device, wgpu::Queue)> {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter = pollster::block_on(instance.request_adapter(&Default::default())).ok()?;
    pollster::block_on(adapter.request_device(&Default::default())).ok()
}

#[test]
fn draws_nodes_edges_and_flags() {
    let Some((device, queue)) = device() else {
        eprintln!("sin adaptador GPU: prueba omitida");
        return;
    };
    let green = pack_rgba([43, 138, 107], 255);
    let mut scene = Scene {
        version: 1,
        radii: Arc::new(vec![20.0, 20.0, 20.0]),
        nodes: vec![
            NodeInstance {
                id: 0,
                color: green,
                flags: node_flag::SELECTED | node_flag::ALERT,
            },
            NodeInstance {
                id: 1,
                color: green,
                flags: 0,
            },
            NodeInstance {
                id: 2,
                color: green,
                flags: node_flag::GHOST,
            },
        ],
        ..Default::default()
    };
    let white = pack_rgba([255, 255, 255], 255);
    scene.set_edges(vec![
        EdgeInstance::new(
            1,
            0,
            white,
            4.0,
            edge_flag::CURVED | edge_flag::bend(1) | edge_flag::FOCUS,
        ),
        EdgeInstance::new(0, 1, white, 4.0, edge_flag::DIRECTED | edge_flag::FOCUS),
        EdgeInstance::new(0, 2, white, 4.0, edge_flag::DASHED | edge_flag::FOCUS),
    ]);
    assert_eq!(scene.straight_edges, 2);
    let params = FrameParams {
        camera: Camera::at([0.0, 0.0], 1.0),
        viewport: [400.0, 300.0],
        pixels_per_point: 1.0,
        edge_alpha: 0.5,
        arrows: true,
        theme: Theme::DARK,
    };
    let pos = [[-120.0, 0.0], [120.0, 0.0], [-120.0, 110.0]];
    let img = offscreen::render(&device, &queue, &scene, &pos, None, &params).unwrap();
    assert_eq!((img.width, img.height), (400, 300));
    let px = |x: i32, y: i32| {
        let i = (((y + 150) * 400 + x + 200) * 4) as usize;
        [img.rgba[i], img.rgba[i + 1], img.rgba[i + 2]]
    };
    let close = |a: [u8; 3], b: [u8; 3]| a.iter().zip(b).all(|(x, y)| x.abs_diff(y) <= 3);
    assert!(
        close(px(-120, 0), [43, 138, 107]),
        "centro {:?}",
        px(-120, 0)
    );
    assert!(close(px(0, 0), [255, 255, 255]), "arista {:?}", px(0, 0));
    // La curva 1→0 se separa hacia un lado sin invadir la recta.
    assert!((-25..-8).any(|y| px(0, y)[0] > 200) ^ (8..25).any(|y| px(0, y)[0] > 200));
    // Anillo de alerta carmesí alrededor del nodo 0 y nodo fantasma sin relleno.
    let ring = px(-120, -23);
    assert!(ring[0] > ring[1] + 60, "anillo {ring:?}");
    assert!(px(-113, 110)[1] < 60, "fantasma {:?}", px(-113, 110));
    // La discontinua alterna trazos y huecos.
    let line: Vec<bool> = (30..80).map(|y| px(-120, y)[0] > 128).collect();
    assert!(line.windows(2).filter(|w| w[0] != w[1]).count() >= 6);
    let dir = std::env::temp_dir().join("graphaxis-render-test.png");
    img.save_png(&dir).unwrap();
    let f = std::io::BufReader::new(std::fs::File::open(&dir).unwrap());
    let info = png::Decoder::new(f).read_info().unwrap();
    assert_eq!(info.info().width, 400);
    std::fs::remove_file(dir).unwrap();
}

/// Lo que pinta el sombreador coincide con la geometría en CPU, que usan la
/// selección de aristas y la exportación a SVG.
#[test]
fn loops_and_parallels_match_the_cpu_geometry() {
    let Some((device, queue)) = device() else {
        eprintln!("sin adaptador GPU: prueba omitida");
        return;
    };
    let white = pack_rgba([255, 255, 255], 255);
    let make = |a, b, flags| {
        EdgeInstance::new(
            a,
            b,
            white,
            3.0,
            flags | edge_flag::CURVED | edge_flag::FOCUS,
        )
    };
    let edges = vec![
        make(0, 1, edge_flag::bend(-2)),
        make(0, 1, edge_flag::bend(-1)),
        make(0, 1, edge_flag::bend(1)),
        make(0, 1, edge_flag::bend(3)),
        make(0, 0, edge_flag::LOOP | edge_flag::bend(0)),
        make(1, 1, edge_flag::LOOP | edge_flag::bend(2)),
    ];
    let pos = [[-120.0f32, 60.0], [120.0, 40.0]];
    let radii = [18.0f32, 9.0];
    let mut scene = Scene {
        version: 1,
        radii: Arc::new(radii.to_vec()),
        nodes: vec![NodeInstance {
            id: 0,
            color: pack_rgba([90, 90, 90], 255),
            flags: node_flag::PINNED,
        }],
        ..Default::default()
    };
    scene.set_edges(edges.clone());
    assert_eq!(scene.straight_edges, 0);
    let params = FrameParams {
        camera: Camera::at([0.0, 0.0], 1.0),
        viewport: [400.0, 300.0],
        pixels_per_point: 1.0,
        edge_alpha: 1.0,
        arrows: false,
        theme: Theme::DARK,
    };
    let img = offscreen::render(&device, &queue, &scene, &pos, None, &params).unwrap();
    let px = |x: f32, y: f32| {
        let i = (((y + 150.0) as usize) * 400 + (x + 200.0) as usize) * 4;
        img.rgba[i]
    };
    for e in &edges {
        let (a, b) = (pos[e.src as usize], pos[e.dst as usize]);
        let shape = EdgeShape::new(e, a, b, radii[e.src as usize]);
        for t in [0.2, 0.35, 0.5, 0.65, 0.8] {
            let [x, y] = shape.point(t);
            assert!(px(x, y) > 200, "{shape:?} en {t}: {}", px(x, y));
            assert!(shape.distance([x, y]) < 1.0);
        }
    }
    // El nodo fijado lleva un punto central del color del acento.
    assert!(px(-120.0, 60.0) > 200 && px(-110.0, 60.0) < 120);
}

#[test]
fn the_map_is_drawn_under_the_graph() {
    let Some((device, queue)) = device() else {
        eprintln!("sin adaptador GPU: prueba omitida");
        return;
    };
    let map = Arc::new(MapMesh::load(Detail::Coarse));
    let spot = |lat, lon| project(LatLon { lat, lon });
    let scene = Scene {
        version: 1,
        radii: Arc::new(vec![6.0]),
        nodes: vec![NodeInstance {
            id: 0,
            color: pack_rgba([255, 0, 0], 255),
            flags: 0,
        }],
        ..Default::default()
    };
    let camera = Camera::new([0.0, 0.0], 0.3, true);
    let params = FrameParams {
        camera,
        viewport: [400.0, 400.0],
        pixels_per_point: 1.0,
        edge_alpha: 0.5,
        arrows: true,
        theme: Theme::LIGHT,
    };
    let madrid = spot(40.4, -3.7);
    let img = offscreen::render(&device, &queue, &scene, &[madrid], Some(&map), &params).unwrap();
    let px = |w: [f32; 2]| {
        let p = camera.to_screen(w).map(|x| (x + 200.0) as usize);
        let i = (p[1] * 400 + p[0]) * 4;
        [img.rgba[i], img.rgba[i + 1], img.rgba[i + 2]]
    };
    let same =
        |c: [f32; 4], got: [u8; 3]| (0..3).all(|i| ((c[i] * 255.0) as u8).abs_diff(got[i]) < 4);
    assert_eq!(px(madrid), [255, 0, 0]);
    let (land, sea) = (px(spot(24.0, 5.0)), px(spot(30.0, -45.0)));
    assert!(same(params.theme.land, land), "tierra {land:?}");
    assert!(same(params.theme.background, sea), "mar {sea:?}");
}
