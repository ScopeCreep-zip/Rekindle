//! Turning measurements into a verdict — the ITU-T G.107 E-model, and
//! the link state a call actually acts on.
//!
//! [`ReceptionMetrics`](crate::ReceptionMetrics) says what happened.
//! This says what it *means*: one score a user can read, and one state
//! the session can branch on.

use serde::{Deserialize, Serialize};

use crate::{ReceptionMetrics, RouteEstimate};

/// ITU-T G.107 default R for a clean narrowband link, before any
/// impairment is subtracted. 93.2 is the standard's own starting point.
const R0_CLEAN: f64 = 93.2;

/// G.107 Table 1, Default delay-sensitivity class (mT). The class uses sT = 1.
const MIN_PERCEIVABLE_DELAY_MS: f64 = 100.0;

/// Opus packet-loss robustness factor (`Bpl` in G.113's Ie-eff term).
///
/// G.113 tabulates this per codec; Opus is not in the original table,
/// so this uses the value commonly fitted for it — appreciably more
/// loss-tolerant than G.711 (`Bpl` ≈ 4.3) because of in-band FEC and
/// PLC. Higher means loss hurts less.
const OPUS_BPL: f64 = 18.0;

/// Opus equipment impairment at zero loss (`Ie`). Near-transparent for
/// speech at our bitrates.
const OPUS_IE: f64 = 5.0;

/// How a link is behaving, and what the session should do about it.
///
/// A state machine rather than a threshold because the useful question
/// is not "is loss above 5 %" but "has this link stopped working, and
/// has it come back" — and answering that needs memory and hysteresis.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum LinkState {
    /// Usable. Nothing to say to the user.
    Good,
    /// Degraded but carrying media — worth showing, not worth acting on.
    Fair,
    /// Bad enough that the user should be told, and the sender should
    /// back off.
    Poor,
    /// Nothing is arriving. The session is held open and probing.
    ///
    /// Deliberately not "ended": a call that drops for four seconds in
    /// a lift should resume, not require redialling.
    Lost,
    /// Media has started arriving again after [`Self::Lost`].
    ///
    /// The distinct state exists so recovery can be *acted on* — a
    /// video sender must send a keyframe here, because the peer's
    /// decoder has a hole in its reference chain and will otherwise
    /// show garbage until the next scheduled keyframe.
    Recovering,
}

impl LinkState {
    /// Whether media is flowing at all.
    #[must_use]
    pub fn is_connected(self) -> bool {
        !matches!(self, Self::Lost)
    }

    /// Whether a video sender should force a keyframe now.
    #[must_use]
    pub fn needs_keyframe(self) -> bool {
        matches!(self, Self::Recovering)
    }
}

/// ITU-T G.109 Table 1, using the unrounded G.107 R factor.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum QualityCategory {
    VerySatisfied,
    Satisfied,
    SomeDissatisfied,
    ManyDissatisfied,
    NearlyAllDissatisfied,
    NotRecommended,
}

impl QualityCategory {
    fn from_r(r: f64) -> Self {
        if r >= 90.0 {
            Self::VerySatisfied
        } else if r >= 80.0 {
            Self::Satisfied
        } else if r >= 70.0 {
            Self::SomeDissatisfied
        } else if r >= 60.0 {
            Self::ManyDissatisfied
        } else if r >= 50.0 {
            Self::NearlyAllDissatisfied
        } else {
            Self::NotRecommended
        }
    }

    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::VerySatisfied => "Very satisfied",
            Self::Satisfied => "Satisfied",
            Self::SomeDissatisfied => "Some users dissatisfied",
            Self::ManyDissatisfied => "Many users dissatisfied",
            Self::NearlyAllDissatisfied => "Nearly all users dissatisfied",
            Self::NotRecommended => "Not recommended",
        }
    }

    /// D27 explains the latency cost of anonymity in the lower G.109 bands.
    #[must_use]
    pub fn explain_anonymity_delay(self) -> bool {
        matches!(
            self,
            Self::ManyDissatisfied | Self::NearlyAllDissatisfied | Self::NotRecommended
        )
    }
}

