use tauri::PhysicalSize;

use super::{
    LayoutKey, LayoutMode, LayoutRequest, Presentation, Silhouette, Viewport, WebviewAllocation,
};

fn allocation(width: u32, height: u32) -> WebviewAllocation {
    WebviewAllocation {
        css: (width, height),
        physical: PhysicalSize::new(width * 2, height * 2),
        origin: (3, 4),
        root: (width + 3, height + 4),
        scale: 2.0,
        state: 0,
    }
}

fn viewport(width: u32, height: u32) -> Viewport {
    Viewport {
        width: width.into(),
        height: height.into(),
        device_pixel_ratio: 2.0,
    }
}

fn reconcile(state: &mut Presentation, serial: u64, href: &str) -> LayoutKey {
    state.select(serial);
    assert!(state.reconcile(serial, href, |view| {
        Silhouette::full(view.physical.width, view.physical.height).ok()
    }));
    state.snapshot().unwrap().key.clone()
}

fn acknowledges(state: &Presentation, key: &LayoutKey, viewport: Viewport) -> bool {
    state
        .acknowledged(&LayoutRequest::Acknowledge {
            key: key.clone(),
            viewport,
        })
        .is_some()
}

#[test]
fn same_size_switches_and_three_rapid_generations_invalidate_old_commits() {
    let mut state = Presentation::default();
    state.allocation(Some(allocation(400, 600)));
    let a = reconcile(&mut state, 1, "A");
    let b = reconcile(&mut state, 2, "B");
    let c = reconcile(&mut state, 3, "C");
    let css = viewport(400, 600);
    assert_eq!(c.skin_content_key, "C");
    assert!(!state.select(2));
    assert!(!state.reconcile(2, "B", |_| panic!("obsolete generation")));
    assert_eq!(a.surface_incarnation, c.surface_incarnation);
    assert!(!acknowledges(&state, &a, css));
    assert!(!acknowledges(&state, &b, css));
    assert!(acknowledges(&state, &c, css));
}

#[test]
fn decode_and_acknowledgement_use_the_newest_allocation() {
    let mut state = Presentation::default();
    state.allocation(Some(allocation(400, 600)));
    let decode = reconcile(&mut state, 1, "A");
    state.allocation(Some(allocation(399, 600)));
    let ready = reconcile(&mut state, 1, "A");
    assert_eq!(state.snapshot().unwrap().viewport, [399, 600]);
    assert!(!acknowledges(&state, &decode, viewport(400, 600)));
    state.allocation(Some(allocation(398, 600)));
    let committed = reconcile(&mut state, 1, "A");
    assert!(!acknowledges(&state, &ready, viewport(399, 600)));
    assert!(acknowledges(&state, &committed, viewport(398, 600)));
}

#[test]
fn first_map_remap_reload_and_label_reuse_change_the_scope() {
    let mut state = Presentation::default();
    assert!(state.select(1));
    assert!(!state.reconcile(1, "A", |_| panic!("no allocation yet")));
    let allocation = allocation(400, 600);
    let css = viewport(400, 600);
    state.allocation(Some(allocation));
    let mapped = reconcile(&mut state, 1, "A");
    state.allocation(None);
    assert!(state.snapshot().is_none());
    assert!(!acknowledges(&state, &mapped, css));
    state.allocation(Some(allocation));
    let remap = reconcile(&mut state, 1, "A");
    assert_ne!(mapped.surface_incarnation, remap.surface_incarnation);
    assert!(!acknowledges(&state, &mapped, css));
    state.new_document();
    let reload = reconcile(&mut state, 1, "A");
    assert_ne!(remap.document_epoch, reload.document_epoch);
    assert!(!acknowledges(&state, &remap, css));

    let mut reused = Presentation::default();
    reused.allocation(Some(allocation));
    let fresh = reconcile(&mut reused, 1, "A");
    assert!(!acknowledges(&reused, &reload, css));
    assert!(acknowledges(&reused, &fresh, css));
}

#[test]
fn mismatching_viewport_requires_reflow_even_for_a_large_allocation() {
    let mut state = Presentation::default();
    state.allocation(Some(allocation(400, 600)));
    let authored = reconcile(&mut state, 1, "A");
    assert_eq!(state.snapshot().unwrap().mode, LayoutMode::Authored);
    let zoomed = viewport(320, 480);
    assert!(!acknowledges(&state, &authored, zoomed));
    assert!(state.observe(&authored, zoomed));
    let reflow = reconcile(&mut state, 1, "A");
    assert_eq!(state.snapshot().unwrap().mode, LayoutMode::Reflowed);
    assert!(!acknowledges(&state, &authored, viewport(400, 600)));
    assert!(!acknowledges(&state, &reflow, zoomed));
    assert!(state.observe(&reflow, viewport(400, 600)));
    reconcile(&mut state, 1, "A");
    assert_eq!(state.snapshot().unwrap().mode, LayoutMode::Authored);
}

