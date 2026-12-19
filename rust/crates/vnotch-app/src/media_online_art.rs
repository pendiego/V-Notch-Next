//! Cover lookup for browser tracks whose player gives no thumbnail: the `YouTube` thumbnail of the playing video.
//! The caller decides whether the network may be used (`privacy.onlineArtwork`, not local-only).

use std::time::Duration;

use reqwest::blocking::Client;
use vnotch_core::media::youtube::{extract_youtube_video_id, is_valid_video_id};

const TIMEOUT: Duration = Duration::from_secs(8);
/// Timeout for the direct thumbnail fetch of a known video id, tried before the SMTC thumbnail.
const QUICK_TIMEOUT: Duration = Duration::from_secs(2);
const MAX_BYTES: u64 = 4 * 1024 * 1024;
const USER_AGENT: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) VNotch";

/// Thumbnail bytes for a known `video_id`, with the short timeout of the priority path.
pub fn fetch_video(video_id: &str) -> Option<Vec<u8>> {
    if !is_valid_video_id(video_id) {
        return None;
    }
    thumbnail(&client(QUICK_TIMEOUT)?, video_id)
}

/// Thumbnail bytes for the track: by `video_id` when known (or found in `title`), else by searching the cleaned title.
pub fn fetch(video_id: &str, title: &str, artist: &str) -> Option<Vec<u8>> {
    let client = client(TIMEOUT)?;
    let id = if is_valid_video_id(video_id) {
        video_id.to_owned()
    } else {
        extract_youtube_video_id(title).or_else(|| search_video_id(&client, title, artist))?
    };
    thumbnail(&client, &id)
}

fn client(timeout: Duration) -> Option<Client> {
    Client::builder()
        .timeout(timeout)
        .user_agent(USER_AGENT)
        .build()
        .ok()
}

fn thumbnail(client: &Client, id: &str) -> Option<Vec<u8>> {
    let url = format!("https://i.ytimg.com/vi/{id}/hqdefault.jpg");
    let response = client.get(url).send().ok()?.error_for_status().ok()?;
    if response.content_length().is_some_and(|n| n > MAX_BYTES) {
        return None;
    }
    response.bytes().ok().map(|b| b.to_vec())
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
}
