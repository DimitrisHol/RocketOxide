//! Pictures for the previews of links. They come straight from other sites, so this is kept apart from everything
//! that talks to the chat server: a client of its own that sends nothing about the user, and only goes to public
//! addresses, also after a redirect and whatever a name resolves to.

use crate::files::{PICTURE_BYTES, check_picture, looks_like_picture};
use crate::vault::Vault;
use reqwest::Url;
use reqwest::dns::{Addrs, Name, Resolve, Resolving};
use reqwest::header::{CONTENT_LENGTH, LOCATION};
use std::collections::VecDeque;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::sync::Arc;
use std::time::{Duration, Instant};

pub(crate) const AT_ONCE: usize = 2;
const PER_MINUTE: usize = 30;
const REDIRECTS: usize = 3;
/// What an animation may take in memory once every frame is drawn. A larger one stands still.
const ANIMATION: usize = 60_000_000;

/// Whether an address is one this may go to: `https`, on the usual port, without a login, and not on this PC or
/// in the local network. A name is checked again once it is resolved.
fn allowed(url: &Url) -> bool {
    if test_origin().is_some_and(|test| url.origin().ascii_serialization() == test) {
        return true;
    }
    let Some(host) = url.host_str() else { return false };
    if url.scheme() != "https" || url.port().is_some() || !url.username().is_empty() || url.password().is_some() {
        return false;
    }
    if let Ok(ip) = host.trim_start_matches('[').trim_end_matches(']').parse::<IpAddr>() {
        return public(ip);
    }
    let name = host.trim_end_matches('.').to_ascii_lowercase();
    name.contains('.') && ![".localhost", ".local", ".internal", ".home.arpa", ".lan"].iter().any(|end| name.ends_with(end))
}

/// In a test build, one server of the test's own on this PC, which the window test names.
fn test_origin() -> Option<String> {
    if cfg!(feature = "driver") { std::env::var("RO_TEST_WEB").ok() } else { None }
}

/// An address out on the internet.
fn public(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => public_v4(ip),
        IpAddr::V6(ip) => public_v6(ip),
    }
}

fn public_v4(ip: Ipv4Addr) -> bool {
    let [a, b, c, _] = ip.octets();
    !(a == 0 || ip.is_private() || ip.is_loopback() || ip.is_link_local() || ip.is_documentation()
        || a >= 224 // multicast, reserved and broadcast
        || a == 100 && (64..128).contains(&b) // shared by carriers (CGNAT)
        || a == 192 && b == 0 && c == 0
        || a == 192 && b == 88 && c == 99
        || a == 198 && (b == 18 || b == 19))
}

/// Only the global range, without the parts of it that stand for other addresses or for none.
fn public_v6(ip: Ipv6Addr) -> bool {
    let s = ip.segments();
    s[0] & 0xe000 == 0x2000
        && !(s[0] == 0x2001 && s[1] < 0x0200) // protocol assignments, Teredo among them
        && !(s[0] == 0x2001 && s[1] == 0x0db8)
        && s[0] != 0x2002 // 6to4, which carries an IPv4 address
        && !(s[0] == 0x3fff && s[1] < 0x1000)
}

/// Resolves names itself and hands on only what may be connected to, so a second answer can't slip past the check.
struct Public;

impl Resolve for Public {
    fn resolve(&self, name: Name) -> Resolving {
        Box::pin(async move {
            let found: Vec<SocketAddr> = tokio::net::lookup_host((name.as_str(), 0)).await?.collect();
            // One address in the local network is enough to leave the name alone.
            if found.is_empty() || !found.iter().all(|a| public(a.ip())) {
                return Err("not a public address".into());
            }
            Ok(Box::new(found.into_iter()) as Addrs)
        })
    }
}

/// The name under which a picture from another site is kept, and nothing for an address that is not gone to.
pub fn id(vault: &Vault, address: &str) -> Option<String> {
    let url = Url::parse(address).ok().filter(allowed)?;
    Some(format!("web-{}", vault.hidden_name(url.as_str()).ok()?))
}

/// The client for other sites, and when its latest requests went out.
pub(crate) struct Web {
    client: reqwest::Client,
    sent: VecDeque<Instant>,
}

impl Web {
    pub(crate) fn new() -> Self {
        // No cookies (the feature is not built in), no referrer, and no proxy, which would resolve names by itself.
        let client = reqwest::Client::builder()
            .dns_resolver(Arc::new(Public))
            .redirect(reqwest::redirect::Policy::none())
            .referer(false)
            .no_proxy()
            .user_agent("RocketOxide")
            .connect_timeout(Duration::from_secs(10))
            .timeout(Duration::from_secs(30))
            .build()
            .unwrap_or_default();
        Self { client, sent: VecDeque::new() }
    }

