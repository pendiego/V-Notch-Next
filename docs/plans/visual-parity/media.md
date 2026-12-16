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
| Searching notice | 11.5 semibold, in 240 ms CubicOut, y 8 | dimmed title text | ported; shimmer gradient not ported (static `ink2`) | partial |
| Column reveal | opacity+lift 10+scale .96, 420 ms ExpOut(6); calendar fades 250 ms ExpIn(4) | none | `slot-alpha` fade + reveal motions | done |
| Lyrics blur bg | `LyricsBlurBackground`, radial mask .75/.6, opacity .55 | footprint/mask existed, unused | drawn as third backdrop layer | done |
| Word karaoke | `KaraokeLyricsPresenter` | none | missing feature, needs per-word brush in Slint (clip-revealed overlay text) | open |
| Edge fade mask during line slide | `CreateLyricsLayerFadeMask` | none | open (needs Slint opacity mask) | open |
| Spotify Canvas video | `LyricsCanvasBackground` + MediaElement x2 | none | missing feature, needs backend: Canvas fetch + video decode into `Image` frames | open |
| Notch widens with lyrics | `SyncExpandedMediaWidth` | no | shell-motion/size tiers area | open |
| Artwork/typography/bar/transport/volume | board numbers | already ported | no change | n/a |

Snapshot: `VNOTCH_MEDIA_SAMPLE=1 VNOTCH_MEDIA_LYRICS=1 vnotch.exe --snapshot-window notch out.png --expanded --view media`.
