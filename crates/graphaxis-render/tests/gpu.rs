//! Render real en GPU (o en un adaptador por software). Se omite sin adaptador.

use graphaxis_render::{
    edge_flag, node_flag, offscreen, pipeline::FrameParams, scene::pack_rgba, Camera, EdgeInstance,
    NodeInstance, Scene, Theme,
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
        EdgeInstance::new(1, 0, white, 4.0, edge_flag::CURVED | edge_flag::FOCUS),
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
    let img = offscreen::render(&device, &queue, &scene, &pos, &params).unwrap();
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
