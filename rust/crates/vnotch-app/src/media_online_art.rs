//! Cover lookup for browser tracks: the `YouTube` thumbnail of the playing video, or the cover the playing page names.
//! The caller decides whether the network may be used (`privacy.onlineArtwork`, not local-only).

use std::io::Read;
use std::net::{IpAddr, ToSocketAddrs};
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use reqwest::blocking::Client;
use reqwest::dns::{Addrs, Name, Resolve, Resolving};
use reqwest::redirect::Policy;
use vnotch_core::lyrics::decode_html_entities;
use vnotch_core::media::platform::is_public_https;
use vnotch_core::media::youtube::{extract_youtube_video_id, is_valid_video_id};

const TIMEOUT: Duration = Duration::from_secs(8);
const KNOWN_VIDEO_TIMEOUT: Duration = Duration::from_secs(2);
const MAX_BYTES: u64 = 4 * 1024 * 1024;
const USER_AGENT: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) VNotch";
const PAGE_TIMEOUT: Duration = Duration::from_secs(5);
/// Part of a page read to find its cover: the `<meta>` tags sit in the head.
const MAX_PAGE_BYTES: u64 = 256 * 1024;
/// Twitch names its own logo until it has rendered a channel page, about a second after the first request.
const TWITCH_PLACEHOLDER: &str = "/ttv-static-metadata/";
const PLACEHOLDER_ATTEMPTS: u32 = 4;
const PLACEHOLDER_RETRY: Duration = Duration::from_millis(700);

pub fn fetch_video(video_id: &str) -> Option<Vec<u8>> {
    if !is_valid_video_id(video_id) {
        return None;
    }
    image(&client(KNOWN_VIDEO_TIMEOUT)?, &youtube_thumbnail(video_id))
}

/// Thumbnail bytes for the track: by `video_id` when known (or found in `title`), else by searching the cleaned title.
pub fn fetch(video_id: &str, title: &str, artist: &str) -> Option<Vec<u8>> {
    let client = client(TIMEOUT)?;
    let id = if is_valid_video_id(video_id) {
        video_id.to_owned()
    } else {
        extract_youtube_video_id(title).or_else(|| search_video_id(&client, title, artist))?
    };
    image(&client, &youtube_thumbnail(&id))
}

pub fn has_channel_path(page: &str) -> bool {
    page.strip_prefix("https://")
        .and_then(|rest| rest.split_once('/'))
        .is_some_and(|(host, path)| {
            matches!(
                host,
                "twitch.tv" | "www.twitch.tv" | "kick.com" | "www.kick.com"
            ) && !path.trim_end_matches('/').contains('/')
        })
}

/// The cover `page` names for link previews; on a Twitch or Kick channel, the channel picture.
pub fn fetch_page(page: &str) -> Option<Vec<u8>> {
    let client = page_client()?;
    for attempt in 0..PLACEHOLDER_ATTEMPTS {
        if attempt > 0 {
            thread::sleep(PLACEHOLDER_RETRY);
        }
        let cover = cover_url(&client, page)?;
        if !cover.path().starts_with(TWITCH_PLACEHOLDER) {
            return image(&client, cover.as_str());
        }
    }
    None
}

fn client(timeout: Duration) -> Option<Client> {
    Client::builder()
        .timeout(timeout)
        .user_agent(USER_AGENT)
        .build()
        .ok()
}

// shortcut: no proxy, because a proxy resolves names itself and skips `PublicDns`; proxy-only networks get no page
// cover. Upgrade to a proxy that enforces the same filter if such a user reports it.
fn page_client() -> Option<Client> {
    Client::builder()
        .timeout(PAGE_TIMEOUT)
        .user_agent(USER_AGENT)
        .redirect(Policy::custom(|attempt| {
            if attempt.previous().len() < 5 && is_public_https(attempt.url().as_str()) {
                attempt.follow()
            } else {
                attempt.error("redirect refused")
            }
        }))
        .dns_resolver(Arc::new(PublicDns))
        .no_proxy()
        .build()
        .ok()
}

struct PublicDns;

impl Resolve for PublicDns {
    fn resolve(&self, name: Name) -> Resolving {
        let found = (name.as_str(), 0)
            .to_socket_addrs()
            .map(|addrs| {
                let public: Vec<_> = addrs.filter(|a| is_public_ip(a.ip())).collect();
                Box::new(public.into_iter()) as Addrs
            })
            .map_err(Into::into);
        Box::pin(std::future::ready(found))
    }
}

fn is_public_ip(ip: IpAddr) -> bool {
    match ip.to_canonical() {
        IpAddr::V4(v4) => {
            let [a, b, ..] = v4.octets();
            !(v4.is_private()
                || v4.is_loopback()
                || v4.is_link_local()
                || v4.is_multicast()
                || a == 0
                || a >= 240
                // Carrier-grade NAT, which Tailscale also uses.
                || (a == 100 && (64..128).contains(&b)))
        }
        IpAddr::V6(v6) => {
            !(v6.is_loopback()
                || v6.is_unspecified()
                || v6.is_multicast()
                || v6.is_unique_local()
                || v6.is_unicast_link_local())
        }
    }
}

fn youtube_thumbnail(id: &str) -> String {
    format!("https://i.ytimg.com/vi/{id}/hqdefault.jpg")
}

fn image(client: &Client, url: &str) -> Option<Vec<u8>> {
    let response = client.get(url).send().ok()?.error_for_status().ok()?;
    let mut bytes = Vec::new();
    response.take(MAX_BYTES + 1).read_to_end(&mut bytes).ok()?;
    (bytes.len() as u64 <= MAX_BYTES).then_some(bytes)
}

