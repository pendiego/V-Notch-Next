//! The site behind a browser's web notification. Chromium browsers write the sender's origin as the toast's
//! attribution line (`web.whatsapp.com`), after the title and the message.

use crate::media::platform::is_browser_app;

/// The site origin (`https://host`) when `app_id` is a browser and the last of at least three lines is a bare public
/// host or an HTTPS URL without a port.
#[must_use]
pub fn browser_site(app_id: &str, lines: &[String]) -> Option<String> {
    if lines.len() < 3 || !is_browser_app(app_id) {
        return None;
    }
    host_origin(lines.last()?)
}

fn host_origin(line: &str) -> Option<String> {
    let line = line.trim();
    let authority = if let Some(rest) = line.strip_prefix("https://") {
        rest
    } else if line.contains("://") {
        return None;
    } else {
        line
    };
    let host = authority.split(['/', '?', '#']).next()?.trim();
    if host.contains([':', '@', ' ']) {
        return None;
    }
    let host = host.to_ascii_lowercase();
    let labels: Vec<&str> = host.split('.').collect();
    let valid = labels.len() >= 2
        && labels.iter().all(|label| {
            !label.is_empty()
                && !label.starts_with('-')
                && !label.ends_with('-')
                && label.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
        })
        && labels
            .last()
            .is_some_and(|tld| tld.chars().all(|c| c.is_ascii_alphabetic()))
        && !labels
            .iter()
            .all(|label| label.chars().all(|c| c.is_ascii_digit()))
        && !["localhost", "local", "lan", "internal", "home.arpa"]
            .iter()
            .any(|suffix| host == *suffix || host.ends_with(&format!(".{suffix}")));
    valid.then(|| format!("https://{host}"))
}

#[cfg(test)]
mod tests {
    use super::browser_site;

    fn lines(texts: &[&str]) -> Vec<String> {
        texts.iter().map(|&text| text.to_owned()).collect()
    }

    #[test]
    fn reads_the_attribution_host_of_a_browser_toast() {
        let toast = lines(&["Maria", "Oi, tudo bem?", "web.whatsapp.com"]);
        assert_eq!(
            browser_site("Brave.ABCDEF", &toast),
            Some("https://web.whatsapp.com".to_owned())
        );
    }

    #[test]
    fn reads_an_https_attribution_url() {
        let toast = lines(&["Build", "Done", "https://Web.Example.com/app"]);
        assert_eq!(
            browser_site("MSEdge", &toast),
            Some("https://web.example.com".to_owned())
        );
    }

    #[test]
    fn rejects_http_ports_private_hosts_and_ips() {
        for line in [
            "http://web.example.com",
            "web.example.com:8080",
            "localhost",
            "app.localhost",
            "router.local",
            "printer.lan",
            "service.internal",
            "box.home.arpa",
            "192.168.1.1",
            "127.0.0.1",
            "10.0.0.1",
        ] {
            let toast = lines(&["Build", "Done", line]);
            assert_eq!(browser_site("MSEdge", &toast), None, "{line}");
        }
    }

    #[test]
    fn ignores_text_lines_and_short_toasts() {
        let sentence = lines(&["Maria", "Oi", "see you at 5.30"]);
        assert_eq!(browser_site("Chrome", &sentence), None);
        let message_only = lines(&["Maria", "google.com"]);
        assert_eq!(browser_site("Chrome", &message_only), None);
    }

    #[test]
    fn ignores_apps_that_are_not_browsers() {
        let toast = lines(&["Maria", "Oi", "web.whatsapp.com"]);
        assert_eq!(browser_site("5319275A.WhatsAppDesktop", &toast), None);
    }
}
