//! Scope: Static decode tests of a Prestera switch's L3 hardware offloading
//! (`/interface/ethernet/switch` by name, its `port` and `l3hw-settings`); nothing else.
//!
//! The rows as lab-np2 (CRS318-16P-2S+, Marvell-98DX226S, RouterOS 7.24.6) reports them over the
//! API, without the counters of `print stats`.

use crate::model::{
    InterfaceEthernetListedSwitch, InterfaceEthernetListedSwitchBuilder,
    InterfaceEthernetListedSwitchPort, InterfaceEthernetListedSwitchPortBuilder,
    InterfaceEthernetSwitchL3HwSettings, InterfaceEthernetSwitchL3HwSettingsBuilder,
};
use crate::resource::{DeserializeRosBuilder, DeserializeRosResource};

fn build<B, R>(fields: &[(&[u8], &[u8])]) -> R
where
    B: DeserializeRosBuilder<R> + Default,
    B::Context: Default,
    R: DeserializeRosResource,
{
    let mut builder = B::init(&B::Context::default());
    for (key, value) in fields {
        let result = builder.append_field(key, Some(value));
        assert!(
            matches!(result, crate::resource::AppendFieldResult::Appended),
            "field {} = {} was not accepted: {:?}",
            String::from_utf8_lossy(key),
            String::from_utf8_lossy(value),
            result
        );
    }
    builder.build().expect("all required fields were supplied")
}

#[test]
fn decodes_a_prestera_switch() {
    let switch: InterfaceEthernetListedSwitch =
        build::<InterfaceEthernetListedSwitchBuilder, _>(&[
            (b".id", b"*0"),
            (b"invalid", b"false"),
            (b"l3-hw-offloading", b"false"),
            (b"mirror-target", b"none"),
            (b"name", b"switch1"),
            (b"qos-hw-offloading", b"false"),
            (b"rspan", b"false"),
            (b"rspan-egress-vlan-id", b"1"),
            (b"rspan-ingress-vlan-id", b"1"),
            (b"type", b"Marvell-98DX226S"),
        ]);
    assert_eq!(switch.status.name, b"switch1".as_slice().into());
    assert_eq!(switch.cfg.l_3_hw_offloading, Some(false));
}

#[test]
fn decodes_a_prestera_switch_port() {
    let port: InterfaceEthernetListedSwitchPort =
        build::<InterfaceEthernetListedSwitchPortBuilder, _>(&[
            (b".id", b"*9"),
            (b"invalid", b"false"),
            (b"l3-hw-offloading", b"true"),
            (b"limit-broadcasts", b"true"),
            (b"limit-unknown-multicasts", b"false"),
            (b"limit-unknown-unicasts", b"false"),
            (b"mirror-egress", b"false"),
            (b"mirror-ingress", b"false"),
            (b"name", b"e08-lab-crs226"),
            (b"running", b"true"),
            (b"storm-rate", b"10000"),
            (b"switch", b"switch1"),
        ]);
    assert_eq!(port.status.name, b"e08-lab-crs226".as_slice().into());
    assert_eq!(port.cfg.l_3_hw_offloading, Some(true));
}

/// The port towards the CPU reports no `l3-hw-offloading`.
#[test]
fn decodes_the_port_towards_the_cpu() {
    let port: InterfaceEthernetListedSwitchPort =
        build::<InterfaceEthernetListedSwitchPortBuilder, _>(&[
            (b".id", b"*1000000"),
            (b"invalid", b"false"),
            (b"limit-broadcasts", b"true"),
            (b"limit-unknown-multicasts", b"false"),
            (b"limit-unknown-unicasts", b"false"),
            (b"mirror-egress", b"false"),
            (b"mirror-ingress", b"false"),
            (b"name", b"switch1-cpu"),
            (b"running", b"true"),
            (b"storm-rate", b"10000"),
            (b"switch", b"switch1"),
        ]);
    assert_eq!(port.cfg.l_3_hw_offloading, None);
}

#[test]
fn decodes_the_l3hw_settings() {
    let settings: InterfaceEthernetSwitchL3HwSettings =
        build::<InterfaceEthernetSwitchL3HwSettingsBuilder, _>(&[
            (b"autorestart", b"false"),
            (b"hw-supports-fasttrack", b"false"),
            (b"icmp-reply-on-error", b"true"),
            (b"ipv6-hw", b"false"),
        ]);
    assert!(!settings.cfg.ipv_6_hw);
}

/// 1og-tv (hEX, RB750Gr2, RouterOS 7.24.8): the switch of a QCA-8337 has no L3 hardware
/// offloading to report.
#[test]
fn decodes_a_switch_without_l3_hw_offloading() {
    let switch: InterfaceEthernetListedSwitch =
        build::<InterfaceEthernetListedSwitchBuilder, _>(&[
            (b".id", b"*0"),
            (b"name", b"switch1"),
            (b"type", b"QCA-8337"),
        ]);
    assert_eq!(switch.status.name, b"switch1".as_slice().into());
    assert_eq!(switch.cfg.l_3_hw_offloading, None);
}

/// lab-crs226 (CRS226-24G-2S+, RouterOS 6.47.10): the row of its switch has a name and a type,
/// neither `.id` nor `l3-hw-offloading`.
#[test]
fn decodes_a_crs1xx_switch_without_an_id() {
    let switch: InterfaceEthernetListedSwitch =
        build::<InterfaceEthernetListedSwitchBuilder, _>(&[
            (b"name", b"switch1"),
            (b"type", b"QCA-8519"),
        ]);
    assert_eq!(switch.status.name, b"switch1".as_slice().into());
    assert_eq!(switch.status.id, None);
    assert_eq!(switch.cfg.l_3_hw_offloading, None);
}