fn cover_url(client: &Client, page: &str) -> Option<reqwest::Url> {
    let response = client.get(page).send().ok()?.error_for_status().ok()?;
    let base = response.url().clone();
    let mut head = Vec::new();
    response.take(MAX_PAGE_BYTES).read_to_end(&mut head).ok()?;
    let cover = base
        .join(&meta_image(&String::from_utf8_lossy(&head))?)
        .ok()?;
    is_public_https(cover.as_str()).then_some(cover)
}

/// The `og:image` of a page, else its `twitter:image`.
fn meta_image(html: &str) -> Option<String> {
    ["og:image", "twitter:image"]
        .into_iter()
        .find_map(|wanted| {
            html.split("<meta").skip(1).find_map(|rest| {
                let tag = rest.split('>').next()?;
                let name = attribute(tag, "property").or_else(|| attribute(tag, "name"))?;
                let content = attribute(tag, "content")?.trim();
                (name == wanted && !content.is_empty()).then(|| decode_html_entities(content))
            })
        })
}

/// The quoted value of `name` in a tag.
fn attribute<'a>(tag: &'a str, name: &str) -> Option<&'a str> {
    tag.match_indices(name).find_map(|(at, _)| {
        let value = tag[at + name.len()..].strip_prefix('=')?;
        let quote = value.chars().next().filter(|c| matches!(c, '"' | '\''))?;
        tag[..at].ends_with(char::is_whitespace).then_some(())?;
        value[1..].split(quote).next()
    })
}

fn search_video_id(client: &Client, title: &str, artist: &str) -> Option<String> {
    let mut query = clean_title(title);
    if query.is_empty() {
        return None;
    }
    if !artist.is_empty() && !query.to_lowercase().contains(&artist.to_lowercase()) {
        query = format!("{query} {artist}");
    }
    let mut url = reqwest::Url::parse("https://www.youtube.com/results").ok()?;
    url.query_pairs_mut().append_pair("search_query", &query);
    let page = client
        .get(url)
        .send()
        .ok()?
        .error_for_status()
        .ok()?
        .text()
        .ok()?;
    first_video_id(&page)
}

/// The first `"videoId":"<11 chars>"` of a results page.
fn first_video_id(page: &str) -> Option<String> {
    page.split("\"videoId\":\"")
        .skip(1)
        .filter_map(|rest| rest.get(..11))
        .find(|id| is_valid_video_id(id))
        .map(str::to_owned)
}

/// The title without the `- YouTube` suffix and without `[...]`/`【...】` noise. A `| Channel` tail is kept
/// out of the search too, since the channel is not part of the video title.
fn clean_title(title: &str) -> String {
    let mut out = String::with_capacity(title.len());
    let mut depth = 0_u32;
    for c in title.chars() {
        match c {
            '[' | '【' => depth += 1,
            ']' | '】' => depth = depth.saturating_sub(1),
            _ if depth == 0 => out.push(c),
            _ => {}
        }
    }
    let out = out.trim().trim_end_matches("- YouTube").trim_end();
    out.rsplit_once(" | ").map_or(out, |(head, _)| head).trim().to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn title_noise_is_stripped() {
        assert_eq!(clean_title("Foo (Jujutsu Kaisen) | Neko"), "Foo (Jujutsu Kaisen)");
        assert_eq!(clean_title("[MV] Bar 【HD】 - YouTube"), "Bar");
    }

    #[test]
    fn first_id_of_results_page() {
        let page = r#"x"videoId":"short" y "videoId":"dQw4w9WgXcQ","a":1"#;
        assert_eq!(first_video_id(page).as_deref(), Some("dQw4w9WgXcQ"));
    }

    #[test]
    fn page_cover_comes_from_the_preview_meta_tags() {
        let cases = [
            (
                r#"<meta content="https://a/1.png" property="og:image"/>"#,
                Some("https://a/1.png"),
            ),
            (
                "<meta property='og:image' content='https://a/2.png?x=1&amp;y=2'>",
                Some("https://a/2.png?x=1&y=2"),
            ),
            (
                r#"<meta name="twitter:image" content="https://a/t.png"><meta property="og:image:alt" content="Gaules"><meta property="og:image" content="https://a/o.png">"#,
                Some("https://a/o.png"),
            ),
            (
                r#"<meta name="twitter:image" content="https://a/t.png">"#,
                Some("https://a/t.png"),
            ),
            (r#"<meta property="og:title" content="x">"#, None),
        ];
        for (html, cover) in cases {
            assert_eq!(meta_image(html).as_deref(), cover, "{html}");
        }
    }

    #[test]
    fn private_addresses_are_not_public() {
        for ip in ["127.0.0.1", "10.0.0.1", "192.168.1.1", "169.254.1.1", "100.110.154.50", "::1", "fd00::1", "fe80::1", "::ffff:192.168.0.1"] {
            assert!(!is_public_ip(ip.parse().unwrap()), "{ip}");
        }
        assert!(is_public_ip("1.1.1.1".parse().unwrap()));
        assert!(is_public_ip("2606:4700::1111".parse().unwrap()));
    }

    #[test]
    fn only_twitch_and_kick_channels_are_channel_pages() {
        assert!(has_channel_path("https://twitch.tv/eskimozin"));
        assert!(has_channel_path("https://kick.com/gaules/"));
        for page in [
            "https://www.twitch.tv/videos/1",
            "https://kick.com/gaules/videos/u",
            "https://vimeo.com/1",
        ] {
            assert!(!has_channel_path(page), "{page}");
        }
    }
}
