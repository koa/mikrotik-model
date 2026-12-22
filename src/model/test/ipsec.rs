//! Decoding the IPsec and GRE6 tables the provisioner writes (`ros_model/ip/Ipsec.txt`,
//! `ros_model/interface/Tunnel.txt`): the rows a CHR 7.24.6 reported over the API for a GRE6
//! tunnel with IPsec in transport mode set up by hand (`aes-256-gcm`, IKEv2, ECP256), beside the
//! default profile, proposal and policy template and the dynamic entries of an `ipsec-secret`.

use crate::ascii::AsciiString;
use crate::model::{
    InterfaceGre6, InterfaceGre6Builder, IpIpsecIdentity, IpIpsecIdentityAuthMethod,
    IpIpsecIdentityBuilder, IpIpsecPeer, IpIpsecPeerBuilder, IpIpsecPeerExchangeMode,
    IpIpsecPolicy, IpIpsecPolicyAction, IpIpsecPolicyBuilder, IpIpsecPolicyLevel, IpIpsecProfile,
    IpIpsecProfileBuilder, IpIpsecProposal, IpIpsecProposalBuilder, IpsecDhGroup,
    IpsecEncAlgorithm, IpsecHashAlgorithm, IpsecProfileEncAlgorithm,
};
use crate::resource::{DeserializeRosBuilder, DeserializeRosResource};
use crate::value::{Auto, HasNone};
use std::collections::BTreeSet;
use std::time::Duration;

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
fn decodes_the_profiles() {
    let own: IpIpsecProfile = build::<IpIpsecProfileBuilder, _>(&[
        (b"dh-group", b"ecp256"),
        (b".id", b"*B"),
        (b"enc-algorithm", b"aes-256"),
        (b"nat-traversal", b"true"),
        (b"ppk", b"no"),
        (b"lifetime", b"8h"),
        (b"proposal-check", b"obey"),
        (b"dpd-interval", b"8s"),
        (b"name", b"nb-1"),
        (b"dpd-maximum-failures", b"4"),
        (b"hash-algorithm", b"sha256"),
    ]);
    assert_eq!(own.cfg.dh_group, BTreeSet::from([IpsecDhGroup::Ecp256]));
    assert_eq!(
        own.cfg.enc_algorithm,
        BTreeSet::from([IpsecProfileEncAlgorithm::Aes256])
    );
    assert_eq!(own.cfg.hash_algorithm, IpsecHashAlgorithm::Sha256);
    assert_eq!(own.cfg.lifetime, Duration::from_secs(8 * 3600));
    let default: IpIpsecProfile = build::<IpIpsecProfileBuilder, _>(&[
        (b"dpd-maximum-failures", b"4"),
        (b"enc-algorithm", b"aes-128,3des"),
        (b"proposal-check", b"obey"),
        (b"default", b"true"),
        (b"dh-group", b"modp2048,modp1024"),
        (b".id", b"*A"),
        (b"name", b"default"),
        (b"hash-algorithm", b"sha1"),
        (b"lifetime", b"1d"),
        (b"nat-traversal", b"true"),
        (b"dpd-interval", b"8s"),
        (b"ppk", b"no"),
    ]);
    assert_eq!(default.cfg.lifetime, Duration::from_secs(24 * 3600));
    assert_eq!(default.cfg.enc_algorithm.len(), 2);
}

#[test]
fn decodes_the_proposals() {
    let own: IpIpsecProposal = build::<IpIpsecProposalBuilder, _>(&[
        (b"disabled", b"false"),
        (b"auth-algorithms", b""),
        (b"enc-algorithms", b"aes-256-gcm"),
        (b"lifetime", b"1h"),
        (b"comment", b"nb"),
        (b"name", b"nb-1"),
        (b".id", b"*4"),
        (b"pfs-group", b"ecp256"),
    ]);
    // an AEAD cipher takes no authentication
    assert_eq!(own.cfg.auth_algorithms, Some(BTreeSet::new()));
    assert_eq!(
        own.cfg.enc_algorithms,
        BTreeSet::from([IpsecEncAlgorithm::Aes256Gcm])
    );
    assert_eq!(own.cfg.pfs_group, HasNone::Value(IpsecDhGroup::Ecp256));
    assert_eq!(own.cfg.lifetime, Duration::from_secs(3600));
    let default: IpIpsecProposal = build::<IpIpsecProposalBuilder, _>(&[
        (b"default", b"true"),
        (b"lifetime", b"30m"),
        (b"disabled", b"false"),
        (b".id", b"*0"),
        (b"enc-algorithms", b"aes-256-cbc,aes-192-cbc,aes-128-cbc"),
        (b"auth-algorithms", b"sha1"),
        (b"name", b"default"),
        (b"pfs-group", b"modp1024"),
    ]);
    assert_eq!(
        default.cfg.auth_algorithms,
        Some(BTreeSet::from([IpsecHashAlgorithm::Sha1]))
    );
    // an add writes the empty set (RouterOS' default `sha1` it refuses beside GCM), not none
    use crate::resource::Creatable;
    let written = |cfg: &crate::model::IpIpsecProposalCfg| {
        cfg.calculate_create()
            .fields
            .iter()
            .find(|field| field.key == b"auth-algorithms")
            .map(|field| field.value.to_vec())
    };
    assert_eq!(written(&own.cfg), Some(Vec::new()));
    let mut unset = own.cfg.clone();
    unset.auth_algorithms = None;
    assert_eq!(written(&unset), None);
}

