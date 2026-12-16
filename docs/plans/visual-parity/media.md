# Media page parity

Reference: `Windows/MainWindow.xaml` (MediaBackground*, LyricsBlurBackground, LyricsCanvasBackground, LyricsWidget),
`MainWindow.Lyrics.cs`, `MainWindow.AnimationHelpers.cs`. The cover, title/artist rows, bar, transport and volume were
already ported with the C# board's numbers (`media.slint`, `widgets/media_*`); the gaps were all on the right.

| element | original | ours before | action | status |
|---|---|---|---|---|
| Lyrics location | `LyricsWidget` replaces the calendar in the right column, 130 DIP tall, padding 3,2,5,2, right-aligned (xaml 3149) | lyric line replaced the TITLE row | new `Lyrics` column in `media.slint`, title row always the track title | done |
| Lyric text | 12.5 bold, `#BFFFFFFF`, line height 18.5, max 114 | n/a | ported (line-height-factor 1.48) | done |
| Line change | out 300 ms CubicIn to y-14; in 450 ms ExpOut(5) from y+14, delay 25 ms; from search 10/75 ms, from placeholder 10/110 ms (Lyrics.cs:1035) | title row morph | `media/lyrics.rs` two layers | done |
| Gap placeholder | title 12.5 bold `#EE`, artist 10.5 semibold `#99`; in 320 ms ExpOut(5), y 6/8/10, delay 0/60/70 | none | ported (provider line omitted: not in our state) | done |
| Searching notice | 11.5 semibold, in 240 ms CubicOut, y 8 | dimmed title text | ported; shimmer: Lyrics.cs:611 gradient foreground alpha 105/245/105, stops (-.45,-.20,.05)→(1.05,1.30,1.55) over 1.6 s, looped via `animation-tick()` | done |
| Column reveal | opacity+lift 10+scale .96, 420 ms ExpOut(6); calendar fades 250 ms ExpIn(4) | none | `slot-alpha` fade + reveal motions | done |
| Lyrics blur bg | `LyricsBlurBackground`, radial mask .75/.6, opacity .55 | footprint/mask existed, unused | drawn as third backdrop layer | done |
| Word karaoke | `KaraokeLyricsPresenter.cs`: per word a gradient brush, sung opaque / pending alpha 100, soft head 28 % of the word, linear progress (`karaoke_progress`); line slide starts at y 6 when the line has words (Lyrics.cs:1080); lookups ask `findWordTiming: true` | none; request sent `false` | `findWordTiming` now true; `media/karaoke.rs` wraps the line with DirectWrite advances, each row drawn dim + bright inside a clip as wide as the sung part. Hard edge instead of the soft head; slide start stays 14 (not 6) | partial |
| Edge fade mask during line slide | `CreateLyricsLayerFadeMask` (Lyrics.cs:1188): vertical alpha mask 0→1 at 8 %, 1→0 at 92 % | none | Slint has no opacity mask: notch-black gradient strips (10 DIP) over top/bottom of the clip box, alpha = slide distance / 14 | done (approximation) |
| Spotify Canvas video | `LyricsCanvasBackground` + two `MediaElement`s (`SpotifyCanvasPresenter.cs`, 871 lines: active/standby swap for gapless loop, brightness overlay 1-brightness with brightness clamped .2..1, fade in/out) | none | missing feature, needs backend (see below) | open |
| Notch widens with lyrics | `SyncExpandedMediaWidth` | no | shell-motion/size tiers area | open |
| Artwork/typography/bar/transport/volume | board numbers | already ported | no change | n/a |

Snapshot: `VNOTCH_MEDIA_SAMPLE=1 VNOTCH_MEDIA_LYRICS=1 vnotch.exe --snapshot-window notch out.png --expanded --view media`.

## Spotify Canvas: what it needs

Original flow: `SpotifyCanvasController` -> `SpotifyCanvasService.FetchCanvasAsync(track, artist, duration)` -> Rust ABI
`vn_spotify_canvas_fetch_async` (resolves the track, builds the `EntityCanvazRequest` protobuf, authenticates with a TOTP
token, parses `EntityCanvazResponse`) -> an `https://canvaz.scdn.co/...mp4` URL (host, scheme, default port and no userinfo are
re-checked) -> `DownloadSafeHandle.DownloadAsync` (15 s, 16 MiB cap) into a memory stream -> two `MediaElement`s loop it.
Gated by `EnableSpotifyCanvas`, `AllowOnlineCanvas`, consent version and `NetworkFeature.Canvas`.

In our tree: settings fields and `LyricsConfig.{allow_online_canvas,enable_spotify_canvas,canvas_consent_accepted}` exist, and
`vnotch-core/src/media/spotify.rs` has `build_canvas_request`, `parse_canvas_response`, `generate_totp`, `is_valid_canvas_url`;
`vnotch-ffi` exports `vn_spotify_canvas_{create,destroy,fetch_async,clear_cache}`. Nothing in `vnotch-app` calls them (no
fetch path, no event type for the result), and Slint has no video element. Not implemented. Needed: (1) a `CanvasCoordinator`
beside `LyricsCoordinator` that submits the fetch job and receives the URL event, (2) the HTTPS download, (3) an H.264/MP4
decoder (Media Foundation `IMFSourceReader`, or ffmpeg) producing BGRA frames at the video's rate into `slint::Image`
(`SharedPixelBuffer`), looped with a 2-source crossfade, (4) a `canvas` image + brightness overlay layer under the lyrics.
