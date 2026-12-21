//! The motion sensors, on only while the button test shows.

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

use ctru_sys::{
    HIDUSER_DisableAccelerometer, HIDUSER_DisableGyroscope, HIDUSER_EnableAccelerometer, HIDUSER_EnableGyroscope,
    HIDUSER_GetGyroscopeRawToDpsCoefficient, accelVector, angularRate, hidAccelRead, hidGyroRead,
};

use crate::platform::{Gyro, MotionReading, Raw};

/// Whether the sensors were last asked on.
static IS_ASKED: AtomicBool = AtomicBool::new(false);
/// Whether each sensor is on, as the console last answered.
static IS_ACCEL_ON: AtomicBool = AtomicBool::new(false);
static IS_GYRO_ON: AtomicBool = AtomicBool::new(false);
/// Units per degree per second; zero if unknown.
static GYRO_UNIT_BITS: AtomicU32 = AtomicU32::new(0);

/// Switches both sensors; a state asked again asks nothing.
pub fn set(is_on: bool) {
    if IS_ASKED.swap(is_on, Ordering::Relaxed) != is_on {
        if is_on { switch_on() } else { switch_off() }
    }
}

fn switch_on() {
    // SAFETY: takes nothing.
    IS_ACCEL_ON.store(unsafe { HIDUSER_EnableAccelerometer() } >= 0, Ordering::Relaxed);
    // SAFETY: takes nothing.
    let is_gyro_on = unsafe { HIDUSER_EnableGyroscope() } >= 0;
    let mut units = 0f32;
    // SAFETY: the pointer is to a live local.
    let has_units = is_gyro_on && unsafe { HIDUSER_GetGyroscopeRawToDpsCoefficient(&raw mut units) } >= 0;
    // Without the console's own figure no degrees are shown.
    let known = if has_units && units.is_finite() && units > 0.0 { units } else { 0.0 };
    GYRO_UNIT_BITS.store(known.to_bits(), Ordering::Relaxed);
    IS_GYRO_ON.store(is_gyro_on, Ordering::Relaxed);
}

/// A sensor that stays on is asked again.
fn switch_off() {
    // SAFETY: takes nothing.
    let is_accel_on = IS_ACCEL_ON.load(Ordering::Relaxed) && unsafe { HIDUSER_DisableAccelerometer() } < 0;
    // SAFETY: takes nothing.
    let is_gyro_on = IS_GYRO_ON.load(Ordering::Relaxed) && unsafe { HIDUSER_DisableGyroscope() } < 0;
    IS_ACCEL_ON.store(is_accel_on, Ordering::Relaxed);
    IS_GYRO_ON.store(is_gyro_on, Ordering::Relaxed);
    IS_ASKED.store(is_accel_on || is_gyro_on, Ordering::Relaxed);
}

/// The last scan's words; none from a refused sensor.
pub fn read() -> MotionReading {
    let accel = IS_ACCEL_ON.load(Ordering::Relaxed).then(|| {
        let mut vector = accelVector::default();
        // SAFETY: the pointer is to a live local.
        unsafe { hidAccelRead(&raw mut vector) };
        Raw { x: vector.x, y: vector.y, z: vector.z }
    });
    let per_degree = f32::from_bits(GYRO_UNIT_BITS.load(Ordering::Relaxed));
    let gyro = (IS_GYRO_ON.load(Ordering::Relaxed) && per_degree > 0.0).then(|| {
        let mut rate = angularRate::default();
        // SAFETY: the pointer is to a live local.
        unsafe { hidGyroRead(&raw mut rate) };
        Gyro { raw: Raw { x: rate.x, y: rate.y, z: rate.z }, per_degree }
    });
    MotionReading { accel, gyro }
}
