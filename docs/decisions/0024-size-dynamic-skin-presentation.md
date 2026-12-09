# 0024 — Present skins at the actual window size

- **Status:** Accepted (lead decision, 2026-11-28, recorded in the plan log)
- **Date:** 2026-11-28
- **Related:** [0013](0013-per-window-event-router.md), [0020](0020-domain-logic-in-host-and-tier-crates.md), [UI and Visual Skin](../architecture/ui-skin.md)

## Context and problem statement

In the COSMIC native Wayland run recorded by the s54wl and s54tile lanes, the buddy list and chat retained their existing sheets while a switch to Classic timed out. The allocated canvases were 368 × 555 and 332 × 290. Classic's validated minima were 371 × 430 and 371 × 270 respectively. GTK can suppress an unchanged configure and its Wayland frame clock can wait while an occluded surface receives no frame callback. The XWayland floating run passed 11 of 11 checks.

## Decision drivers

- Preserve the original artwork and layout wherever the validated geometry permits it.
- Keep every applicable control usable, including controls defined only in the skin.
- Respect compositor-assigned geometry and keep native input aligned with the live document.

## Decision outcome

The Host supplies validated skin content and semantic controls. The desktop makes each matching frames and stylesheet generation available immediately, including for bootstrap and reload. Native allocation, configure and paint are independent of this delivery.

On Linux the GTK WebView allocation and its origin relative to the GDK root are authoritative. The controller samples allocation, configure, scale, compositor state, map, document and skin changes. The shell measures its untransformed viewport to confirm CSS extent. When both axes meet the validated pack minimum, the CSS extent agrees with the allocation, geometry is within the authored budget and the Host’s content minimum fits inside the pack’s content box and any tree slot that mounts it, the window uses the authored layout. The Host uses the same content geometry to compute the shell minimum and the desktop’s initial preferred size. Otherwise it uses the same skin in an opaque rectangular reflow with semantic control order, wrapping, 24 × 24 CSS pixel targets and vertical scrolling.

When the skin changes, a floating window (one the window manager neither maximizes nor makes fullscreen; xdg-shell's `tiled_*` states only say which edges touch something, and do not constrain the size) requests the incoming pack’s preferred size: the pack’s default for that window, else the window kind’s size, held within the pack’s served limits. A failed request is logged as a warning naming the window and size, and the window keeps its size. A request is read back once the size holds still. On a Wayland compositor that marks floating windows tiled (COSMIC's default: cosmic-comp `0681eaf6` `CosmicWindow::new` calls `set_tiled(true)` while `clip_floating_windows` is on; upstream pop-os/cosmic-comp#3029), GTK 3 ignores the client's resize. `should_use_fixed_size` (`gdk/wayland/gdkwindow-wayland.c:1717`) counts `GDK_WINDOW_STATE_TILED`, and `gdk_wayland_window_move_resize` (`:3783`) recommits the current size; xdg-shell itself constrains the size only when maximized, fullscreen or resizing. Such a window keeps its allocation, the warning names the tiled state as the cause, and the skin lays out for that allocation. Rekindle does not work around GTK's size path. The window’s actual allocation, whether it is imposed by the compositor, resized by the user or kept after a failed request, still decides which layout appears. In compact layout the Host decides each node’s presentation: the shell mounts application content and controls, shows the Host’s words and complete compact icons (at most 48 px), and omits decorative pieces. A refused icon keeps its art and is marked visibly disabled. The rectangular frame uses the pack’s palette.

A layout snapshot binds the surface incarnation, document epoch, skin content key, geometry revision and scale. During a transition input is rectangular. A matching acknowledgement of the committed authored layout permits tightening the input region to the silhouette and interactive targets, projected into the root and clipped to its bounds. A reflowed layout and an unacknowledged transition keep rectangular input.

## Consequences

- Pack minima and size hints inform the initial preferred size. Live presentation supersedes SK4's pack-derived native constraints, retained generations, size refusals and deferred resizing.
- Stable per-surface decoration policy replaces per-skin shadow margins, compensating resizes and paint holds. The compositor may temporarily receive input over transparent areas during a transition.
- First reveal waits for document readiness and may wait for a valid surface under a bounded deadline. Real asset failures keep the per-delivery watchdog and per-window reporting.
- On macOS, order a pending skin window into AppKit at zero opacity without taking focus or accepting mouse events. This gives WebKit a mapped surface while the skin and layout commit. Reveal restores opacity and input. The window remains in the staging state until then, even when AppKit already reports it as visible.
- The shell preserves active tabs, semantic focus, drafts and scroll anchors while layout mode changes. The Host continues to own words, applicability and actions under ADR 0020.
