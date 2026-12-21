//! Perceptual volume and clickless unpause gain ramp curves.

/// Steps used to ramp hardware gain on unpause.
pub const UNPAUSE_RAMP_STEPS: usize = 4;

/// Perceptual quadratic stereo gain from a normalized level.
pub fn stereo_gain(level: f32) -> f32 {
    let clamped = level.clamp(0.0, 1.0);
    clamped * clamped
}

/// Scales a 12-channel mix linearly at `step` of `steps`.
pub fn scaled_mix(mix: [f32; 12], step: usize, steps: usize) -> [f32; 12] {
    if steps == 0 || step == 0 {
        return [0.0; 12];
    }
    if step >= steps {
        return mix;
    }
    let scale = step as f32 / steps as f32;
    mix.map(|gain| gain * scale)
}

#[cfg(test)]
mod tests {
    use super::{UNPAUSE_RAMP_STEPS, scaled_mix, stereo_gain};

    #[test]
    fn stereo_gain_uses_clamped_quadratic_curve() {
        assert_eq!(stereo_gain(-0.5), 0.0);
        assert_eq!(stereo_gain(0.0), 0.0);
        assert_eq!(stereo_gain(0.5), 0.25);
        assert_eq!(stereo_gain(1.0), 1.0);
        assert_eq!(stereo_gain(2.0), 1.0);
    }

    #[test]
    fn scaled_mix_ramps_monotonically_from_zero_to_exact_target() {
        let mut target = [0.0; 12];
        target[0] = 0.64;
        target[1] = 0.64;
        assert_eq!(scaled_mix(target, 0, UNPAUSE_RAMP_STEPS), [0.0; 12]);
        assert_eq!(scaled_mix(target, 1, 0), [0.0; 12]);

        let expected = [0.16, 0.32, 0.48, 0.64];
        let mut prev = 0.0;
        for (idx, want) in expected.into_iter().enumerate() {
            let step = scaled_mix(target, idx + 1, UNPAUSE_RAMP_STEPS);
            assert!((step[0] - want).abs() < 1e-6, "step {}: {}", idx + 1, step[0]);
            assert!((step[1] - want).abs() < 1e-6, "step {}: {}", idx + 1, step[1]);
            assert!(step[2..].iter().all(|&gain| gain == 0.0));
            assert!(step[0] > prev);
            prev = step[0];
        }
        assert_eq!(scaled_mix(target, UNPAUSE_RAMP_STEPS, UNPAUSE_RAMP_STEPS), target);
        assert_eq!(scaled_mix(target, UNPAUSE_RAMP_STEPS + 3, UNPAUSE_RAMP_STEPS), target);
        assert_eq!(scaled_mix([0.0; 12], 2, UNPAUSE_RAMP_STEPS), [0.0; 12]);
    }
}
