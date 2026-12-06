//! Track identity and display rules of the C# `MediaDisplayController`: when a metadata update is a new track,
//! which source label is shown, and the artist line shown for a track.

/// Remembers what the page shows between updates, so artist-only corrections and browser source flicker do
/// not count as a new track.
#[derive(Debug, Default)]
pub struct TrackTracker {
    /// `"{title}|{artist}"` of the track on screen; empty when nothing is shown.
    shown: String,
    /// Source label shown last.
    source: String,
}

/// What one metadata update means for the display.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DisplayUpdate {
    /// The update shows a different track than before.
    pub is_new_track: bool,
    /// The source label to show (stabilized across browser flicker).
    pub source: String,
}

/// The metadata of one update.
#[derive(Debug, Clone, Copy)]
pub struct TrackText<'a> {
    /// Track title, empty when none is published.
    pub title: &'a str,
    /// Artist.
    pub artist: &'a str,
    /// Source label the engine classified (`Spotify`, `Browser`, …).
    pub source: &'a str,
}

impl TrackTracker {
    /// Applies one metadata update. `is_browser` tells whether a source label is the generic browser one.
    pub fn update(
        &mut self,
        text: TrackText<'_>,
        is_browser: impl Fn(&str) -> bool,
    ) -> DisplayUpdate {
        let TrackText {
            title,
            artist,
            source,
        } = text;
        let has_track = !title.is_empty();
        let identity = format!("{title}|{artist}");
        let same_track = has_track && identity == self.shown;
        let incoming = if has_track { source } else { "" };
        let rendered = if same_track
            && !self.source.is_empty()
            && !is_browser(&self.source)
            && (incoming.is_empty() || is_browser(incoming))
        {
            self.source.clone()
        } else {
            incoming.to_owned()
        };
        let mut is_new_track = identity != self.shown;
        if is_new_track && has_track && !self.shown.is_empty() {
            let prefix = format!("{title}|");
            if self.shown.starts_with(&prefix) {
                is_new_track = false;
            }
        }
        if has_track {
            self.shown = identity;
        }
        self.source.clone_from(&rendered);
        DisplayUpdate {
            is_new_track,
            source: rendered,
        }
    }

    /// Forgets the shown track (nothing plays any more).
    pub fn clear(&mut self) {
        self.shown.clear();
        self.source.clear();
    }
}

/// The artist line: the artist without a ` - Topic` suffix, the source label when the artist is a platform
/// name or empty, else `unknown`.
#[must_use]
pub fn artist_line(artist: &str, artist_is_platform: bool, source: &str, unknown: &str) -> String {
    if !artist.is_empty() && !artist_is_platform {
        const TOPIC: &str = " - Topic";
        let cut = artist
            .len()
            .checked_sub(TOPIC.len())
            .filter(|&at| artist.is_char_boundary(at) && artist[at..].eq_ignore_ascii_case(TOPIC));
        return cut.map_or_else(|| artist.to_owned(), |at| artist[..at].trim().to_owned());
    }
    if source.is_empty() {
        unknown.to_owned()
    } else {
        source.to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn browser(s: &str) -> bool {
        s.eq_ignore_ascii_case("Browser")
    }

    fn up(t: &mut TrackTracker, title: &str, artist: &str, source: &str) -> DisplayUpdate {
        t.update(
            TrackText {
                title,
                artist,
                source,
            },
            browser,
        )
    }

    #[test]
    fn first_track_and_changes_are_new() {
        let mut t = TrackTracker::default();
        assert!(up(&mut t, "A", "X", "Spotify").is_new_track);
        assert!(!up(&mut t, "A", "X", "Spotify").is_new_track);
        assert!(up(&mut t, "B", "X", "Spotify").is_new_track);
    }

    #[test]
    fn artist_correction_of_same_title_is_not_new() {
        let mut t = TrackTracker::default();
        up(&mut t, "Song", "", "YouTube");
        assert!(!up(&mut t, "Song", "Band", "YouTube").is_new_track);
        assert!(!up(&mut t, "Song", "Band", "YouTube").is_new_track);
    }

    #[test]
    fn browser_flicker_keeps_the_specific_source() {
        let mut t = TrackTracker::default();
        up(&mut t, "Song", "Band", "YouTube");
        assert_eq!(up(&mut t, "Song", "Band", "Browser").source, "YouTube");
        assert_eq!(up(&mut t, "Song", "Band", "").source, "YouTube");
        assert_eq!(up(&mut t, "Other", "Band", "Browser").source, "Browser");
    }

    #[test]
    fn clearing_makes_the_next_track_new() {
        let mut t = TrackTracker::default();
        up(&mut t, "Song", "Band", "Spotify");
        assert!(up(&mut t, "", "", "").is_new_track);
        t.clear();
        assert!(up(&mut t, "Song", "Band", "Spotify").is_new_track);
    }

    #[test]
    fn artist_line_rules() {
        assert_eq!(artist_line("Band - Topic", false, "YouTube", "?"), "Band");
        assert_eq!(artist_line("Band", false, "YouTube", "?"), "Band");
        assert_eq!(artist_line("YouTube", true, "YouTube", "?"), "YouTube");
        assert_eq!(artist_line("", false, "", "?"), "?");
        assert_eq!(artist_line("", false, "Browser", "?"), "Browser");
    }
}
