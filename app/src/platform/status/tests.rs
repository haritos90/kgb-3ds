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
fn a_synchronous_lid_read_outranks_one_begun_before_it() {
    let sampler = StatusSampler::default();
    assert!(sampler.is_lid_open());
    sampler.sample_lid(|| false);
    assert!(!sampler.is_lid_open());
    // The slow read began first and is out of date.
    sampler.sample_lid(|| {
        assert_eq!(sampler.refresh_lid_now(|| Some(false)), Some(false));
        true
    });
    assert!(!sampler.is_lid_open());
    // A failed call leaves what was read.
    assert_eq!(sampler.refresh_lid_now(|| None), None);
    assert!(!sampler.is_lid_open());
    sampler.sample_lid(|| true);
    assert!(sampler.is_lid_open());
}
