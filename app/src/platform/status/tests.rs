use std::time::{Duration, Instant};

use super::{StatusSampler, StatusSnapshot, Wants};
use crate::platform::Battery;

#[test]
fn a_sample_does_what_was_wanted_last_and_joins_wifi_once() {
    let sampler = StatusSampler::default();
    let wants = Wants { reads_power: true, stays_connected: true };
    sampler.want(Wants::default());
    sampler.want_connect();
    sampler.want(wants);
    let battery = Battery { level: Some(77), is_charging: true };
    let snapshot = StatusSnapshot {
        has_wifi: true,
        ip: "192.168.1.44".into(),
        network: Some("HomeNet".into()),
        battery,
        heat: Some(31),
        has_power: true,
    };
    assert!(sampler.take_if_newer(0).is_none());
    sampler.sample(|asked, connects, prior| {
        assert_eq!((asked, connects), (wants, true));
        assert_eq!(*prior, StatusSnapshot::default());
        assert!(sampler.take_if_newer(0).is_none(), "nothing shows before the reading ends");
        snapshot.clone()
    });
    let (stamp, shown) = sampler.take_if_newer(0).expect("snapshot published");
    assert_eq!((stamp, shown), (1, snapshot.clone()));
    assert!(sampler.take_if_newer(stamp).is_none());
    assert_eq!((sampler.ip().as_str(), sampler.battery()), ("192.168.1.44", battery));
    sampler.sample(|_, connects, prior| {
        assert!(!connects, "asked to join only once");
        prior.clone()
    });
    assert_eq!(sampler.take_if_newer(stamp), Some((2, snapshot)));
}

#[test]
fn a_lid_reading_answers_only_what_was_asked_before_it_began() {
    let (sampler, start) = (StatusSampler::default(), Instant::now());
    let at = |millis| start + Duration::from_millis(millis);
    assert!(sampler.is_lid_open());
    assert_eq!(sampler.lid_since(start), None);
    sampler.sample_lid(at(10), || {
        assert_eq!(sampler.lid_since(start), None, "nothing is known before the reading ends");
        false
    });
    assert!(!sampler.is_lid_open());
    assert_eq!([0, 10, 11].map(|asked| sampler.lid_since(at(asked))), [Some(false), Some(false), None]);
    sampler.sample_lid(at(20), || true);
    assert_eq!((sampler.is_lid_open(), sampler.lid_since(at(11))), (true, Some(true)));
}
