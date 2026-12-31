//! Static decode tests for `/routing/ospf/interface-template` and `/routing/ospf/area`
//! (`ros_model/routing/Ospf.txt`).

use crate::model::{
    OspfInterfaceType, RoutingOspfAreaByName, RoutingOspfAreaByNameBuilder, RoutingOspfAreaState,
    RoutingOspfAreaStateBuilder, RoutingOspfInstanceByName, RoutingOspfInstanceByNameBuilder,
    RoutingOspfInterfaceTemplateById, RoutingOspfInterfaceTemplateByIdBuilder,
    RoutingOspfInterfaceTemplateState, RoutingOspfInterfaceTemplateStateBuilder,
};
use crate::resource::{AppendFieldResult, CfgResource, DeserializeRosBuilder};
use std::time::Duration;

/// An inactive template left from an older configuration (berghof-haus-stall, RouterOS 7.23.8,
/// `interfaces=*4` names an interface that is gone): the API reports only these fields, none of
/// cost, the intervals, `instance-id`, `type` or `disabled`. RouterOS's own values stand in for them
/// (`default=`, as a CHR 7.24.5 reports for a template added without them), so the entry
/// decodes as what the diff reads (`ById`, without the read-only `.about`) and can be taken
/// away instead of failing the whole table.
#[test]
fn decodes_an_inactive_template_reporting_few_fields() {
    let mut builder = RoutingOspfInterfaceTemplateByIdBuilder::init(&Default::default());
    for (key, value) in [
        (&b".id"[..], &b"*0"[..]),
        (b"area", b"backbone-v2"),
        (b"interfaces", b"*4"),
        (b"networks", b"172.16.2.5"),
        (b"priority", b"1"),
        // and the read-only `inactive=true`, `.about=ospf area not active`, which a fetch
        // passes over
    ] {
        let result = builder.append_field(key, Some(value));
        assert!(
            matches!(result, AppendFieldResult::Appended),
            "{} not accepted: {result:?}",
            String::from_utf8_lossy(key)
        );
    }
    let template: RoutingOspfInterfaceTemplateById = builder
        .build()
        .expect("RouterOS's values for the missing fields");
    assert_eq!(template.data.cost, 1);
    assert_eq!(template.data.dead_interval, Duration::from_secs(40));
    assert_eq!(template.data.hello_interval, Duration::from_secs(10));
    assert_eq!(template.data.instance_id, 0);
    assert_eq!(template.data.retransmit_interval, Duration::from_secs(5));
    assert_eq!(template.data.transmit_delay, Duration::from_secs(1));
    assert_eq!(template.data._type, OspfInterfaceType::Broadcast);
    assert_eq!(template.data.priority, 1);
    assert!(!template.data.disabled);
}

/// A template that had authentication and BFD (router-berghof-burri, 7.23.8) losing them:
/// RouterOS refuses an empty `auth-id`, `auth` and `use-bfd` (CHR 7.24.5: "an integer
/// required", "ambiguous value", "must be either yes or no") and takes `!auth-id` etc.
#[test]
fn dropping_authentication_unsets_its_fields() {
    let mut builder = RoutingOspfInterfaceTemplateByIdBuilder::init(&Default::default());
    for (key, value) in [
        (&b".id"[..], &b"*1"[..]),
        (b"area", b"backbone-v2"),
        (b"interfaces", b"e01-schopf"),
        (b"auth", b"md5"),
        (b"auth-id", b"1"),
        (b"use-bfd", b"yes"),
        (b"priority", b"128"),
    ] {
        builder.append_field(key, Some(value));
    }
    let current: RoutingOspfInterfaceTemplateById = builder.build().unwrap();
    let mut target = current.data.clone();
    target.auth = None;
    target.auth_id = None;
    target.use_bfd = None;
    let fields = target
        .changed_values(&current.data)
        .map(|field| String::from_utf8_lossy(field.key).into_owned())
        .collect::<Vec<_>>();
    assert_eq!(fields, ["!auth", "!auth-id", "!use-bfd"]);
}

/// Whether a template is active, for an active one without `.about` (lab-sxt-a, 7.24.6) and an
/// inactive one with it: RouterOS reports `.about` only where it has something to say.
#[test]
fn decodes_whether_a_template_is_active() {
    for (fields, inactive) in [
        (
            &[(&b".id"[..], &b"*1"[..]), (b"inactive", b"false")][..],
            false,
        ),
        (
            &[
                (&b".id"[..], &b"*0"[..]),
                (b"inactive", b"true"),
                (b".about", b"ospf area not active"),
            ][..],
            true,
        ),
    ] {
        let mut builder = RoutingOspfInterfaceTemplateStateBuilder::init(&Default::default());
        for (key, value) in fields {
            builder.append_field(key, Some(value));
        }
        let state: RoutingOspfInterfaceTemplateState = builder.build().expect("decodes");
        assert_eq!(state.inactive, inactive);
    }
}