    /// Counts a request, unless there were too many in the last minute.
    pub(crate) fn may_start(&mut self, now: Instant) -> bool {
        while self.sent.front().is_some_and(|t| now.duration_since(*t) >= Duration::from_secs(60)) {
            self.sent.pop_front();
        }
        let may = self.sent.len() < PER_MINUTE;
        if may {
            self.sent.push_back(now);
        }
        may
    }

    pub(crate) fn client(&self) -> reqwest::Client {
        self.client.clone()
    }
}

/// A whole picture, ready to be stored. Anything wrong with it means there is none.
pub(crate) async fn fetch(client: reqwest::Client, address: String) -> Option<Vec<u8>> {
    let mut url = Url::parse(&address).ok()?;
    for _ in 0..=REDIRECTS {
        if !allowed(&url) {
            return None;
        }
        let mut answer = client.get(url.clone()).send().await.ok()?;
        if answer.status().is_redirection() {
            url = url.join(answer.headers().get(LOCATION)?.to_str().ok()?).ok()?;
            continue;
        }
        let large = |n: u64| n > PICTURE_BYTES as u64;
        if !answer.status().is_success() || answer.headers().get(CONTENT_LENGTH).and_then(|n| n.to_str().ok()?.parse().ok()).is_some_and(large) {
            return None;
        }
        let mut bytes = Vec::new();
        while let Some(chunk) = answer.chunk().await.ok()? {
            bytes.extend_from_slice(&chunk);
            if large(bytes.len() as u64) || bytes.len() >= 12 && !looks_like_picture(&bytes) {
                return None;
            }
        }
        check_picture(&bytes).ok()?;
        return fitting(bytes);
    }
    None
}

/// An animation that would take too much memory is cut down to its first picture, or given up where that can't be done.
fn fitting(mut bytes: Vec<u8>) -> Option<Vec<u8>> {
    let size = imagesize::blob_size(&bytes).ok()?;
    let (frames, first) = if bytes.starts_with(b"GIF") { gif_frames(&bytes) } else { (webp_frames(&bytes), None) };
    // A tiny picture still costs something for every frame.
    if frames <= 1 || frames.saturating_mul(size.width.saturating_mul(size.height).max(4096)).saturating_mul(4) <= ANIMATION {
        return Some(bytes);
    }
    bytes.truncate(first?);
    bytes.push(0x3b);
    Some(bytes)
}

/// How many pictures a GIF holds, and where the first one ends.
fn gif_frames(gif: &[u8]) -> (usize, Option<usize>) {
    let table = |flags: u8| if flags & 0x80 != 0 { 3 << ((flags & 7) + 1) } else { 0 };
    // Past a chain of blocks, each led by its length, up to the empty one.
    let skip = |mut at: usize| loop {
        match *gif.get(at)? {
            0 => return Some(at + 1),
            n => at += 1 + n as usize,
        }
    };
    let (mut frames, mut first) = (0, None);
    let Some(&flags) = gif.get(10) else { return (0, None) };
    let mut at = 13 + table(flags);
    loop {
        let next = match gif.get(at) {
            Some(0x21) => skip(at + 2),
            Some(0x2c) => gif.get(at + 9).and_then(|&flags| skip(at + 10 + table(flags) + 1)).inspect(|&end| {
                frames += 1;
                first.get_or_insert(end);
            }),
            _ => None,
        };
        match next {
            Some(next) => at = next,
            None => return (frames, first),
        }
    }
}

