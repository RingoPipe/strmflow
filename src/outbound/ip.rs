use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum IpClass {
    Public,
    Loopback,
    LinkLocalOrMetadata,
    Unspecified,
    Multicast,
    PrivateOrLocal,
    Reserved,
}

pub(super) fn is_blocked_metadata_hostname(norm_host: &str) -> bool {
    matches!(
        norm_host,
        "metadata.google.internal"
            | "metadata.goog"
            | "metadata.azure.internal"
            | "metadata.aws.internal"
    ) || norm_host.ends_with(".metadata.google.internal")
        || norm_host.ends_with(".metadata.goog")
}

pub(super) fn normalize_hostname(raw: &str) -> String {
    raw.trim().trim_end_matches('.').to_ascii_lowercase()
}

pub(super) fn canonicalize_ip(ip: IpAddr) -> IpAddr {
    match ip {
        IpAddr::V4(v4) => IpAddr::V4(v4),
        IpAddr::V6(v6) => {
            if let Some(mapped) = v6.to_ipv4_mapped() {
                return IpAddr::V4(mapped);
            }
            // Handle deprecated IPv4-compatible IPv6 (::a.b.c.d), excluding :: and ::1
            let segs = v6.segments();
            if segs[0..6] == [0, 0, 0, 0, 0, 0] && !v6.is_unspecified() && !v6.is_loopback() {
                if let Some(compat) = v6.to_ipv4() {
                    return IpAddr::V4(compat);
                }
            }
            IpAddr::V6(v6)
        }
    }
}

pub(super) fn classify_ip(ip: IpAddr) -> IpClass {
    match ip {
        IpAddr::V4(v4) => classify_ipv4(v4),
        IpAddr::V6(v6) => classify_ipv6(v6),
    }
}

fn classify_ipv4(v4: Ipv4Addr) -> IpClass {
    let o = v4.octets();
    // 0.0.0.0/8 (unspecified / "this network")
    if o[0] == 0 {
        return IpClass::Unspecified;
    }
    // 127.0.0.0/8 (loopback)
    if o[0] == 127 {
        return IpClass::Loopback;
    }
    // 169.254.0.0/16 (link-local & cloud metadata 169.254.169.254)
    if o[0] == 169 && o[1] == 254 {
        return IpClass::LinkLocalOrMetadata;
    }
    // Alibaba Cloud ECS metadata endpoint (100.100.100.200) must be unconditionally blocked
    // before the CGNAT (100.64.0.0/10) private range check.
    if o == [100, 100, 100, 200] {
        return IpClass::LinkLocalOrMetadata;
    }
    // 224.0.0.0/4 (multicast)
    if (224..=239).contains(&o[0]) {
        return IpClass::Multicast;
    }
    // RFC 1918 private ranges + RFC 6598 shared/CGNAT (100.64.0.0/10)
    if o[0] == 10
        || (o[0] == 172 && (16..=31).contains(&o[1]))
        || (o[0] == 192 && o[1] == 168)
        || (o[0] == 100 && (64..=127).contains(&o[1]))
    {
        return IpClass::PrivateOrLocal;
    }
    // Reserved, broadcast (255.255.255.255), documentation, benchmarking, deprecated 6to4 relay
    if o[0] >= 240
        || (o[0] == 192 && o[1] == 0 && (o[2] == 0 || o[2] == 2))
        || (o[0] == 192 && o[1] == 88 && o[2] == 99)
        || (o[0] == 198 && (o[1] == 18 || o[1] == 19))
        || (o[0] == 198 && o[1] == 51 && o[2] == 100)
        || (o[0] == 203 && o[1] == 0 && o[2] == 113)
    {
        return IpClass::Reserved;
    }
    IpClass::Public
}

fn classify_ipv6(v6: Ipv6Addr) -> IpClass {
    if v6.is_unspecified() {
        return IpClass::Unspecified;
    }
    if v6.is_loopback() {
        return IpClass::Loopback;
    }
    if v6.is_multicast() {
        return IpClass::Multicast;
    }
    if let Some(mapped) = v6.to_ipv4_mapped() {
        return classify_ipv4(mapped);
    }
    // AWS IPv6 IMDSv2 (fd00:ec2::254) must be unconditionally blocked before ULA check
    const AWS_IPV6_IMDS: Ipv6Addr = Ipv6Addr::new(0xfd00, 0x0ec2, 0, 0, 0, 0, 0, 0x0254);
    if v6 == AWS_IPV6_IMDS {
        return IpClass::LinkLocalOrMetadata;
    }
    let segs = v6.segments();
    // Deprecated IPv4-compatible IPv6 (::a.b.c.d)
    if segs[0..6] == [0, 0, 0, 0, 0, 0] {
        if let Some(compat) = v6.to_ipv4() {
            return classify_ipv4(compat);
        }
    }
    // NAT64 well-known prefix (64:ff9b::/96, RFC 6052) and IPv4-translated (::ffff:0:0:0/96, RFC 2765)
    if (segs[0] == 0x0064 && segs[1] == 0xff9b && segs[2..6] == [0, 0, 0, 0])
        || (segs[0..4] == [0, 0, 0, 0] && segs[4] == 0xffff && segs[5] == 0x0000)
    {
        let embedded = Ipv4Addr::from((u32::from(segs[6]) << 16) | u32::from(segs[7]));
        return classify_ipv4(embedded);
    }
    // NAT64 local-use prefix (64:ff9b:1::/48, RFC 8215)
    if segs[0] == 0x0064 && segs[1] == 0xff9b && segs[2] == 0x0001 {
        return IpClass::PrivateOrLocal;
    }
    // 6to4 (2002::/16, RFC 3056) embeds an IPv4 address in bits 16..48
    if segs[0] == 0x2002 {
        let embedded = Ipv4Addr::from((u32::from(segs[1]) << 16) | u32::from(segs[2]));
        return classify_ipv4(embedded);
    }
    // fe80::/10 (link-local)
    if (segs[0] & 0xffc0) == 0xfe80 {
        return IpClass::LinkLocalOrMetadata;
    }
    // fc00::/7 (Unique Local Address / ULA)
    if (segs[0] & 0xfe00) == 0xfc00 {
        return IpClass::PrivateOrLocal;
    }
    // Discard-only (100::/64, RFC 6666), Teredo (2001::/32, RFC 4380),
    // Benchmarking (2001:2::/48, RFC 5180), and documentation (2001:db8::/32)
    if (segs[0] == 0x0100 && segs[1] == 0 && segs[2] == 0 && segs[3] == 0)
        || (segs[0] == 0x2001 && segs[1] == 0x0000)
        || (segs[0] == 0x2001 && segs[1] == 0x0002 && segs[2] == 0x0000)
        || (segs[0] == 0x2001 && segs[1] == 0x0db8)
    {
        return IpClass::Reserved;
    }
    IpClass::Public
}
