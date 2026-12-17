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
| Word karaoke | `KaraokeLyricsPresenter.cs`: per word a gradient brush, sung opaque / pending alpha 100, soft head 28 % of the word (head stop `-.28 + 1.28 p`, tail `1.28 p`), linear progress; line slide starts at y 6 with word timings, out -6 over 180 ms, in 220 ms, no delay (Lyrics.cs:1075-1125); lookups ask `findWordTiming: true` | none; request sent `false` | `findWordTiming` true; `media/karaoke.rs` wraps the line with DirectWrite advances, each row is one `Text` with a six-stop gradient (opaque, active word's soft head from core `karaoke_soft_alpha`, pending 100/255); `lyrics.rs` uses the word-timing slide numbers | done |
| Edge fade mask during line slide | `CreateLyricsLayerFadeMask` (Lyrics.cs:1188): vertical alpha mask 0→1 at 8 %, 1→0 at 92 % | none | Slint has no opacity mask: notch-black gradient strips (10 DIP) over top/bottom of the clip box, alpha = slide distance / 14 | done (approximation) |
| Spotify Canvas video | `LyricsCanvasBackground` (xaml 2480: margins -60,-20,-20,-30, radial mask .75/.6 r .55/.6 stops EE/AA/44/00 at 0/.35/.7/.98) + two `MediaElement`s (`SpotifyCanvasPresenter.cs`: pre-roll `min(520 ms, 45 %)` before the end, 150 ms hidden, 220 ms SineInOut crossfade, swap; brightness overlay `1 - clamp(b, .2, 1)`; fade in 520 CubicOut, out 240 QuadIn; blur fallback out 480 CubicInOut, back 350 ExpOut(4)) | none | `media_canvas.rs` (lookup via `SpotifyCanvasHost`, 16 MiB download into `canvas_cache`), `pages/media/canvas.rs` (MF decoder thread, two readers, composed bitmap with mask + brightness baked), `canvas` layer in `media.slint` | done |
| Notch widens with lyrics | `SyncExpandedMediaWidth` -> `compute_expanded_width`: 480, or 328 with `ExpandedWidget = none` while no lyrics show | page was always 480 | `Media::size` takes the width from core `compute_expanded_width` (the "No widget" choice of the Expanded widget row already exists, all locales); the shell re-tweens the panel when the lyrics column turns on or off | done |
| Thumbnail morph | `AnimateThumbnailExpandOverlay` / `AnimateThumbnailCollapseOverlay`: overlay 22 -> cover, translate + size on `_easeThumbSpring`, 500 ms, radius 6 -> 14 on ExpOut6; cover and compact thumbnail hidden until the flight lands; only Compact -> Media with a decoded thumbnail and motion on (Animation.cs:630, 1678) | none | `notch_ui/thumb_morph.rs` timeline, `PillBridge.morph-*` overlay in `shell.slint` (clipped to the notch), `MediaBridge.cover-hold` hides the cover while it flies, pill thumbnail hidden while the collapse lands. Endpoints use our boxes (25 DIP thumb r 7, 92 DIP cover r 18) so the hand-off does not pop | done |
| Artwork/typography/bar/transport/volume | board numbers | already ported | no change | n/a |

Snapshot: `VNOTCH_MEDIA_SAMPLE=1 VNOTCH_MEDIA_LYRICS=1 vnotch.exe --snapshot-window notch out.png --expanded --view media`.

## Spotify Canvas: how it is built

Same flow as the C# build, gated the same way (`NetworkPrivacy.Allows(Canvas)` = `AllowOnlineCanvas` + `EnableSpotifyCanvas`
+ consent, with the Spotify lyrics on; brightness `SpotifyCanvasBrightness`).

- Lookup (`src/media_canvas.rs`, media worker): `CanvasCoordinator` beside `LyricsCoordinator`. While the Media page is open
  and a Spotify track (not an ad) is on screen it submits `SpotifyCanvasHost::fetch_async`; the host resolves the Canvas,
  downloads the `.mp4` capped at 16 MiB (`MAX_CANVAS_VIDEO_BYTES`) into `%APPDATA%\V-Notch\canvas_cache` (the folder the
  settings' clear-cache already empties) and answers `CanvasCompleted` on the media queue. Only a local `.mp4` is played;
  the host's remote-URL fallback (download failed) counts as no Canvas. `MediaState.canvas` carries the file.
- Playback (`src/notch_ui/pages/media/canvas.rs`, page): a `vn-canvas` thread per file+box decodes with Media Foundation
  (`pages/media/canvas_video.rs`, moved from `vnotch-ffi` where nothing used it; RGB32 scaled near the box, with `duration()` and `rewind()`), composes each frame into the
  box (cover crop, the xaml radial mask, the brightness overlay, premultiplied) and hands it to the page. The loop is the
  presenter's two-player swap with its numbers. Paused playback keeps its frame. The thread runs only while the page shows
  the lyrics column; folding the notch or leaving the page stops it (`hide`). A decode failure restores the blurred cover.
- Page: `canvas`/`canvas-box`/`canvas-alpha` drawn over the dim, under the lyrics; `lyric-bg-mix` fades the blurred cover.

Snapshot: `VNOTCH_MEDIA_SAMPLE=1 VNOTCH_MEDIA_LYRICS=1 VNOTCH_MEDIA_CANVAS=<mp4> vnotch.exe --snapshot-window notch out.png --expanded --view media`.
Decode proof: `VNOTCH_CANVAS_SAMPLE=<mp4> VNOTCH_CANVAS_OUT=<dir> <vnotch test exe> canvas_smoke --ignored --nocapture`.
- Settings: "Spotify Canvas" (experimental badge) under Advanced after the lyrics provider list, with the "Canvas brightness"
  slider (20-100 %) as its child, and "Spotify Canvas (experimental)" in Privacy → Network after subtitles. Switching on asks
  the C# opt-in notice (title + hint + Spotify user-guidelines link); accepting sets `EnableSpotifyCanvas`,
  `AllowOnlineCanvas` and `SpotifyCanvasConsentVersion = 1` together, switching off revokes all three (`TryEnable`/`Revoke`).
  The hint text is rewritten for our pipeline (the original's "canvasdownloader.com, no video files saved" is not true here).