fn webp_frames(webp: &[u8]) -> usize {
    if webp.get(8..12) != Some(b"WEBP") {
        return 0;
    }
    let (mut at, mut frames) = (12_usize, 0);
    while let Some(head) = webp.get(at..at.saturating_add(8)) {
        frames += usize::from(&head[..4] == b"ANMF");
        let length = u32::from_le_bytes([head[4], head[5], head[6], head[7]]) as usize;
        at = at.saturating_add(8).saturating_add(length).saturating_add(length & 1);
    }
    frames
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_addresses_out_on_the_internet_are_public() {
        for yes in ["8.8.8.8", "93.184.216.34", "100.63.0.1", "100.128.0.1", "172.32.0.1", "2a00:1450:4001::200e", "2606:4700::1"] {
            assert!(public(yes.parse().unwrap()), "{yes}");
        }
        for no in ["0.0.0.0", "0.1.2.3", "127.0.0.1", "127.9.9.9", "10.0.0.1", "172.16.0.1", "172.31.255.255", "192.168.1.1", "169.254.169.254", "100.64.0.1", "100.127.255.255",
            "224.0.0.1", "240.0.0.1", "255.255.255.255", "192.0.0.8", "192.0.2.1", "198.18.0.1", "198.51.100.1", "203.0.113.1", "192.88.99.1",
            "::", "::1", "::ffff:127.0.0.1", "::ffff:8.8.8.8", "::127.0.0.1", "64:ff9b::a00:1", "fe80::1", "fc00::1", "fd12:3456::1", "ff02::1", "2001::1", "2001:db8::1", "2002:7f00:1::1", "3fff::1", "100::1"] {
            assert!(!public(no.parse().unwrap()), "{no}");
        }
    }

    #[test]
    fn only_plain_addresses_of_other_sites_are_gone_to() {
        let may = |a: &str| Url::parse(a).is_ok_and(|u| allowed(&u));
        for yes in ["https://media.giphy.com/a.gif", "https://example.com:443/x?y=1", "https://8.8.8.8/a.png", "https://[2606:4700::1]/a.png"] {
            assert!(may(yes), "{yes}");
        }
        for no in ["http://example.com/a.png", "https://example.com:8443/a.png", "https://user@example.com/a", "https://user:pw@example.com/a",
            "https://localhost/a", "https://LOCALHOST./a", "https://intranet/a", "https://intranet./a", "https://printer.local/a", "https://x.localhost/a", "https://db.internal/a", "https://nas.lan/a",
            "https://127.0.0.1/a", "https://2130706433/a", "https://0x7f.1/a", "https://017700000001/a", "https://192.168.0.1/a", "https://[::1]/a", "https://[::ffff:10.0.0.1]/a", "https://169.254.169.254/latest",
            "file:///c:/x.png", "data:image/png;base64,AAAA", "ftp://example.com/a", "//example.com/a", "a.png"] {
            assert!(!may(no), "{no}");
        }
    }

    #[tokio::test]
    async fn a_name_that_leads_to_this_pc_is_not_resolved() {
        let name: Name = "localhost".parse().unwrap();
        assert!(Public.resolve(name).await.is_err());
    }

    #[test]
    fn thirty_requests_a_minute_at_most() {
        let (mut web, start) = (Web::new(), Instant::now());
        assert!((0..PER_MINUTE).all(|i| web.may_start(start + Duration::from_secs(i as u64))));
        assert!(!web.may_start(start + Duration::from_secs(59)));
        assert!(web.may_start(start + Duration::from_secs(60)) && !web.may_start(start + Duration::from_secs(60)));
    }

    /// A GIF of this size with so many frames, each of them empty.
    fn gif(side: u16, frames: usize) -> Vec<u8> {
        let mut all = [&b"GIF89a"[..], &side.to_le_bytes(), &side.to_le_bytes(), &[0x80, 0, 0], &[0; 6]].concat();
        all.extend([0x21, 0xff, 3, b'a', b'b', b'c', 0]);
        for _ in 0..frames {
            all.extend([0x21, 0xf9, 4, 0, 10, 0, 0, 0, 0x2c, 0, 0, 0, 0, 1, 0, 1, 0, 0, 2, 2, 0x44, 1, 0]);
        }
        all.push(0x3b);
        all
    }

    #[test]
    fn a_large_animation_is_cut_down_to_a_still_picture() {
        assert_eq!(gif_frames(&gif(100, 3)).0, 3);
        assert_eq!(fitting(gif(400, 90)), Some(gif(400, 90)), "57 MB");
        assert_eq!(fitting(gif(400, 100)), Some(gif(400, 1)), "64 MB");
        assert_eq!(fitting(gif(1, 5000)), Some(gif(1, 1)), "many tiny frames");
        let whole = gif(400, 100);
        for cut in 0..80 {
            gif_frames(&whole[..cut]); // none of these may stop the app
        }
        let webp = |frames: usize| {
            let mut all = [&b"RIFF\0\0\0\0WEBPVP8X\x0a\0\0\0"[..], &[2, 0, 0, 0], &999u32.to_le_bytes()[..3], &999u32.to_le_bytes()[..3]].concat();
            (0..frames).for_each(|_| all.extend(b"ANMF\x01\0\0\0x\0"));
            all
        };
        assert_eq!((webp_frames(&webp(3)), fitting(webp(3)).is_some(), fitting(webp(30))), (3, true, None));
    }
}
