//! Measure how long `PwPlaySink::stop` takes to terminate `pw-play`.
//!
//! Used by `framework/evidence/W-012/verify.sh` to prove the <200 ms stop
//! budget without making noise: the buffer is a 5 s, amplitude-0.0001 sine
//! wave. Run with:
//!
//! ```text
//! cargo run -p wrone-audio --example playback_stop
//! ```

use std::time::{Duration, Instant};

use wrone_audio::PwPlaySink;
use wrone_foundation::contracts::{AudioBuffer, AudioSink};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let sample_rate = 24_000_u32;
    let samples = (0..sample_rate as usize * 5)
        .map(|index| {
            let phase = index as f32 * 440.0 * std::f32::consts::TAU / sample_rate as f32;
            phase.sin() * 0.0001
        })
        .collect();

    let sink = PwPlaySink::new();
    let _handle = sink.play(&AudioBuffer {
        sample_rate,
        samples,
    })?;
    std::thread::sleep(Duration::from_millis(100));

    let started = Instant::now();
    sink.stop()?;
    let elapsed = started.elapsed();
    println!("playback_stop_ms: {}", elapsed.as_millis());
    if elapsed > Duration::from_millis(200) {
        return Err(format!("stop took {} ms (>200 ms)", elapsed.as_millis()).into());
    }
    Ok(())
}