/// Quality of conversation, including mouth-to-ear delay.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConversationQuality {
    pub r_factor: u8,
    pub mos_cq: f32,
    pub category: QualityCategory,
}

/// A quality verdict for one stream.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QualityScore {
    /// Listening-quality MOS, 1.0–4.5, computed without delay.
    pub mos_lq: f32,
    /// Conversational quality requires a mouth-to-ear estimate.
    pub conversation: Option<ConversationQuality>,
    pub state: LinkState,
}

/// Compute an R factor from measurements.
///
/// Follows the G.107 shape — `R = R0 - Is - Id - Ie_eff + A` — with the
/// terms we can actually observe. `Is` (signal impairment) and `A`
/// (advantage factor) are dropped: the first needs analogue levels we
/// do not measure, and the second is a policy fudge for tolerating
/// worse quality on mobile, which would only flatter us here.
///
/// **Burst loss is weighted more heavily than uniform loss**, which is
/// the whole reason the burst/gap split is measured — G.113's Ie-eff
/// underestimates damage when loss is clustered.
#[must_use]
pub fn r_factor(metrics: &ReceptionMetrics, mouth_to_ear_ms: u32) -> f64 {
    let loss = q8_to_fraction(metrics.loss_rate_q8);
    let discard = q8_to_fraction(metrics.discard_rate_q8);
    // A discarded packet is as absent as a lost one to the decoder.
    let total_loss_pct = (loss + discard) * 100.0;

    // Clustered loss does more damage than the same amount spread out:
    // PLC interpolates a single missing frame convincingly and cannot
    // paper over a run of them. Scale effective loss by how dense the
    // bursts are, up to 1.5x.
    let burst_weight = 1.0 + 0.5 * q8_to_fraction(metrics.burst_density_q8);
    let effective_loss = total_loss_pct * burst_weight;

    // G.113 Ie-eff: Ie + (95 - Ie) * Ppl / (Ppl/BurstR + Bpl)
    let ie_eff = OPUS_IE + (95.0 - OPUS_IE) * effective_loss / (effective_loss + OPUS_BPL);

    let id = absolute_delay_impairment(mouth_to_ear_ms);

    // Jitter that survives the buffer is heard as choppiness, and G.107
    // has no term for it — the buffer is supposed to absorb it. What
    // leaks through shows up as discards, already counted above; this
    // small extra penalty accounts for the buffer growing to cope,
    // which costs delay the caller may not have told us about.
    let jitter_penalty = f64::from(metrics.jitter_ms).min(100.0) * 0.05;

    (R0_CLEAN - id - ie_eff - jitter_penalty).clamp(0.0, 100.0)
}

/// G.107 (06/2015) equations 7-27 and 7-28, Default delay sensitivity,
/// with echo impairments omitted.
fn absolute_delay_impairment(mouth_to_ear_ms: u32) -> f64 {
    let delay = f64::from(mouth_to_ear_ms);
    if delay <= MIN_PERCEIVABLE_DELAY_MS {
        return 0.0;
    }
    let x = (delay / MIN_PERCEIVABLE_DELAY_MS).log2();
    let curve = |value: f64| (1.0 + value.powi(6)).powf(1.0 / 6.0);
    25.0 * (curve(x) - 3.0 * curve(x / 3.0) + 2.0)
}

/// G.107 Annex B: R → MOS.
#[must_use]
pub fn mos_from_r(r: f64) -> f64 {
    if r <= 0.0 {
        return 1.0;
    }
    if r >= 100.0 {
        return 4.5;
    }
    let mos = 1.0 + 0.035 * r + r * (r - 60.0) * (100.0 - r) * 7.0e-6;
    mos.clamp(1.0, 4.5)
}

