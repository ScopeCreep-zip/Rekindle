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

#[cfg(test)]
#[path = "presentation_tests.rs"]
mod tests;
