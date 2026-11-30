//! Live data of a session: the toolbar's stats chip, the security card, the transfer panel's
//! bookkeeping, and what is published for the manager's Sessions screen.

use std::{
    sync::{
        atomic::{AtomicU32, Ordering},
        Arc,
    },
    time::Instant,
};

use ironrdp_client::rdp::Traffic;

use crate::{ipc::Spec, tls::Policy, ui::Stats};

use super::session::Frame;

pub(super) struct Live {
    traffic: Option<Arc<Traffic>>,
    rtt: Option<Arc<AtomicU32>>,
    /// Pictures drawn since the last sample.
    pub(super) frames: u32,
    /// Byte counters (received, sent) at the last sample.
    last: (u64, u64),
    pub(super) sample_at: Instant,
    pub(super) stats: Option<Stats>,
    pub(super) host: String,
    pub(super) secure: bool,
    zero_trust: bool,
    /// Card text, e.g. "Encrypted · TLS · NLA".
    pub(super) security_line: String,
    /// Menu text, e.g. "TLS · NLA".
    pub(super) security_short: String,
    pub(super) quality: String,
    /// Show the security card until then.
    pub(super) card_until: Option<Instant>,
    /// Newest transfer already seen (a newer running one opens the panel).
    pub(super) seen_transfer: u64,
    /// Transfers running at the last tick (for the "finished" message).
    pub(super) was_running: Vec<u64>,
    /// Preview sequence number published for the manager's Sessions screen.
    seq: u64,
}

impl Default for Live {
    fn default() -> Self {
        Self {
            traffic: None,
            rtt: None,
            frames: 0,
            last: (0, 0),
            sample_at: Instant::now(),
            stats: None,
            host: String::new(),
            secure: false,
            zero_trust: false,
            security_line: String::new(),
            security_short: String::new(),
            quality: String::new(),
            card_until: None,
            seen_transfer: 0,
            was_running: Vec::new(),
            seq: 0,
        }
    }
}

impl Live {
    pub(super) fn new(spec: &Spec, traffic: Arc<Traffic>, rtt: Arc<AtomicU32>) -> Self {
        let secure = spec.tls != Policy::Insecure;
        // until the server has answered, show what the connection asks for
        let (security_line, security_short) =
            security_labels(secure, spec.require_nla || spec.zero_trust, spec.zero_trust);
        Self {
            traffic: Some(traffic),
            rtt: Some(rtt),
            host: spec.host.clone(),
            secure,
            zero_trust: spec.zero_trust,
            security_line,
            security_short,
            quality: super::connection::quality_label(spec),
            ..Self::default()
        }
    }

    /// Count a new connection's traffic from zero (after a reconnect).
    pub(super) fn reset_counters(&mut self, traffic: Arc<Traffic>, rtt: Arc<AtomicU32>) {
        self.traffic = Some(traffic);
        self.rtt = Some(rtt);
        self.last = (0, 0);
    }

    /// Recompute the stats chip from the counters (called about once a second).
    pub(super) fn sample(&mut self, now: Instant) {
        let dt = now.duration_since(self.sample_at).as_secs_f64().max(0.001);
        let (rx, tx) = self.traffic.as_ref().map_or((0, 0), |t| {
            (t.rx.load(Ordering::Relaxed), t.tx.load(Ordering::Relaxed))
        });
        let rtt = self
            .rtt
            .as_ref()
            .map(|r| r.load(Ordering::Relaxed))
            .filter(|ms| *ms != u32::MAX);
        self.stats = Some(Stats {
            down_bps: rx.saturating_sub(self.last.0) as f64 / dt,
            up_bps: tx.saturating_sub(self.last.1) as f64 / dt,
            fps: (f64::from(self.frames) / dt).round() as u32,
            rtt_ms: rtt,
        });
        self.last = (rx, tx);
        self.frames = 0;
        self.sample_at = now;
    }

    /// Write the stats and a preview of `frame` for the manager (see `nexdesk_core::live`).
    /// `sample` recomputes the stats first (the visible session is sampled by its own timer).
    pub(super) fn publish(
        &mut self,
        profile: &str,
        frame: Option<&Frame>,
        sample: bool,
        now: Instant,
    ) {
        if profile.is_empty() {
            return;
        }
        if sample {
            self.sample(now);
        }
        let st = self.stats.unwrap_or_default();
        let thumb = frame.and_then(|f| nexdesk_core::live::thumbnail(&f.buf, f.w, f.h));
        self.seq += u64::from(thumb.is_some());
        let (thumb_w, thumb_h) = thumb.as_ref().map_or((0, 0), |t| (t.1, t.2));
        nexdesk_core::live::publish(
            profile,
            &nexdesk_core::live::LiveStats {
                fps: st.fps,
                rtt_ms: st.rtt_ms,
                down_bps: st.down_bps,
                up_bps: st.up_bps,
                secure: self.secure,
                security: self.security_line.clone(),
                seq: self.seq,
                thumb_w,
                thumb_h,
            },
            thumb.as_ref().map(|t| t.0.as_slice()),
        );
    }
}

impl Live {
    /// The server chose (`nla`) or did not choose Network Level Authentication.
    pub(super) fn set_nla(&mut self, nla: bool) {
        (self.security_line, self.security_short) =
            security_labels(self.secure, nla, self.zero_trust);
    }
}

/// The security card line and the short menu label for a connection.
fn security_labels(secure: bool, nla: bool, zero_trust: bool) -> (String, String) {
    let (line, short) = if !secure {
        ("Encrypted (TLS) · certificate NOT verified", "Unverified")
    } else if nla {
        ("Encrypted · TLS · NLA", "TLS · NLA")
    } else {
        ("Encrypted · TLS · certificate verified", "TLS")
    };
    let line = if zero_trust {
        format!("{line} · zero trust")
    } else {
        line.to_string()
    };
    (line, short.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn security_labels_say_what_is_verified() {
        assert_eq!(
            security_labels(false, false, false),
            (
                "Encrypted (TLS) · certificate NOT verified".to_string(),
                "Unverified".to_string()
            )
        );
        assert_eq!(security_labels(true, true, false).1, "TLS · NLA");
        assert_eq!(
            security_labels(true, false, false).0,
            "Encrypted · TLS · certificate verified"
        );
        assert_eq!(
            security_labels(true, true, true).0,
            "Encrypted · TLS · NLA · zero trust"
        );
    }

    #[test]
    fn stats_without_counters_are_zero() {
        let mut live = Live {
            frames: 5,
            ..Live::default()
        };
        live.sample(Instant::now());
        let st = live.stats.unwrap_or_default();
        assert_eq!((st.down_bps, st.up_bps, st.rtt_ms), (0.0, 0.0, None));
        assert_eq!(live.frames, 0);
    }
}
