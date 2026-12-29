use super::*;

const LIB: &str = "crates/x/src/a.rs";

/// `src` as a file of a crate the simulator runs.
fn in_sim(src: &str) -> Vec<String> {
    scan(LIB, src, &rules_for(LIB, true))
}

/// `src` as `rel`, in a crate the simulator does not run.
fn outside(rel: &str, src: &str) -> Vec<String> {
    scan(rel, src, &rules_for(rel, false))
}

#[test]
fn flags_std_instants_through_imports_and_renames() {
    let src = "use std::time::{Duration, Instant};
                   use std::time::Instant as Wall;
                   use std::time;
                   fn a() { Instant::now(); Wall::now(); time::Instant::now(); std::time::Instant::now(); }";
    let hits = in_sim(src);
    assert_eq!(hits.len(), 4, "{hits:?}");
    assert!(hits[0].contains("a.rs:4"), "{hits:?}");
}

#[test]
fn passes_tokio_instants_and_flags_the_rest() {
    let src = "use tokio::time::Instant;
                   fn a() { Instant::now(); tokio::time::Instant::now().into_std(); }
                   fn b() { std::time::SystemTime::now(); chrono::Utc::now(); Local::now();
                            std::thread::sleep(d); tokio::time::sleep(d); }";
    let hits = in_sim(src);
    assert_eq!(hits.len(), 4, "{hits:?}");
    assert!(hits.iter().all(|h| !h.contains("  tokio")), "{hits:?}");
}

/// A frontend may measure how long; it may not say when.
#[test]
fn a_crate_outside_the_sim_may_measure_but_not_date() {
    let src = "use std::time::{Instant, SystemTime};
                   fn a() { Instant::now(); std::thread::sleep(d); }
                   fn b() { SystemTime::now(); chrono::Local::now(); }";
    let hits = outside("crates/rekindle-tui/src/app.rs", src);
    assert_eq!(hits.len(), 2, "{hits:?}");
    assert!(hits.iter().all(|h| h.contains(FROM_THE_CLOCK)), "{hits:?}");
}

#[test]
fn a_clock_is_made_only_where_a_process_starts() {
    let src = "use rekindle_utils::{Clock, SystemClock as Wall};
                   fn a() { run(Arc::new(Wall)); rekindle_utils::SystemClock::default();
                            clock.now_ms(); }";
    for (file, _) in PROCESS_STARTS {
        assert_eq!(outside(file, src), [] as [String; 0], "{file}");
    }
    let hits = outside(LIB, src);
    assert_eq!(hits.len(), 2, "{hits:?}");
}

/// Being where a process starts allows the one clock, not a read beside it.
#[test]
fn a_process_start_still_may_not_read_the_time_itself() {
    let (file, _) = PROCESS_STARTS[0];
    let hits = outside(file, "fn a() { std::time::SystemTime::now(); }");
    assert_eq!(hits.len(), 1, "{hits:?}");
}

#[test]
fn flags_v7_uuids() {
    let src = "use uuid::Uuid;
                   fn a() { Uuid::now_v7(); uuid::Uuid::new_v7(ts); Uuid::new_v4(); }";
    let hits = outside(LIB, src);
    assert_eq!(hits.len(), 2, "{hits:?}");
}

#[test]
fn flags_re_exports_of_the_system_clock_under_any_name() {
    let src = "pub use rekindle_utils::SystemClock;
                   pub(crate) use rekindle_utils::time::SystemClock as Wall;
                   use rekindle_utils::Clock;
                   pub use rekindle_utils::Clock as C;";
    let hits = outside(LIB, src);
    assert_eq!(hits.len(), 2, "{hits:?}");
}

#[test]
fn flags_reads_inside_macro_bodies() {
    let src = "use chrono::Utc;
                   use std::time::Instant;
                   fn a() {
                       tracing::info!(at = Utc::now(), \"x\");
                       let v = serde_json::json!({ \"t\": std::time::SystemTime::now() });
                       tokio::select! { _ = f() => { Instant::now(); } }
                       format!(\"{}\", tokio::time::Instant::now().elapsed().as_secs());
                   }";
    let hits = in_sim(src);
    assert_eq!(hits.len(), 3, "{hits:?}");
}

#[test]
fn a_window_reads_the_nodes_time_not_its_own() {
    let src = "/** Not `Date.now()`. */
// new Date() is refused too
const a = Date.now();
const b = new Date().toDateString();
const shown = new Date(nodeNowMs()).toDateString();
const took = performance.now() - started;";
    let hits = scan_frontend("src/a.ts", src);
    assert_eq!(hits.len(), 2, "{hits:?}");
    assert!(hits[0].starts_with("src/a.ts:3"), "{hits:?}");
}

#[test]
fn ignores_test_code() {
    let src = "use std::time::Instant;
                   #[cfg(test)] mod tests { fn t() { std::time::Instant::now(); } }
                   #[test] fn t2() { Instant::now(); }";
    assert_eq!(in_sim(src), [] as [String; 0]);
}