#[test]
fn resize_scale_origin_and_compositor_changes_each_invalidate_the_native_cut() {
    let mut state = Presentation::default();
    let base = allocation(400, 600);
    let mut last = base;
    let css = viewport(400, 600);
    state.allocation(Some(base));
    let mut old = reconcile(&mut state, 1, "A");
    for next in [
        WebviewAllocation {
            origin: (8, 4),
            ..base
        },
        WebviewAllocation {
            root: (410, 610),
            ..base
        },
        WebviewAllocation { state: 1, ..base },
        WebviewAllocation {
            scale: 1.0,
            physical: PhysicalSize::new(400, 600),
            ..base
        },
    ] {
        assert!(state.allocation(Some(next)));
        assert!(!state.allocation(Some(next)));
        assert!(state.snapshot().is_none());
        let current = reconcile(&mut state, 1, "A");
        assert_ne!(old.geometry_revision, current.geometry_revision);
        assert_eq!(old.surface_incarnation, current.surface_incarnation);
        assert!(!acknowledges(&state, &old, css));
        old = current;
        last = next;
    }
    assert!(!acknowledges(&state, &old, css), "scale has changed");
    let matching = Viewport {
        device_pixel_ratio: last.scale,
        ..css
    };
    assert!(acknowledges(&state, &old, matching));
}

#[test]
fn layout_wire_uses_an_opaque_key_and_a_window_local_event() {
    use crate::event_dispatch::WebviewEvent;

    let mut state = Presentation::default();
    state.allocation(Some(allocation(400, 600)));
    reconcile(&mut state, 1, "skin://localhost/pack/tokens.css");
    let event = WebviewEvent::SkinLayoutChanged {
        window: "buddy-list".to_owned(),
        layout: state.snapshot().unwrap().clone(),
    };
    assert!(event.audience().includes("buddy-list"));
    assert!(!event.audience().includes("chat-ann"));
    let message = event.envelope(None).unwrap();
    assert_eq!(message.channel, "skin-layout-event");
    assert_eq!(message.payload["mode"], "authored");
    assert_eq!(message.payload["viewport"], serde_json::json!([400, 600]));
    let request: super::LayoutRequest = serde_json::from_value(serde_json::json!({
        "type": "acknowledge",
        "key": message.payload["key"],
        "viewport": { "width": 400, "height": 600, "devicePixelRatio": 2 },
    }))
    .unwrap();
    assert!(state.acknowledged(&request).is_some());
}

#[test]
fn querying_and_measuring_without_a_commit_leave_input_rectangular() {
    let mut state = Presentation::default();
    state.allocation(Some(allocation(400, 600)));
    let key = reconcile(&mut state, 1, "A");
    let viewport = viewport(400, 600);
    assert!(!state.observe(&key, viewport));
    assert!(state.acknowledged(&LayoutRequest::Query).is_none());
    let observation = LayoutRequest::Observe {
        key: key.clone(),
        viewport,
    };
    assert!(state.acknowledged(&observation).is_none());
    assert!(acknowledges(&state, &key, viewport));
}

/// A skin switch whose resize failed (sizing `Switched::Kept`) leaves the
/// window at the size it held: the presentation takes that actual
/// allocation, never the size asked for, so a 200 x 300 window under a pack
/// whose authored minimum is 340 x 520 lays the new skin reflowed.
#[test]
fn a_size_kept_by_a_failed_switch_lays_the_new_skin_reflowed() {
    let minimum = (340, 520);
    let mut state = Presentation::default();
    state.allocation(Some(allocation(200, 300)));
    assert!(state.select(1));
    assert!(state.reconcile(1, "new pack", |view| {
        (view.css.0 >= minimum.0 && view.css.1 >= minimum.1)
            .then(|| Silhouette::full(view.physical.width, view.physical.height).ok())
            .flatten()
    }));
    let snapshot = state.snapshot().unwrap();
    assert_eq!(snapshot.mode, LayoutMode::Reflowed);
    assert_eq!(snapshot.viewport, [200, 300]);
}
