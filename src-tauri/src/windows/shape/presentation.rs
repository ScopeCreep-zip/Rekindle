use std::sync::atomic::{AtomicU64, Ordering};

use serde::{Deserialize, Serialize};
use tauri::PhysicalSize;

use super::Silhouette;

static NEXT_REVISION: AtomicU64 = AtomicU64::new(1);

fn revision() -> u64 {
    NEXT_REVISION.fetch_add(1, Ordering::Relaxed)
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct WebviewAllocation {
    pub css: (u32, u32),
    pub physical: PhysicalSize<u32>,
    pub origin: (i32, i32),
    pub root: (u32, u32),
    pub scale: f64,
    pub state: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum LayoutMode {
    Authored,
    Reflowed,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct LayoutKey {
    surface_incarnation: String,
    document_epoch: String,
    skin_content_key: String,
    geometry_revision: String,
    scale: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LayoutSnapshot {
    key: LayoutKey,
    mode: LayoutMode,
    viewport: [u32; 2],
}

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Viewport {
    width: f64,
    height: f64,
    device_pixel_ratio: f64,
}

impl Viewport {
    fn matches(self, allocation: WebviewAllocation) -> bool {
        (self.width - f64::from(allocation.css.0)).abs() <= 0.5
            && (self.height - f64::from(allocation.css.1)).abs() <= 0.5
            && (self.device_pixel_ratio - allocation.scale).abs() <= 0.001
    }
}

#[derive(Debug, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase", deny_unknown_fields)]
pub enum LayoutRequest {
    Query,
    Observe { key: LayoutKey, viewport: Viewport },
    Acknowledge { key: LayoutKey, viewport: Viewport },
}

/// Scoped to one window label incarnation. A region exists only for the
/// latest allocation/document/skin and is usable only after DOM commit.
pub(super) struct Presentation {
    surface: u64,
    document: u64,
    allocation: Option<WebviewAllocation>,
    selected: u64,
    observed_match: Option<bool>,
    snapshot: Option<LayoutSnapshot>,
    region: Option<Silhouette>,
    /// The window geometry's margins in the root (left, right, top, bottom, logical px): the
    /// canvas around the skin's body (ADR 0024), for the current snapshot only.
    margins: Option<[i32; 4]>,
}

impl Default for Presentation {
    fn default() -> Self {
        Self {
            surface: revision(),
            document: revision(),
            allocation: None,
            selected: 0,
            observed_match: None,
            snapshot: None,
            region: None,
            margins: None,
        }
    }
}

impl Presentation {
    pub fn new_document(&mut self) {
        self.document = revision();
        self.invalidate();
    }

    pub fn allocation(&mut self, allocation: Option<WebviewAllocation>) -> bool {
        if self.allocation == allocation {
            return false;
        }
        if self.allocation.is_none() || allocation.is_none() {
            self.surface = revision();
        }
        self.allocation = allocation;
        self.invalidate();
        true
    }

    fn invalidate(&mut self) {
        self.observed_match = None;
        self.snapshot = None;
        self.region = None;
        self.margins = None;
    }

    pub fn snapshot(&self) -> Option<&LayoutSnapshot> {
        self.snapshot.as_ref()
    }

    /// Invalidate the region as soon as this window receives validated content.
    /// Delivery accepts a new serial even before the first allocation.
    pub fn select(&mut self, serial: u64) -> bool {
        if serial <= self.selected {
            return false;
        }
        self.selected = serial;
        self.snapshot = None;
        self.region = None;
        self.margins = None;
        true
    }

    pub fn reconcile(
        &mut self,
        serial: u64,
        content_key: &str,
        authored: impl FnOnce(WebviewAllocation) -> Option<Silhouette>,
    ) -> bool {
        let Some(allocation) = self.allocation else {
            return false;
        };
        if self.selected != serial || self.snapshot.is_some() {
            return false;
        }
        self.region = if self.observed_match == Some(false) {
            None
        } else {
            authored(allocation)
        };
        self.snapshot = Some(LayoutSnapshot {
            key: LayoutKey {
                surface_incarnation: self.surface.to_string(),
                document_epoch: self.document.to_string(),
                skin_content_key: content_key.to_owned(),
                geometry_revision: revision().to_string(),
                scale: allocation.scale,
            },
            mode: if self.region.is_some() {
                LayoutMode::Authored
            } else {
                LayoutMode::Reflowed
            },
            viewport: [allocation.css.0, allocation.css.1],
        });
        true
    }

    /// Sets the current snapshot's window geometry from `body` (the skin's body in the
    /// webview's CSS px for the snapshot's mode), as margins in the root: zero where the skin
    /// lays no body, none (nothing to publish) without a snapshot or before GTK has settled
    /// the webview over the whole root (see [`margins`]).
    pub fn frame(&mut self, body: impl FnOnce(WebviewAllocation, LayoutMode) -> Option<SkinBody>) {
        self.margins = match (self.allocation, &self.snapshot) {
            (Some(allocation), Some(snapshot)) if settled(allocation) => Some(
                body(allocation, snapshot.mode)
                    .and_then(|b| margins(b, allocation))
                    .unwrap_or([0; 4]),
            ),
            _ => None,
        };
    }

    /// The window geometry's margins for the current snapshot (see [`Self::frame`]).
    pub fn margins(&self) -> Option<[i32; 4]> {
        self.margins
    }

    pub fn observe(&mut self, key: &LayoutKey, viewport: Viewport) -> bool {
        let Some(allocation) = self.allocation else {
            return false;
        };
        if !self.current(key) {
            return false;
        }
        let matches = viewport.matches(allocation);
        let changed = self.observed_match.unwrap_or(true) != matches;
        self.observed_match = Some(matches);
        if changed {
            self.snapshot = None;
            self.region = None;
            self.margins = None;
        }
        changed
    }

    fn current(&self, key: &LayoutKey) -> bool {
        self.snapshot
            .as_ref()
            .is_some_and(|snapshot| snapshot.key == *key)
    }

    pub fn acknowledged(
        &self,
        request: &LayoutRequest,
    ) -> Option<(&Silhouette, WebviewAllocation)> {
        let LayoutRequest::Acknowledge { key, viewport } = request else {
            return None;
        };
        let allocation = self.allocation?;
        if self.current(key) && viewport.matches(allocation) {
            return Some((self.region.as_ref()?, allocation));
        }
        None
    }
}

/// A body rectangle `(x, y, width, height)` in the webview's CSS px.
pub(super) type SkinBody = (u32, u32, u32, u32);

/// Whether GTK has laid the webview over the whole root: origin 0 and the same size. Only
/// then is any room round the body the skin's own (its outsets); a root wider than its
/// webview is GTK's slack mid-resize (the X window configured, the webview not yet
/// allocated), and announcing it as frame extents fed back into the window manager's sizing:
/// the requested 220 px laid a 207 px canvas and a resize stepped the right extent 13, 39,
/// 65, 91, 117 (Linux skc47t, X11). The margins never read the root's slack, so publishing
/// them cannot move the allocation they come from.
pub(super) fn settled(allocation: WebviewAllocation) -> bool {
    allocation.origin == (0, 0) && allocation.root == allocation.css
}

/// `body` as margins (left, right, top, bottom) of a settled webview (see [`settled`]);
/// `None` where the body leaves the canvas.
pub(super) fn margins(body: SkinBody, allocation: WebviewAllocation) -> Option<[i32; 4]> {
    let int = |n: u32| i32::try_from(n).ok();
    let x0 = int(body.0)?;
    let y0 = int(body.1)?;
    let x1 = x0.checked_add(int(body.2)?)?;
    let y1 = y0.checked_add(int(body.3)?)?;
    let (w, h) = (int(allocation.css.0)?, int(allocation.css.1)?);
    (x0 >= 0 && y0 >= 0 && x1 <= w && y1 <= h && x0 < x1 && y0 < y1).then_some([
        x0,
        w - x1,
        y0,
        h - y1,
    ])
}

#[cfg(test)]
#[path = "presentation_tests.rs"]
mod tests;
