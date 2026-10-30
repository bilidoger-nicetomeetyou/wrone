use wrone_foundation::{Result, WroneError};

/// Linear resampling is sufficient for 16 kHz ASR input and is deterministic
/// for tests. High-quality playback resampling is the sink's responsibility.
pub fn resample_linear(input: &[f32], from_rate: u32, to_rate: u32) -> Result<Vec<f32>> {
    if from_rate == 0 || to_rate == 0 {
        return Err(WroneError::Audio("sample rate must be non-zero".into()));
    }
    if input.is_empty() || from_rate == to_rate {
        return Ok(input.to_vec());
    }
    let output_len = (input.len() as u64 * u64::from(to_rate) / u64::from(from_rate)) as usize;
    let mut output = Vec::with_capacity(output_len);
    for index in 0..output_len {
        let source_pos = index as f64 * f64::from(from_rate) / f64::from(to_rate);
        let left = source_pos.floor() as usize;
        let right = (left + 1).min(input.len() - 1);
        let frac = (source_pos - left as f64) as f32;
        output.push(input[left] * (1.0 - frac) + input[right] * frac);
    }
    Ok(output)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn same_rate_is_identity() {
        let input = vec![0.1, -0.2, 0.3];
        assert_eq!(resample_linear(&input, 16_000, 16_000).unwrap(), input);
    }

    #[test]
    fn downsamples_length() {
        let input = vec![0.0; 48_000];
        let output = resample_linear(&input, 48_000, 16_000).unwrap();
        assert_eq!(output.len(), 16_000);
    }

    #[test]
    fn preserves_dc_approximately() {
        let input = vec![0.5; 1_000];
        let output = resample_linear(&input, 48_000, 16_000).unwrap();
        assert!(output.iter().all(|sample| (*sample - 0.5).abs() < 1e-4));
    }

    #[test]
    fn rejects_zero_rate() {
        assert!(resample_linear(&[0.0], 0, 16_000).is_err());
    }
}
