//! `/ip/dhcp-server/network` (`ros_model/ip/DhcpServer.txt`), with the API output of CHR 7.24.5.
use crate::model::{
    IpDhcpServerByName, IpDhcpServerByNameBuilder, IpDhcpServerNetworkByAddress,
    IpDhcpServerNetworkByAddressBuilder,
};
use crate::resource::{CfgResource, DeserializeRosBuilder};

fn network(fields: &[(&[u8], &[u8])]) -> IpDhcpServerNetworkByAddress {
    let mut builder = IpDhcpServerNetworkByAddressBuilder::init(&Default::default());
    for (key, value) in fields {
        builder.append_field(key, Some(value));
    }
    builder.build().unwrap()
}

/// A network with a netmask and `dns-none` set by hand (klr-sw-3) losing them: RouterOS
/// refuses them empty ("an integer required", "must be either yes or no") and `!netmask`
/// (a syntax error); `netmask=0` and `dns-none=no` take them away, and RouterOS then leaves
/// both out of its output.
#[test]
fn dropping_netmask_and_dns_none_writes_their_defaults() {
    let plain = network(&[(b".id", b"*1"), (b"address", b"172.17.1.28/30")]);
    let set = network(&[
        (b".id", b"*1"),
        (b"address", b"172.17.1.28/30"),
        (b"netmask", b"30"),
        (b"dns-none", b"true"),
    ]);
    let fields = plain
        .0
        .changed_values(&set.0)
        .map(|field| {
            format!(
                "{}={}",
                String::from_utf8_lossy(field.key),
                String::from_utf8_lossy(&field.value)
            )
        })
        .collect::<Vec<_>>();
    assert_eq!(fields, ["dns-none=no", "netmask=0"]);
    assert_eq!(plain.0.changed_values(&plain.0).count(), 0);
}

/// klr-sw-1's network losing its `next-server`: one address (a list is refused), empty is
/// refused ("invalid value for argument next-server"), `!next-server` takes it away.
#[test]
fn dropping_next_server_unsets_it() {
    let plain = network(&[(b".id", b"*1"), (b"address", b"10.192.7.0/24")]);
    let set = network(&[
        (b".id", b"*1"),
        (b"address", b"10.192.7.0/24"),
        (b"next-server", b"10.192.7.5"),
    ]);
    assert_eq!(set.0.next_server, Some("10.192.7.5".parse().unwrap()));
    let fields = plain
        .0
        .changed_values(&set.0)
        .map(|field| String::from_utf8_lossy(field.key).into_owned())
        .collect::<Vec<_>>();
    assert_eq!(fields, ["!next-server"]);
}

/// A server with BOOTP changed by hand going back to the factory settings: RouterOS refuses
/// both empty (ambiguous enum, 1og-sw2) and `!bootp-…` (a syntax error), and hides them again
/// at `forever` and `static` (CHR 7.24.5).
#[test]
fn dropping_bootp_settings_writes_their_defaults() {
    fn server(fields: &[(&[u8], &[u8])]) -> IpDhcpServerByName {
        let mut builder = IpDhcpServerByNameBuilder::init(&Default::default());
        for (key, value) in fields {
            builder.append_field(key, Some(value));
        }
        builder.build().unwrap()
    }
    let base: &[(&[u8], &[u8])] = &[
        (b"name", b"dhcp-lan"),
        (b"interface", b"bridge"),
        (b"address-pool", b"static-only"),
        (b"disabled", b"false"),
        (b"use-radius", b"no"),
    ];
    let plain = server(base);
    let set = server(
        &[
            base,
            &[
                (b"bootp-lease-time", b"lease-time"),
                (b"bootp-support", b"dynamic"),
            ],
        ]
        .concat(),
    );
    let fields = IpDhcpServerByName::default()
        .0
        .changed_values(&set.0)
        .chain(plain.0.changed_values(&set.0))
        .filter(|field| field.key.starts_with(b"bootp"))
        .map(|field| {
            format!(
                "{}={}",
                String::from_utf8_lossy(field.key),
                String::from_utf8_lossy(&field.value)
            )
        })
        .collect::<Vec<_>>();
    assert_eq!(
        fields,
        [
            "bootp-lease-time=forever",
            "bootp-support=static",
            "bootp-lease-time=forever",
            "bootp-support=static"
        ]
    );
    assert_eq!(plain.0.changed_values(&server(base).0).count(), 0);
}

/// A server handing out its static leases only (`address-pool=static-only`, a /30 whose one
/// client address is a static lease) refers to no pool, so it waits for none; one with a pool
/// waits for it.
#[test]
fn a_static_only_server_refers_to_no_pool() {
    use crate::{
        model::ReferenceType, resource::RosResource, value::DhcpAddressPool, value::RosValue,
    };
    fn server(pool: &[u8]) -> IpDhcpServerByName {
        let mut builder = IpDhcpServerByNameBuilder::init(&Default::default());
        for (key, value) in [
            (&b"name"[..], &b"dhcp-ether14"[..]),
            (b"interface", b"ether14"),
            (b"address-pool", pool),
            (b"disabled", b"false"),
            (b"use-radius", b"no"),
        ] {
            builder.append_field(key, Some(value));
        }
        builder.build().unwrap()
    }
    let static_only = server(b"static-only");
    assert_eq!(static_only.0.address_pool, DhcpAddressPool::StaticOnly);
    assert_eq!(&*static_only.0.address_pool.encode_ros(), b"static-only");
    assert!(
        !static_only
            .0
            .consumes_reference()
            .any(|(kind, _)| kind == ReferenceType::Ipv4Pool)
    );
    let pooled = server(b"dhcp-ether14");
    assert_eq!(
        pooled.0.address_pool,
        DhcpAddressPool::Pool(b"dhcp-ether14".as_slice().into())
    );
    assert!(
        pooled
            .0
            .consumes_reference()
            .any(|(kind, name)| kind == ReferenceType::Ipv4Pool && *name == *b"dhcp-ether14")
    );
}
