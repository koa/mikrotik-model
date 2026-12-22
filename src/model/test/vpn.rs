//! Static decode tests for the tables of the VPN inventory (C22: `interface/Wireguard.txt`,
//! `interface/Tunnel.txt`, `ip/Ipsec.txt`, `routing/Bgp.txt`'s sessions), with what a CHR
//! 7.24.6 answered over the API: one with a tunnel of each kind, two with WireGuard and an eBGP
//! session between them. Secrets are placeholders. A field the model doesn't know fails the
//! test.
use crate::model::{
    InterfaceEoipState, InterfaceEoipStateBuilder, InterfaceGre6SeenState,
    InterfaceGre6SeenStateBuilder, InterfaceGreState, InterfaceGreStateBuilder, InterfaceIpipState,
    InterfaceIpipStateBuilder, InterfaceOvpnClientState, InterfaceOvpnClientStateBuilder,
    InterfaceOvpnServerServerState, InterfaceOvpnServerServerStateBuilder,
    InterfaceOvpnServerState, InterfaceOvpnServerStateBuilder, InterfaceWireguardSeenPeersState,
    InterfaceWireguardSeenPeersStateBuilder, InterfaceWireguardSeenState,
    InterfaceWireguardSeenStateBuilder, IpIpsecSeenIdentityState, IpIpsecSeenIdentityStateBuilder,
    IpIpsecSeenPeerState, IpIpsecSeenPeerStateBuilder, IpIpsecSeenPolicyState,
    IpIpsecSeenPolicyStateBuilder, IpIpsecSeenProfileState, IpIpsecSeenProfileStateBuilder,
    IpIpsecSeenProposalState, IpIpsecSeenProposalStateBuilder, RoutingBgpSessionState,
    RoutingBgpSessionStateBuilder,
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
fn decodes_a_wireguard_interface() {
    let _: InterfaceWireguardSeenState = build::<InterfaceWireguardSeenStateBuilder, _>(&[
        (b".id", b"*3"),
        (b"comment", b"a"),
        (b"disabled", b"false"),
        (b"listen-port", b"13231"),
        (b"mtu", b"1420"),
        (b"name", b"wg-a"),
        (
            b"private-key",
            b"cHJpdmF0ZS1rZXktb2YtYS10ZXN0LW5vdC11c2VkLTA=",
        ),
        (
            b"public-key",
            b"R1fpA1QffzUDevIECFy9k/nJmJNcJLbXiX7Ptl0ouVw=",
        ),
        (b"running", b"true"),
    ]);
}

#[test]
fn decodes_a_wireguard_peer_with_a_name_as_endpoint() {
    let _: InterfaceWireguardSeenPeersState =
        build::<InterfaceWireguardSeenPeersStateBuilder, _>(&[
            (b".id", b"*1"),
            (b"allowed-address", b"0.0.0.0/0,::/0"),
            (b"client-allowed-address", b""),
            (b"client-endpoint", b""),
            (b"comment", b"peer"),
            (b"current-endpoint-address", b""),
            (b"current-endpoint-port", b"0"),
            (b"disabled", b"false"),
            (b"dynamic", b"false"),
            (b"endpoint-address", b"hub.example.com"),
            (b"endpoint-port", b"13231"),
            (b"interface", b"wg-a"),
            (b"name", b"peer1"),
            (b"persistent-keepalive", b"25s"),
            (
                b"preshared-key",
                b"cHJlc2hhcmVkLWtleS1vZi1hLXRlc3Qtbm90LXVzZWQ=",
            ),
            (
                b"private-key",
                b"cHJpdmF0ZS1rZXktb2YtYS10ZXN0LW5vdC11c2VkLTA=",
            ),
            (
                b"public-key",
                b"Z0+M7wJw7fH3JjZy6Fqvz1Pmr2Vm8Ue0w1kY3Gq3xHc=",
            ),
            (b"rx", b"0"),
            (b"tx", b"0"),
        ]);
}

#[test]
fn decodes_a_wireguard_peer_after_its_handshake() {
    let _: InterfaceWireguardSeenPeersState =
        build::<InterfaceWireguardSeenPeersStateBuilder, _>(&[
            (b".id", b"*1"),
            (b"allowed-address", b"0.0.0.0/0,::/0"),
            (b"client-allowed-address", b""),
            (b"client-endpoint", b""),
            (b"current-endpoint-address", b"192.0.2.1"),
            (b"current-endpoint-port", b"13231"),
            (b"disabled", b"false"),
            (b"dynamic", b"false"),
            (b"endpoint-address", b"hub.test"),
            (b"endpoint-port", b"13231"),
            (b"interface", b"wg-hub"),
            (b"last-handshake", b"31s"),
            (b"name", b"peer1"),
            (b"persistent-keepalive", b"5s"),
            (b"rx", b"2716"),
            (b"tx", b"2788"),
        ]);
}

#[test]
fn decodes_a_gre_tunnel() {
    let _: InterfaceGreState = build::<InterfaceGreStateBuilder, _>(&[
        (b".id", b"*6"),
        (b"actual-mtu", b"1476"),
        (b"allow-fast-path", b"true"),
        (b"clamp-tcp-mss", b"true"),
        (b"disabled", b"false"),
        (b"dont-fragment", b"no"),
        (b"dscp", b"inherit"),
        (b"keepalive", b"10s,10"),
        (b"local-address", b"192.0.2.8"),
        (b"mtu", b"auto"),
        (b"name", b"gre-b"),
        (b"remote-address", b"192.0.2.9"),
        (b"running", b"false"),
    ]);
}

#[test]
fn decodes_a_gre6_tunnel_with_ipsec() {
    let _: InterfaceGre6SeenState = build::<InterfaceGre6SeenStateBuilder, _>(&[
        (b".id", b"*7"),
        (b"actual-mtu", b"1456"),
        (b"clamp-tcp-mss", b"true"),
        (b"disabled", b"false"),
        (b"dont-fragment", b"no"),
        (b"ipsec-secret", b"abc"),
        (b"keepalive", b"10s,10"),
        (b"local-address", b"2001:db8::2"),
        (b"mtu", b"auto"),
        (b"name", b"gre6-a"),
        (b"remote-address", b"2001:db8::1"),
        (b"running", b"false"),
    ]);
}

#[test]
fn decodes_an_ipip_tunnel() {
    let _: InterfaceIpipState = build::<InterfaceIpipStateBuilder, _>(&[
        (b".id", b"*8"),
        (b"actual-mtu", b"1480"),
        (b"allow-fast-path", b"true"),
        (b"clamp-tcp-mss", b"true"),
        (b"disabled", b"false"),
        (b"dont-fragment", b"no"),
        (b"dscp", b"inherit"),
        (b"keepalive", b"10s,10"),
        (b"local-address", b"0.0.0.0"),
        (b"mtu", b"auto"),
        (b"name", b"ipip-a"),
        (b"remote-address", b"192.0.2.2"),
        (b"running", b"false"),
    ]);
}

#[test]
fn decodes_an_eoip_tunnel() {
    let _: InterfaceEoipState = build::<InterfaceEoipStateBuilder, _>(&[
        (b".id", b"*9"),
        (b"actual-mtu", b"1458"),
        (b"allow-fast-path", b"true"),
        (b"arp", b"enabled"),
        (b"arp-timeout", b"auto"),
        (b"clamp-tcp-mss", b"true"),
        (b"disabled", b"false"),
        (b"dont-fragment", b"no"),
        (b"dscp", b"inherit"),
        (b"keepalive", b"10s,10"),
        (b"l2mtu", b"65535"),
        (b"local-address", b"0.0.0.0"),
        (b"loop-protect", b"default"),
        (b"loop-protect-disable-time", b"5m"),
        (b"loop-protect-send-interval", b"5s"),
        (b"loop-protect-status", b"off"),
        (b"mac-address", b"FE:44:B7:40:5F:3F"),
        (b"mtu", b"auto"),
        (b"name", b"eoip-a"),
        (b"remote-address", b"192.0.2.3"),
        (b"running", b"false"),
        (b"tunnel-id", b"5"),
    ]);
}

#[test]
fn decodes_an_openvpn_client() {
    let _: InterfaceOvpnClientState = build::<InterfaceOvpnClientStateBuilder, _>(&[
        (b".id", b"*A"),
        (b"add-default-route", b"false"),
        (b"auth", b"sha1"),
        (b"certificate", b"none"),
        (b"cipher", b"blowfish128"),
        (b"connect-to", b"192.0.2.4"),
        (b"disabled", b"false"),
        (b"hw-crypto", b"false"),
        (b"mac-address", b"FE:0A:8B:BC:D9:E1"),
        (b"max-mtu", b"1500"),
        (b"mode", b"ip"),
        (b"name", b"ovpn-a"),
        (b"password", b"p"),
        (b"port", b"1194"),
        (b"profile", b"default"),
        (b"protocol", b"tcp"),
        (b"route-nopull", b"false"),
        (b"running", b"false"),
        (b"tls-version", b"any"),
        (b"use-peer-dns", b"yes"),
        (b"user", b"u"),
        (b"verify-server-certificate", b"false"),
    ]);
}

#[test]
fn decodes_an_openvpn_server() {
    let _: InterfaceOvpnServerServerState = build::<InterfaceOvpnServerServerStateBuilder, _>(&[
        (b".id", b"*1"),
        (b"auth", b"sha1,md5,sha256,sha512"),
        (b"certificate", b"*0"),
        (b"cipher", b"blowfish128,aes128-cbc"),
        (b"default-profile", b"default"),
        (b"disabled", b"true"),
        (b"enable-tun-ipv6", b"false"),
        (b"inactive", b"false"),
        (b"ipv6-prefix-len", b"64"),
        (b"keepalive-timeout", b"60"),
        (b"mac-address", b"FE:6C:FD:A0:70:12"),
        (b"max-mtu", b"1500"),
        (b"mode", b"ip"),
        (b"name", b"ovpn1"),
        (b"netmask", b"24"),
        (b"port", b"1194"),
        (b"protocol", b"tcp"),
        (b"push-routes", b""),
        (b"push-routes-ipv6", b""),
        (b"redirect-gateway", b"disabled"),
        (b"reneg-sec", b"3600"),
        (b"require-client-certificate", b"false"),
        (b"tls-version", b"any"),
        (b"tun-server-ipv6", b"::"),
        (b"user-auth-method", b"pap"),
        (b"vrf", b"main"),
    ]);
}

#[test]
fn decodes_an_openvpn_binding() {
    let _: InterfaceOvpnServerState = build::<InterfaceOvpnServerStateBuilder, _>(&[
        (b".id", b"*5"),
        (b"disabled", b"false"),
        (b"name", b"ovpn-styg"),
        (b"running", b"false"),
        (b"user", b"styg"),
    ]);
}

#[test]
fn decodes_an_ipsec_profile() {
    let _: IpIpsecSeenProfileState = build::<IpIpsecSeenProfileStateBuilder, _>(&[
        (b".id", b"*A"),
        (b"default", b"true"),
        (b"dh-group", b"modp2048,modp1024"),
        (b"dpd-interval", b"8s"),
        (b"dpd-maximum-failures", b"4"),
        (b"enc-algorithm", b"aes-128,3des"),
        (b"hash-algorithm", b"sha1"),
        (b"lifetime", b"1d"),
        (b"name", b"default"),
        (b"nat-traversal", b"true"),
        (b"ppk", b"no"),
        (b"proposal-check", b"obey"),
    ]);
}

#[test]
fn decodes_an_ipsec_proposal() {
    let _: IpIpsecSeenProposalState = build::<IpIpsecSeenProposalStateBuilder, _>(&[
        (b".id", b"*0"),
        (b"auth-algorithms", b"sha1"),
        (b"default", b"true"),
        (b"disabled", b"false"),
        (b"enc-algorithms", b"aes-256-cbc,aes-192-cbc,aes-128-cbc"),
        (b"lifetime", b"30m"),
        (b"name", b"default"),
        (b"pfs-group", b"modp1024"),
    ]);
}

#[test]
fn decodes_the_ipsec_peer_of_a_gre_tunnel() {
    let _: IpIpsecSeenPeerState = build::<IpIpsecSeenPeerStateBuilder, _>(&[
        (b".id", b"*1"),
        (b"address", b"2001:db8::1/128"),
        (b"disabled", b"false"),
        (b"dynamic", b"true"),
        (b"exchange-mode", b"main"),
        (b"local-address", b"2001:db8::2"),
        (b"name", b"gre6-a"),
        (b"ppk-secret", b""),
        (b"profile", b"default"),
        (b"responder", b"false"),
        (b"send-initial-contact", b"true"),
    ]);
}

#[test]
fn decodes_an_ipsec_peer() {
    let _: IpIpsecSeenPeerState = build::<IpIpsecSeenPeerStateBuilder, _>(&[
        (b".id", b"*2"),
        (b"address", b"2001:db8::1/128"),
        (b"disabled", b"false"),
        (b"dynamic", b"false"),
        (b"exchange-mode", b"ike2"),
        (b"name", b"hub-b"),
        (b"ppk-secret", b""),
        (b"profile", b"hub-gre"),
        (b"responder", b"false"),
        (b"send-initial-contact", b"true"),
    ]);
}

#[test]
fn decodes_the_ipsec_identity_of_a_gre_tunnel() {
    let _: IpIpsecSeenIdentityState = build::<IpIpsecSeenIdentityStateBuilder, _>(&[
        (
            b".about",
            b"Suggestion to use stronger pre-shared key or different authentication method",
        ),
        (b".id", b"*A"),
        (b"auth-method", b"pre-shared-key"),
        (b"comment", b"gre6-a"),
        (b"disabled", b"false"),
        (b"dynamic", b"true"),
        (b"generate-policy", b"no"),
        (b"peer", b"gre6-a"),
        (b"secret", b"s3cret"),
    ]);
}

#[test]
fn decodes_the_default_ipsec_policy() {
    let _: IpIpsecSeenPolicyState = build::<IpIpsecSeenPolicyStateBuilder, _>(&[
        (b".id", b"*FFFFFF"),
        (b"default", b"true"),
        (b"disabled", b"false"),
        (b"dst-address", b"::/0"),
        (b"dynamic", b"false"),
        (b"group", b"default"),
        (b"proposal", b"default"),
        (b"protocol", b"all"),
        (b"src-address", b"::/0"),
        (b"template", b"true"),
    ]);
}

#[test]
fn decodes_the_ipsec_policy_of_a_gre_tunnel() {
    let _: IpIpsecSeenPolicyState = build::<IpIpsecSeenPolicyStateBuilder, _>(&[
        (b".id", b"*1000000"),
        (b"action", b"encrypt"),
        (b"active", b"false"),
        (b"disabled", b"false"),
        (b"dst-address", b"2001:db8::1/128"),
        (b"dst-port", b"any"),
        (b"dynamic", b"true"),
        (b"invalid", b"false"),
        (b"ipsec-protocols", b"esp"),
        (b"level", b"require"),
        (b"peer", b"gre6-a"),
        (b"ph2-count", b"0"),
        (b"ph2-state", b"no-phase2"),
        (b"proposal", b"default"),
        (b"protocol", b"gre"),
        (b"src-address", b"2001:db8::2/128"),
        (b"src-port", b"any"),
        (b"tunnel", b"false"),
    ]);
}

#[test]
fn decodes_an_established_bgp_session() {
    let _: RoutingBgpSessionState = build::<RoutingBgpSessionStateBuilder, _>(&[
        (b".id", b"*2800001"),
        (b"ebgp", b""),
        (b"established", b"true"),
        (b"hold-time", b"3m"),
        (b"input.procid", b"20"),
        (b"instance", b"bgp"),
        (b"keepalive-time", b"1m"),
        (b"last-started", b"2026-12-10 13:25:15"),
        (b"local.address", b"10.9.0.0"),
        (b"local.afi", b"ip"),
        (b"local.as", b"65001"),
        (b"local.bytes", b"19"),
        (b"local.capabilities", b"mp,rr,enhe,gr,as4"),
        (b"local.cluster-id", b"10.9.0.0"),
        (b"local.eor", b""),
        (b"local.id", b"10.9.0.0"),
        (b"local.messages", b"1"),
        (b"name", b"to-spoke-1"),
        (b"output.procid", b"20"),
        (b"prefix-count", b"0"),
        (b"remote.address", b"10.9.0.1"),
        (b"remote.afi", b"ip"),
        (b"remote.as", b"65002"),
        (b"remote.bytes", b"66"),
        (b"remote.capabilities", b"mp,rr,enhe,gr,as4"),
        (b"remote.eor", b""),
        (b"remote.id", b"10.9.0.1"),
        (b"remote.messages", b"2"),
        (b"uptime", b"19s640ms"),
    ]);
}

#[test]
fn decodes_a_bgp_session_announcing() {
    let _: RoutingBgpSessionState = build::<RoutingBgpSessionStateBuilder, _>(&[
        (b".id", b"*2800001"),
        (b"ebgp", b""),
        (b"established", b"true"),
        (b"hold-time", b"3m"),
        (b"input.procid", b"20"),
        (b"instance", b"bgp"),
        (b"keepalive-time", b"1m"),
        (b"last-started", b"2026-12-10 13:25:14"),
        (b"local.address", b"10.9.0.1"),
        (b"local.afi", b"ip"),
        (b"local.as", b"65002"),
        (b"local.bytes", b"66"),
        (b"local.capabilities", b"mp,rr,enhe,gr,as4"),
        (b"local.cluster-id", b"10.9.0.1"),
        (b"local.eor", b""),
        (b"local.id", b"10.9.0.1"),
        (b"local.messages", b"2"),
        (b"name", b"to-hub-1"),
        (b"output.network", b"bgp-out"),
        (b"output.procid", b"20"),
        (b"prefix-count", b"0"),
        (b"remote.address", b"10.9.0.0"),
        (b"remote.afi", b"ip"),
        (b"remote.as", b"65001"),
        (b"remote.bytes", b"19"),
        (b"remote.capabilities", b"mp,rr,enhe,gr,as4"),
        (b"remote.eor", b""),
        (b"remote.id", b"10.9.0.0"),
        (b"remote.messages", b"1"),
        (b"uptime", b"19s210ms"),
    ]);
}

/// The written fields of the rows above, as the provisioner diffs them (the read-only ones go
/// to the `State` of each).
#[test]
fn decodes_the_written_wireguard_tables() {
    let interface: crate::model::InterfaceWireguardByName =
        build::<crate::model::InterfaceWireguardByNameBuilder, _>(&[
            (b"comment", b"a"),
            (b"disabled", b"false"),
            (b"listen-port", b"13231"),
            (b"mtu", b"1420"),
            (b"name", b"wg-a"),
            (
                b"private-key",
                b"cHJpdmF0ZS1rZXktb2YtYS10ZXN0LW5vdC11c2VkLTA=",
            ),
        ]);
    assert_eq!(interface.0.listen_port, 13231);
    let peer: crate::model::InterfaceWireguardPeersById =
        build::<crate::model::InterfaceWireguardPeersByIdBuilder, _>(&[
            (b".id", b"*1"),
            (b"allowed-address", b"0.0.0.0/0,::/0"),
            (b"disabled", b"false"),
            (b"endpoint-address", b"hub.test"),
            (b"endpoint-port", b"13231"),
            (b"interface", b"wg-hub"),
            (b"persistent-keepalive", b"5s"),
            (
                b"public-key",
                b"Z0+M7wJw7fH3JjZy6Fqvz1Pmr2Vm8Ue0w1kY3Gq3xHc=",
            ),
        ]);
    assert_eq!(peer.data.allowed_address.len(), 2);
}