#[test]
fn decodes_the_peers() {
    let own: IpIpsecPeer = build::<IpIpsecPeerBuilder, _>(&[
        (b"responder", b"false"),
        (b"exchange-mode", b"ike2"),
        (b".id", b"*1"),
        (b"address", b"fd00:72::2/128"),
        (b"local-address", b"fd00:72::1"),
        (b"profile", b"nb-1"),
        (b"name", b"nb-1"),
        (b"ppk-secret", b""),
        (b"dynamic", b"false"),
        (b"disabled", b"false"),
        (b"send-initial-contact", b"true"),
        (b"comment", b"nb"),
    ]);
    assert_eq!(own.cfg.exchange_mode, IpIpsecPeerExchangeMode::Ike2);
    assert_eq!(own.cfg.address, Some("fd00:72::2/128".parse().unwrap()));
    assert_eq!(own.cfg.profile, AsciiString::from("nb-1"));
    // not reported at its default
    assert!(!own.cfg.passive);
    let dynamic: IpIpsecPeer = build::<IpIpsecPeerBuilder, _>(&[
        (b"dynamic", b"true"),
        (b"send-initial-contact", b"true"),
        (b"name", b"gre-dyn"),
        (b"profile", b"default"),
        (b".id", b"*2"),
        (b"local-address", b"fd00:72::1"),
        (b"ppk-secret", b""),
        (b"responder", b"false"),
        (b"disabled", b"false"),
        (b"address", b"fd00:72::9/128"),
        (b"exchange-mode", b"main"),
    ]);
    assert_eq!(dynamic.status.dynamic, Some(true));
}

#[test]
fn decodes_the_identities() {
    let own: IpIpsecIdentity = build::<IpIpsecIdentityBuilder, _>(&[
        (b"peer", b"nb-1"),
        (b"comment", b"nb"),
        (b"secret", b"probe-psk"),
        (b".id", b"*A"),
        (b"auth-method", b"pre-shared-key"),
        (b"generate-policy", b"no"),
        (b"disabled", b"false"),
        (b"dynamic", b"false"),
    ]);
    assert_eq!(own.cfg.auth_method, IpIpsecIdentityAuthMethod::PreSharedKey);
    assert_eq!(own.cfg.peer, AsciiString::from("nb-1"));
    let _: IpIpsecIdentity = build::<IpIpsecIdentityBuilder, _>(&[
        (b"secret", b"dyn-secret"),
        (b"disabled", b"false"),
        (b"auth-method", b"pre-shared-key"),
        (b".id", b"*B"),
        (b"peer", b"gre-dyn"),
        (b"generate-policy", b"no"),
        (b"dynamic", b"true"),
        (b"comment", b"gre-dyn"),
    ]);
}

#[test]
fn decodes_the_policies() {
    let template: IpIpsecPolicy = build::<IpIpsecPolicyBuilder, _>(&[
        (b"template", b"true"),
        (b".id", b"*FFFFFF"),
        (b"protocol", b"all"),
        (b"src-address", b"::/0"),
        (b"dst-address", b"::/0"),
        (b"group", b"default"),
        (b"default", b"true"),
        (b"disabled", b"false"),
        (b"proposal", b"default"),
        (b"dynamic", b"false"),
    ]);
    assert!(template.cfg.template && template.cfg.peer.is_none());
    let own: IpIpsecPolicy = build::<IpIpsecPolicyBuilder, _>(&[
        (b"src-port", b"any"),
        (b"protocol", b"gre"),
        (b"dst-port", b"any"),
        (b"level", b"require"),
        (b"active", b"true"),
        (b"dynamic", b"false"),
        (b"ipsec-protocols", b"esp"),
        (b"invalid", b"false"),
        (b"disabled", b"false"),
        (b"comment", b"nb"),
        (b".id", b"*1000000"),
        (b"proposal", b"nb-1"),
        (b"peer", b"nb-1"),
        (b"src-address", b"fd00:72::1/128"),
        (b"action", b"encrypt"),
        (b"tunnel", b"false"),
        (b"ph2-count", b"1"),
        (b"dst-address", b"fd00:72::2/128"),
        (b"ph2-state", b"established"),
    ]);
    assert_eq!(own.cfg.action, Some(IpIpsecPolicyAction::Encrypt));
    assert_eq!(own.cfg.level, Some(IpIpsecPolicyLevel::Require));
    assert_eq!(own.cfg.tunnel, Some(false));
    assert_eq!(own.cfg.src_address, Some("fd00:72::1/128".parse().unwrap()));
}

#[test]
fn decodes_a_gre6_interface() {
    let gre: InterfaceGre6 = build::<InterfaceGre6Builder, _>(&[
        (b"disabled", b"false"),
        (b"local-address", b"fd00:72::1"),
        (b"keepalive", b"10s,10"),
        (b".id", b"*4"),
        (b"mtu", b"auto"),
        (b"clamp-tcp-mss", b"true"),
        (b"actual-mtu", b"1422"),
        (b"dont-fragment", b"no"),
        (b"remote-address", b"fd00:72::2"),
        (b"name", b"gre-x"),
        (b"running", b"true"),
        (b"comment", b"nb"),
    ]);
    assert_eq!(gre.cfg.mtu, Auto::Auto);
    assert_eq!(
        gre.cfg.remote_address,
        "fd00:72::2".parse::<std::net::IpAddr>().unwrap()
    );
    assert_eq!(gre.status.actual_mtu, Some(1422));
}