fn q8_to_fraction(q8: u8) -> f64 {
    f64::from(q8) / 255.0
}

/// Tracks [`LinkState`] across successive reports, with the hysteresis
/// that stops a call flapping between "poor" and "good" on one bad
/// window.
#[derive(Debug, Clone)]
pub struct LinkTracker {
    state: LinkState,
    /// Consecutive reports with no packets — the loss threshold.
    silent_reports: u32,
    /// Reports remaining before `Recovering` settles to a live state.
    recovery_hold: u32,
    silence_limit: u32,
    recovery_reports: u32,
}

impl Default for LinkTracker {
    fn default() -> Self {
        Self::new(3, 2)
    }
}

impl LinkTracker {
    /// `silence_limit` — consecutive empty reports before declaring the
    /// link lost. `recovery_reports` — reports of returning media
    /// before leaving `Recovering`.
    #[must_use]
    pub fn new(silence_limit: u32, recovery_reports: u32) -> Self {
        Self {
            state: LinkState::Good,
            silent_reports: 0,
            recovery_hold: 0,
            silence_limit: silence_limit.max(1),
            recovery_reports: recovery_reports.max(1),
        }
    }

    #[must_use]
    pub fn state(&self) -> LinkState {
        self.state
    }

    /// Fold in one report window and return the new state.
    ///
    /// `packets_this_window` is what arrived since the last call — the
    /// silence signal. Rates alone cannot detect a dead link: a stream
    /// delivering nothing has no packets to compute a loss rate from,
    /// and would otherwise read as a clean 0 %.
    pub fn observe(&mut self, packets_this_window: u64, r: f64) -> LinkState {
        self.observe_window(packets_this_window, Some(r))
    }

    fn observe_window(&mut self, packets_this_window: u64, r: Option<f64>) -> LinkState {
        if packets_this_window == 0 {
            self.silent_reports += 1;
            self.recovery_hold = 0;
            if self.silent_reports >= self.silence_limit {
                self.state = LinkState::Lost;
            }
            return self.state;
        }

        // Media is arriving.
        let was_lost = matches!(self.state, LinkState::Lost);
        self.silent_reports = 0;

        if was_lost {
            self.state = LinkState::Recovering;
            self.recovery_hold = self.recovery_reports;
            return self.state;
        }

        if self.recovery_hold > 0 {
            self.recovery_hold -= 1;
            if self.recovery_hold > 0 {
                return self.state;
            }
        }

        let Some(r) = r else {
            return self.state;
        };
        // Operational link state uses broader bands than the G.109 display.
        self.state = if r >= 80.0 {
            LinkState::Good
        } else if r >= 60.0 {
            LinkState::Fair
        } else {
            LinkState::Poor
        };
        self.state
    }
}

/// Score a stream and advance its link state in one step.
/// MOS is reported as `f32`: it is a 1.0–4.5 opinion score shown to a
/// human, where `f64` precision is meaningless, and `f32` keeps the
/// event payload small on the wire.
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "r is clamped to 0..=100; MOS is a display value in 1.0..=4.5"
)]
#[must_use]
pub fn score(
    metrics: &ReceptionMetrics,
    route: Option<RouteEstimate>,
    packets_this_window: u64,
    tracker: &mut LinkTracker,
) -> QualityScore {
    let r = route.map(|estimate| r_factor(metrics, estimate.mouth_to_ear));
    let state = tracker.observe_window(packets_this_window, r);
    QualityScore {
        mos_lq: mos_from_r(r_factor(metrics, 0)) as f32,
        conversation: r.map(|r| ConversationQuality {
            r_factor: r.round() as u8,
            mos_cq: mos_from_r(r) as f32,
            category: QualityCategory::from_r(r),
        }),
        state,
    }
}

#[cfg(test)]
#[path = "quality_tests.rs"]
mod tests;
