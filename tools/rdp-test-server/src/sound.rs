//! Sound of the test server: offers 16-bit stereo PCM at 44.1 kHz and, on F6, plays a one
//! second 440 Hz beep in 20 ms pieces, printing `sound format accepted` / `beep sent N`.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use ironrdp_rdpsnd::pdu::{AudioFormat, WaveFormat};
use ironrdp_rdpsnd::server::{NegotiatedFormat, RdpsndError};
use ironrdp_server::{RdpsndServerHandler, RdpsndServerMessage, ServerEvent, ServerEventSender, SoundServerFactory};
use tokio::sync::mpsc::UnboundedSender;

use crate::clip::{send, Events};

const RATE: u32 = 44_100;
const CHANNELS: u16 = 2;
const BITS: u16 = 16;

fn pcm() -> AudioFormat {
    AudioFormat {
        format: WaveFormat::PCM,
        n_channels: CHANNELS,
        n_samples_per_sec: RATE,
        n_avg_bytes_per_sec: RATE * u32::from(CHANNELS) * u32::from(BITS / 8),
        n_block_align: CHANNELS * (BITS / 8),
        bits_per_sample: BITS,
        data: None,
    }
}

/// Set once the client accepted the format: beeps are only sent then.
pub type Ready = Arc<Mutex<bool>>;

pub struct Factory {
    pub ready: Ready,
}

impl ServerEventSender for Factory {
    fn set_sender(&mut self, _sender: UnboundedSender<ServerEvent>) {
        // the shared `Events` already holds the server's sender
    }
}

impl SoundServerFactory for Factory {
    fn build_backend(&self) -> Box<dyn RdpsndServerHandler> {
        Box::new(Handler {
            formats: vec![pcm()],
            ready: self.ready.clone(),
        })
    }
}

#[derive(Debug)]
struct Handler {
    formats: Vec<AudioFormat>,
    ready: Ready,
}

impl RdpsndServerHandler for Handler {
    fn get_formats(&self) -> &[AudioFormat] {
        &self.formats
    }

    fn choose_format<'a>(&mut self, common: &'a [NegotiatedFormat]) -> Option<&'a NegotiatedFormat> {
        common.first()
    }

    fn start(&mut self, _format: &NegotiatedFormat) -> Result<(), Box<dyn RdpsndError>> {
        println!("sound format accepted");
        *self.ready.lock().unwrap_or_else(|p| p.into_inner()) = true;
        Ok(())
    }

    fn stop(&mut self) {
        println!("sound stopped");
        *self.ready.lock().unwrap_or_else(|p| p.into_inner()) = false;
    }
}

/// One second of a 440 Hz tone, sent as 50 pieces of 20 ms.
pub fn beep(events: &Events, ready: &Ready) {
    if !*ready.lock().unwrap_or_else(|p| p.into_inner()) {
        println!("beep: sound not negotiated");
        return;
    }
    let events = events.clone();
    std::thread::spawn(move || {
        let per_piece = (RATE / 50) as usize;
        for piece in 0..50u32 {
            let mut data = Vec::with_capacity(per_piece * 4);
            for i in 0..per_piece {
                let t = (piece as usize * per_piece + i) as f32 / RATE as f32;
                let v = ((t * 440.0 * std::f32::consts::TAU).sin() * 8000.0) as i16;
                for _ in 0..CHANNELS {
                    data.extend_from_slice(&v.to_le_bytes());
                }
            }
            send(&events, ServerEvent::Rdpsnd(RdpsndServerMessage::Wave(data, piece * 20)));
            std::thread::sleep(Duration::from_millis(20));
        }
        println!("beep sent 50");
    });
}
