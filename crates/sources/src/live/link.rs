use super::*;
use std::net::IpAddr;
pub(super) fn public_ip(ip: IpAddr) -> bool {
    match ip.to_canonical() {
        IpAddr::V4(v) => {
            !v.is_private()
                && !v.is_loopback()
                && !v.is_link_local()
                && !v.is_documentation()
                && !matches!(
                    v.octets(),
                    [0 | 224..=255, ..] | [100, 64..=127, ..] | [192, 0, 0, _] | [198, 18..=19, ..]
                )
        }
        IpAddr::V6(v) => {
            matches!(v.segments()[0], 0x2000..=0x3fff)
                && !matches!(v.segments(), [0x2001, 0..=0x1ff | 0xdb8, ..] | [0x2002, ..])
        }
    }
}
pub fn public_url(s: &str) -> Result<Url, String> {
    let u = Url::parse(s).map_err(|_| "Invalid link.")?;
    if !matches!(u.scheme(), "http" | "https")
        || !u.username().is_empty()
        || u.password().is_some()
        || !match u.host() {
            Some(url::Host::Ipv4(ip)) => public_ip(ip.into()),
            Some(url::Host::Ipv6(ip)) => public_ip(ip.into()),
            Some(url::Host::Domain(host)) => host != "localhost" && !host.ends_with(".localhost"),
            None => false,
        }
    {
        return Err("Use a public HTTP or HTTPS link without credentials.".into());
    }
    Ok(u)
}
impl Reader<'_> {
    pub(super) fn link(&self, from: &Cursor) -> Result<Batch, String> {
        let r = self.http.send(Request {
            url: self.config.address.clone(),
            public: true,
            ..Default::default()
        })?;
        r.check()?;
        let e = self.document(
            from,
            &envelope::id_of(&self.config.address),
            &r.bytes,
            &r.content_type,
        )?;
        Ok((vec![e], self.now.to_string()))
    }
}