/// A template with `networks=""` (berghof-haus-stall, 7.24.6) matches no network, so RouterOS
/// makes no interface of it (CHR 7.24.5: the adjacency goes); without `networks` it matches
/// every one. The two decode apart, and the diff unsets the empty one.
#[test]
fn an_empty_networks_differs_from_none() {
    let decode = |networks: Option<&[u8]>| {
        let mut builder = RoutingOspfInterfaceTemplateByIdBuilder::init(&Default::default());
        for (key, value) in [
            (&b".id"[..], &b"*1"[..]),
            (b"area", b"backbone-v2"),
            (b"interfaces", b"bridge-bridge"),
            (b"priority", b"0"),
        ] {
            builder.append_field(key, Some(value));
        }
        if let Some(networks) = networks {
            builder.append_field(b"networks", Some(networks));
        }
        let template: RoutingOspfInterfaceTemplateById = builder.build().unwrap();
        template
    };
    let without = decode(None);
    let empty = decode(Some(b""));
    assert_eq!(without.data.networks, None);
    assert_eq!(empty.data.networks, Some(Default::default()));
    let fields = without
        .data
        .changed_values(&empty.data)
        .map(|field| String::from_utf8_lossy(field.key).into_owned())
        .collect::<Vec<_>>();
    assert_eq!(fields, ["!networks"]);
}

/// The areas of lte-16 (a D53G-5HacD2HnD on 7.24.8) come with `name`, `instance`, `area-id`
/// and `type` only, and the whole table failed ("Undefined field disabled"): an area without
/// the flags is on, static, active and no transit.
#[test]
fn an_area_without_disabled_is_on() {
    let mut builder = RoutingOspfAreaByNameBuilder::init(&Default::default());
    for (key, value) in [
        (&b"name"[..], &b"backbone_v2"[..]),
        (b"instance", b"default-2"),
        (b"area-id", b"0.0.0.0"),
        (b"type", b"default"),
    ] {
        let result = builder.append_field(key, Some(value));
        assert!(
            matches!(result, AppendFieldResult::Appended),
            "{} not accepted: {result:?}",
            String::from_utf8_lossy(key)
        );
    }
    let area: RoutingOspfAreaByName = builder.build().expect("an area without `disabled`");
    assert!(!area.0.disabled);
}

/// The same area read with its state: the read-only flags it leaves out are false.
#[test]
fn an_area_without_flags_reads_its_state() {
    let mut builder = RoutingOspfAreaStateBuilder::init(&Default::default());
    for (key, value) in [
        (&b"name"[..], &b"backbone_v3"[..]),
        (b"instance", b"default-3"),
        (b"area-id", b"0.0.0.0"),
        (b"type", b"default"),
    ] {
        let result = builder.append_field(key, Some(value));
        assert!(
            matches!(
                result,
                AppendFieldResult::Appended | AppendFieldResult::UnknownField
            ),
            "{} not accepted: {result:?}",
            String::from_utf8_lossy(key)
        );
    }
    let state: RoutingOspfAreaState = builder.build().expect("an area without its flags");
    assert!(!state.dynamic && !state.inactive && !state.transit_capable);
}

/// An instance added without `disabled` (CHR 7.24.8: `/routing/ospf/instance add name=ospfv2`)
/// reports `name`, `version`, `vrf` and `router-id` only; it is on, as an area like it.
#[test]
fn an_instance_without_disabled_is_on() {
    let mut builder = RoutingOspfInstanceByNameBuilder::init(&Default::default());
    for (key, value) in [
        (&b"name"[..], &b"ospfv2"[..]),
        (b"version", b"2"),
        (b"vrf", b"main"),
        (b"router-id", b"main"),
    ] {
        let result = builder.append_field(key, Some(value));
        assert!(
            matches!(result, AppendFieldResult::Appended),
            "{} not accepted: {result:?}",
            String::from_utf8_lossy(key)
        );
    }
    let instance: RoutingOspfInstanceByName =
        builder.build().expect("an instance without `disabled`");
    assert!(!instance.0.disabled);
}
