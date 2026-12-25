//! Flujo y escenarios regionales a través del estado compartido.

use graphaxis_algo::Task;
use graphaxis_core::{
    demos::Demo,
    detect::{Measure, Roles},
    io::Mapping,
    project::{Project, Source},
    view::metric,
    On, Value,
};
use graphaxis_geo::zones::{countries, within, Country};
use graphaxis_mcp::{jobs, Job, JobInput, SharedGraphState};

fn demo() -> SharedGraphState {
    let mut s = SharedGraphState::default();
    s.load(
        Demo::GeoSupply.build(),
        Source::Embedded,
        Mapping::default(),
    );
    s
}

fn run(s: &mut SharedGraphState, j: &Job) -> jobs::JobOutput {
    let input = JobInput::capture(s).unwrap();
    let out = jobs::execute(j, &input, &Task::default()).unwrap();
    assert!(jobs::apply(s, j, &out));
    out
}

const CHEAPEST: Job = Job::MinCost { by: Measure::Cost };

#[test]
fn columns_are_recognised_by_name() {
    let r = demo().supply_roles();
    assert_eq!(r.cost.as_deref(), Some("cost"));
    assert_eq!(r.time.as_deref(), Some("lead_time_days"));
    assert_eq!(r.capacity.as_deref(), Some("capacity"));
    assert_eq!(r.supply.as_deref(), Some("supply"));
    assert_eq!(r.demand.as_deref(), Some("demand"));
    assert_eq!(r.distance, None);
}

#[test]
fn all_supply_goes_to_all_demand_when_nothing_is_chosen() {
    let mut s = demo();
    assert!(s.can_flow());
    let most = run(&mut s, &Job::MaxFlow).flow.unwrap().1;
    let cheap = run(&mut s, &CHEAPEST).flow.unwrap().1;
    assert!((most.value - cheap.value).abs() < 1e-6);
    assert!(cheap.value > 0.0 && cheap.value <= cheap.demand.unwrap() + 1e-6);
    // Entregar lo mismo mirando otra cosa nunca sale más barato.
    let by_hops = run(&mut s, &Job::MinCost { by: Measure::Hops });
    let g = s.graph.as_ref().unwrap();
    let cost = g.edges.data("cost").unwrap();
    let flow = by_hops.flow.unwrap().0.edge_flow;
    let paid: f64 = flow
        .iter()
        .enumerate()
        .map(|(e, x)| x * cost.num(e as u32).unwrap_or(0.0))
        .sum();
    assert!(paid + 1e-6 >= cheap.cost.unwrap());
}

#[test]
fn changing_a_cost_marks_the_flow_as_outdated() {
    let mut s = demo();
    run(&mut s, &CHEAPEST);
    assert!(s.flow.is_some());
    s.apply_edit("a", "a", |e| {
        e.set(On::Nodes, 0, "city", &Value::Text("X".into()))
    })
    .unwrap();
    assert!(s.flow.is_some() && !s.stale.metrics.contains(metric::FLOW));
    s.apply_edit("b", "b", |e| {
        e.set(On::Edges, 0, "cost", &Value::Float(1.0))
    })
    .unwrap();
    assert!(s.flow.is_none() && s.stale.metrics.contains(metric::FLOW));
    let jobs = s.stale_jobs();
    assert!(jobs.iter().any(|j| matches!(j, Job::MinCost { .. })));
    s.undo().unwrap();
    assert!(s.flow.is_some() && s.stale.metrics.is_empty());
}

#[test]
fn a_node_is_never_on_both_sides() {
    let mut s = demo();
    s.set_ends(true, vec![1, 2, 3]);
    s.set_ends(false, vec![3, 4]);
    assert_eq!(s.terminals, (vec![1, 2], vec![3, 4]));
}

#[test]
fn losing_a_country_measures_supply_and_is_undone_with_the_drop() {
    let mut s = demo();
    let g = s.graph.clone().unwrap();
    let c = s.geo_columns();
    let list = countries(&g, &c);
    let china = Country::parse("CN").unwrap();
    assert_eq!(Some(&china), Country::parse("China").as_ref());
    let nodes = list[&china].clone();
    assert!(!nodes.is_empty());
    s.checkpoint("Simular", "Simulate");
    s.set_dropped(&nodes, &[]);
    let job = Job::Regional {
        zone: Default::default(),
        by: Measure::Cost,
    };
    let r = run(&mut s, &job).scenario.unwrap();
    assert!(r.supply && r.result.lost() > 0.0);
    assert!(r.result.served_before >= r.result.served_after);
    let total = r.result.lost_inside + r.result.lost_outside();
    assert!((total - r.result.lost()).abs() < 1e-6 || total > r.result.lost());
    assert!(s.scenario.is_some());
    s.undo().unwrap();
    assert!(s.scenario.is_none() && !s.has_drops());
}

#[test]
fn a_radius_takes_only_what_is_near() {
    let s = demo();
    let g = s.graph.as_ref().unwrap();
    let c = s.geo_columns();
    let at = graphaxis_geo::locate(&c, g);
    let center = at.iter().flatten().next().copied().unwrap();
    let near = within(g, &c, center, 800.0);
    for (u, p) in at.iter().enumerate() {
        let inside = p.is_some_and(|p| graphaxis_geo::haversine_km(center, p) <= 800.0);
        assert_eq!(near.contains(&(u as u32)), inside);
    }
}

#[test]
fn roles_travel_with_the_project_and_follow_renames() {
    let mut s = demo();
    let mut r = s.roles.clone();
    r.cost = Some("lead_time_days".into());
    r.capacity = Some(String::new());
    r.measure = Some(Measure::Cost);
    s.set_roles(r);
    s.apply_edit("c", "c", |e| {
        e.rename_column(On::Edges, "lead_time_days", "días")
    })
    .unwrap();
    let dir = std::env::temp_dir().join(format!("graphaxis-sup-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("p.graphaxis");
    s.save_job(true).unwrap().write(&path).unwrap();
    let mut t = SharedGraphState::default();
    t.open(Project::load(&path).unwrap());
    std::fs::remove_dir_all(&dir).unwrap();
    let r = t.supply_roles();
    assert_eq!(
        (r.cost.as_deref(), r.capacity.as_deref()),
        (Some("días"), None)
    );
    assert_eq!(r.measure(), Measure::Cost);
}

#[test]
fn the_measure_defaults_to_the_first_column_available() {
    let mut s = demo();
    assert_eq!(s.supply_roles().measure(), Measure::Cost);
    // Sin columna de coste se pasa al tiempo; lo elegido manda si existe.
    let mut r = s.roles.clone();
    r.cost = Some(String::new());
    s.set_roles(r.clone());
    assert_eq!(s.supply_roles().measure(), Measure::Time);
    r.measure = Some(Measure::Hops);
    s.set_roles(r.clone());
    assert_eq!(s.supply_roles().measure(), Measure::Hops);
    r.measure = Some(Measure::Distance);
    s.set_roles(r);
    assert_eq!(s.supply_roles().measure(), Measure::Time);
    assert_eq!(Roles::default().measure(), Measure::Hops);
}
