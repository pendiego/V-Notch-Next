# V-Notch Next - Terms of Use

**Effective date:** December 27, 2026
**Maintainer:** pendiego
**Project:** https://github.com/pendiego/V-Notch-Next
**Applies to:** the official Windows releases of V-Notch Next and the project materials in that repository, as the source tree stands on the effective date (version 0.5.1 and later changes). The open-source licenses named below always prevail over this document.

> **Important:** V-Notch Next is an independent, free and open-source project. It is not a paid or hosted service. This document does not change Apache-2.0 or any third-party license, does not remove rights that the law gives you and cannot be waived, does not give you any right to third-party content, and does not give you permission from any online service. It does not promise protection against any legal claim.

## 1. Scope and assent

These Terms cover the maintainer's official distribution channels, the optional network features of the app, the project branding and the sharing of risk, as far as applicable law allows. The setup wizard shows them before installation. If you install or use the app after you have been given this notice, you may be treated as accepting them where the law allows. Reading or using the freely licensed source code does not by itself create extra restrictions on top of the open-source license. If you do not agree, do not install the official release; your rights under the open-source license are not affected.

## 2. Open-source rights, attribution and branding

V-Notch Next is licensed under the Apache License 2.0; see [LICENSE](../LICENSE). You may use, modify, fork, redistribute and sell copies of it, in source or object form, under the conditions of that license. When you redistribute, Apache-2.0 §4 requires you to give recipients the license, to mark files you changed, to keep the legal notices of the source form and to reproduce the attributions of the [NOTICE](../NOTICE) file. These Terms do not forbid redistribution that the license allows, and they do not revoke any grant already made.

V-Notch Next is derived from V-Notch by w0otdev and contributors (https://github.com/w0otdev/V-Notch), also licensed under Apache-2.0. The upstream authors are credited as the origin of the code. They are not the maintainers of this project and are not responsible for it.

Apache-2.0 §6 gives no general trademark license, except for reasonable and customary use to describe the origin of the work. Do not claim to be the maintainer, to be an official build or to be endorsed by the maintainer. Say clearly when a build is modified. This does not stop descriptive references or any use the law permits.

V-Notch Next is not affiliated with, sponsored by or endorsed by Apple, Microsoft, Spotify, Google or YouTube, OpenAI, Anthropic, LocalSend, Slint, GitHub, Hugging Face, Intel, OpenVINO, the OBS Project or any other company or project named in the app or in the project documents. Their names, logos and brand marks belong to their owners and are used only to identify a service, a tool or an interoperability feature.

The project does not claim ownership of software, trademarks, album art, lyrics, videos, subtitles, icons, fonts or model weights that belong to others. Third-party components keep their own licenses; see [THIRD_PARTY_NOTICES](THIRD_PARTY_NOTICES.md). The Slint user-interface toolkit is used under the Slint Royalty-free Desktop, Mobile, and Web Applications License 2.0, and the project README carries the "Made with Slint" badge that this license asks for.

## 3. Functionality and what the app accesses

V-Notch Next is a Windows notch-style overlay. Depending on the features you use and your settings, it can read the media sessions of Windows and the titles and addresses of browser windows, the clipboard, screen pixels when you start a capture (for screenshots, OCR, QR scanning or colour picking), system audio, microphone audio when you trigger voice typing, Bluetooth and battery information, hardware load, notifications from other apps, calendar feeds that you add, and files you drop on it. It keeps notes, reminders and a clipboard history on your device. If the focused window refuses text from voice typing, the transcript falls back to the Windows clipboard. The [Privacy Policy](PRIVACY_POLICY.md) lists what is read, what is stored, where it goes and how to turn it off. These Terms are not consent to any optional feature or to any processing that needs separate consent under the law.

The expanded overlay can show clipboard previews, media titles and device names to anyone who can see your screen.

The expanded overlay resizes its height to fit the content of each page and folds idle items into one line, and the collapsed pill now sizes its width to what it shows. This is a local layout change; it adds no new external endpoint and no new permission (version 0.4.5).

Settings are grouped into pages, and each page opens one group at a time. This is a local layout change: it adds no data collection, network endpoint or permission.

Use the app only on devices and accounts that you are allowed to use. Take special care on shared computers and with passwords, the clipboard, the screen and browser tabs. The clipboard history can hold sensitive content that you copy. Check the settings before you rely on it, and do not capture or share other people's content without their permission. The privacy indicators (microphone, camera, screen capture) are a convenience and not a security or intrusion-detection guarantee. The app can change system settings when you ask it to, for example the Windows theme, display brightness, Wi-Fi, Bluetooth, and sleep, lock, restart or shutdown. Save your work before you use those controls. The app can also keep the computer awake, pin a focused window above others, join a new Wi-Fi network with a temporary profile without saving its password, open meeting links from calendar events, mute the default microphone from the folded pill, pause automatic background refreshes while Battery Saver is on, and read GitHub Copilot limits through the GitHub CLI.

Settings changes take effect and are saved as soon as you make them, without a separate Apply or Save step. This includes toggles that enable optional network features, third-party services or other opt-ins: once turned on, a feature starts the access or connection described in these Terms and in the Privacy Policy until you turn it off or reset the settings. Importing a settings file from another computer applies its values at once, so review what it turns on before you import it.

Notification banners can show the sending app, its icon or initials, the title and a preview of the message. If you share your screen, others may see this information.

To notice new notifications without reading the notification list every second, the app reads only the size and last write time of the Windows notification database's write-ahead log (`wpndatabase.db-wal`), never its contents. Both values are kept in memory only; this adds no new external endpoint and no new permission. It applies to the source tree after version 0.5.0.

With the notch folded, the app can also read your calendar feeds to announce the next event, move the notch to the monitor of the focused window, show Caps Lock and keyboard layout changes, count time of use from the last keyboard or mouse input for break and water reminders, and ask GitHub about your checks through the GitHub CLI you signed in to. The teleprompter keeps the script you paste in plain text on your device, can use the microphone to follow your voice (audio and recognized text are not saved), and asks Windows to leave its window out of screen captures, which is not guaranteed.

## 4. External services and content

Some features connect directly from your device to services that other parties operate. The Privacy Policy lists the exact addresses, the data sent and the default settings. Their availability, rights and rules can change without notice, and the project has no control over them. The services used by the current source tree are:

- GitHub, to check for updates, show the changelog and download releases.
- Open-Meteo and ipwho.is, for the optional weather feature. ipwho.is finds an approximate location from your IP address.
- Lyrics providers: AMLL TTML DB (hosted on GitHub), NetEase Cloud Music, Kugou, QQ Music, LRCLIB and lrc mux.
- Spotify web endpoints, to find the Spotify track that matches the song for the AMLL TTML DB lyrics lookup.
- Spotify Canvas endpoints (`open.spotify.com`, `api-partner.spotify.com`, `apic-desktop.musixmatch.com`, `spclient.wg.spotify.com`, `canvaz.scdn.co`), when Spotify Canvas is explicitly enabled, to fetch looping Canvas videos behind lyrics.
- YouTube, for subtitles (through its Innertube player interface) and for cover art of browser tracks (thumbnail images and a search results page).
- The website that is playing in your browser (for example Twitch or Kick), for its icon and the cover image its page publishes.
- Hugging Face, to download the Whisper speech models that you choose.
- OpenVINO (`storage.openvinotoolkit.org`), NuGet (`api.nuget.org`) or GitHub, to download the local voice-typing engine when you confirm installation in Settings.
- iCal calendar feeds at the addresses that you enter.
- GitHub, through the GitHub CLI (`gh`), when GitHub checks is on.

**Spotify lyrics and Canvas.** Spotify lyrics are off by default for new installs, and a settings file from an older install keeps the value it already has. Spotify Canvas is off by default and requires confirming an opt-in notice. When enabled and Spotify is playing, the app gets an anonymous Spotify Web Player access token without a Spotify account. It does this by calling the web endpoints of open.spotify.com, by reading the web player scripts, and by generating a time-based one-time password from a secret that is embedded in the app. It then searches the catalogue at api-partner.spotify.com with that token and a browser user-agent string (and, for Canvas, may query Musixmatch and Spotify Canvas endpoints to retrieve the looping video). This is not an official or documented Spotify API, and Spotify has not authorized it. Spotify's published terms limit automated access, scraping and the circumvention of technical measures, and they can change at any time. The software license, your consent and this notice do not give you permission from Spotify. Turn these features on only if you accept that use and the risk that Spotify blocks or limits it, or acts against the use. The other lyrics providers are also queried without any agreement with them, with the song title, the artist and, for some, the album and duration.

**YouTube.** Subtitles are requested from YouTube without authorization from YouTube, and cover art is fetched from public YouTube addresses. The software license gives you no right of access to YouTube or to its content. YouTube's [Terms of Service](https://www.youtube.com/static?template=terms) limit automated access. Use these features only where the way of access and the use of the content are permitted for you. Whether a use is fair use or falls under another exception depends on the law of your country and on the facts; personal or non-commercial use is not automatically permitted.

**Media and retrieved content.** Song metadata, lyrics, subtitles and cover art belong to their owners. Showing them in the app does not give you permission to copy, redistribute, change, commercially use or publicly perform them beyond what the owners and the law allow. Neither these Terms nor the open-source license authorize unlawful access to an account, the circumvention of security measures or copyright infringement. This does not reduce any lawful right of interoperability.

**Speech models and engines.** When you press download or install, the app fetches voice-typing engines and Whisper models from OpenVINO, NuGet, GitHub and Hugging Face. Each engine and model has its own license and use conditions, set by its authors; read them before you use them. Those files are not part of the project and are not licensed by it. A model file that you choose yourself is your responsibility, including its licence.

**Calendar feeds.** You are responsible for the feed addresses that you add and for the right to read those calendars. Treat a feed address like a password.

## 5. AI usage monitoring and coding-agent hooks

These features are optional and are off by default. The AI usage page runs command-line tools that you have installed yourself, as your own user, and shows the limits that they report. The tools that it can run are the Codex CLI (OpenAI), the Claude Code CLI (Anthropic), the Antigravity CLI (Google) and OMP, which may also report OpenCode Go limits (opencode.ai). V-Notch Next does not send prompts or model requests of its own and has no account with these providers; for OpenCode Go when OMP is missing or has no OpenCode Go entry, it calls the opencode.ai usage endpoint itself with the API key your OpenCode CLI saved (read from its `auth.json`, `OPENCODE_API_KEY`, or, on opencode v2, by running `opencode auth export`, sent only to opencode.ai and never stored by V-Notch Next). The tools themselves contact their providers, so the terms and policies of those providers apply to that use, and each tool may count the call against your account or limits. You alone are responsible for your accounts, your subscriptions and your compliance with the terms of those providers. Provider limits, plan names and usage figures shown by the app are a convenience copy of what the tool reports and may be late or wrong; the provider's own dashboard is the authoritative source.

If you press the buttons to install them, the app changes the configuration files of other programs on your device: the status line setting of Claude Code and the hook files of Claude Code and Codex. It makes a backup first and removes only what it added when you press Remove. The hook helper then forwards agent events (such as the agent name, the working folder and a short description of a tool call) to the app through a local server that listens on your own computer only (`127.0.0.1`). When the optional OBS status indicator or the **OBS** tab is enabled, the app connects only to your local OBS WebSocket server on `127.0.0.1`. It reads the port and password from OBS's own `obs-studio\plugin_config\obs-websocket\config.json` (or uses a port and password you typed in Settings), uses them only for that connection and does not copy or log them. The **OBS** tab reads the scene names and sends OBS the commands you click (recording, streaming, scene). The **Connect to OBS** button changes that config file only when you click it and with OBS closed: it turns the WebSocket server on, requires a password and creates one when none is saved; to undo it, turn the server off in OBS under Tools → WebSocket Server Settings. Install the hooks or enable local integrations only if you accept this. The app is not part of, and is not supported by, any of these tools.

## 6. LocalSend

The optional LocalSend feature lets you send clipboard items or files to, and receive files and text from, a phone or computer on your local network that runs LocalSend. It is on by default for new installs. While it is on, it runs in the background for the whole session: it announces your computer on the network, scans the local network for devices, and listens on TCP and UDP port 53317 so that a phone can find your computer. On that port it also serves a pairing page over plain HTTP: the LocalSend tab shows its address as a QR code, and when a phone opens the page, the app registers your computer with that phone. The pairing page and the announcements are not encrypted, and anyone on the same network can see them and see your computer's LocalSend name. The app sends the content that you choose to the device that you choose. Other devices can also send files and text to your computer. While receiving is on (the default), the app accepts such a transfer on the same port 53317, shows it in the notch and asks you first for each offer; an offer that you do not answer is declined after 120 seconds. Only if you turn on "Accept files without asking" are files saved without a question, and text messages are always asked about. Accepted files are saved in the folder that you choose (the Windows Downloads folder by default); an accepted text message stays in the memory of the app and is not written to disk. You can set an optional PIN that a sender must type first, and you can turn receiving off in the settings. File and text transfers use HTTPS with the self-signed certificate of the app; only the announcements and the pairing page use plain HTTP. If the app cannot use its certificate, receiving stays off; sending still works. Saved files are marked as downloaded from another computer (the Windows Mark of the Web), so Windows and the programs that open them treat them like downloads, and the Open button in the notch opens only common picture, video, audio, PDF and plain-text files; for any other file it only shows the file in its folder. After you decline an offer, the app ignores offers from that device for 60 seconds, and a device that makes more than 5 offers in 60 seconds is also ignored for 60 seconds. All of this stays on your local network, and nothing is sent to the maintainer or to any server. A file that you accept comes from someone else and can be harmful: you are responsible for what you accept, open and run, and anyone on the same network who can reach port 53317 can send you an offer, so turn receiving off on networks that you do not trust. The app accepts the self-signed certificate of the receiving device without pinning it, so the app cannot prove that the device is the one it claims to be. Use it only on networks that you trust, and check the name of the recipient before you send. You are responsible for choosing the recipient and for the content that you send. You can turn the feature off in the settings. The feature is not blocked by the local-only mode. LocalSend is a separate project that the maintainer does not control.

## 7. Updates and release integrity

If automatic update checks are on (this is the default), the app asks GitHub for the list of releases of this project at every start. A new version is downloaded and started only after you ask for it. The app checks the installer against a signed manifest that uses a public key built into the app, and it rejects an installer that does not match. This check does not prove that every file you obtain elsewhere is genuine: manual downloads, mirrors, other builds and forks are not covered. Get the app only from the [official repository](https://github.com/pendiego/V-Notch-Next/releases). Windows SmartScreen and antivirus programs may give their own warnings. The maintainer may change, pause or stop the project at any time. No support, update schedule or security-fix schedule is promised, and this does not waive any duty that the law imposes.

## 8. Conduct and legal compliance

You are responsible for making sure that your use of the app and of the third-party services is lawful and authorized. Do not use the project's name or identity to distribute malware, to pass off a build as official, to infringe another person's rights or to gain unauthorized access. These rules apply to the project's official channels and branding; they do not limit modification or redistribution that Apache-2.0 allows. Nobody is responsible for another person's independent conduct merely because they use the software.

## 9. No paid service, donations and support

The official app is free. The project sells no subscription, license key or hosted service. Any voluntary donation does not buy a warranty, priority support or ownership of the software, unless this is clearly said at the place of the donation. The maintainer does not promise support, future versions, compatibility with third-party services or uninterrupted availability.

## 10. Warranties and mandatory protections

As far as the law allows, the software is provided **"AS IS" and "AS AVAILABLE"**, without any voluntary warranty of uninterrupted operation, merchantability, fitness for a particular purpose or non-infringement. The app works close to the system and can interfere with drivers, windows, audio, the camera, the clipboard or your files. Back up important data and test the app before you rely on it. Third-party services and content are not maintained by the project. **Nothing in these Terms excludes or limits a warranty, remedy, duty of care or other right that cannot lawfully be excluded**, including the rights of consumers.

## 11. Liability

As far as the law allows, the maintainer and the contributors are not liable for indirect, incidental, special or consequential losses that arise from the use of the official releases, where such an exclusion is lawful. This includes charges or quota used up at third-party providers through tools that you run, credentials or data exposed on your own device or by your own sharing of logs, settings files or screenshots, content sent to a recipient you chose, and the action that a third-party service takes against your account for how you use it. The maintainer does not take on responsibility for the outages or acts of other parties only because the app can connect to them. **This does not exclude liability for fraud, intentional misconduct, gross negligence, death or personal injury, or any other liability that cannot be excluded by law.**

You may be responsible for the losses that the law attributes to you if you pass off a build as the official project on purpose, or if you infringe rights through a redistribution that you control. These Terms do not impose a general duty to defend or compensate the maintainer for ordinary use of the app, for the maintainer's own fault or for acts of a platform that you did not cause.

## 12. Copyright, content and security complaints

The project does not host the files or content of users. If you believe that code or assets that are actually in the official repository or releases infringe your rights, send the work concerned, your ownership or authority, the exact path or release, the content that you say infringes, an explanation and a safe way to reply. Use [GitHub Issues](https://github.com/pendiego/V-Notch-Next/issues) for notices without sensitive data, and GitHub's own copyright reporting process where it applies. Never publish passwords, tokens, private documents or exploit details in a public issue. The maintainer will review reports with a basis and may remove, replace, credit or clarify material, but promises no particular result and no statutory safe harbor.

## 13. Privacy

The [Privacy Policy](PRIVACY_POLICY.md) explains the data handling of each feature, the recipients, the local logs and files, and your controls. It is a notice and does not waive any right given by the law. If it differs from these Terms about the facts of data handling, the difference must be corrected, and neither text is a permission for processing that is not disclosed.

## 14. Changes

A change to these Terms gets a new effective date and is published in the repository. A material change should also be announced in the release notes or in the app where this is practical. A change cannot remove an Apache-2.0 grant already made or a right that the law gives you. Continued use does not count as consent where the law requires an express consent. If official releases stop, your rights under the open-source licenses continue under their own terms.

## 15. Applicable law, disputes and jurisdiction

**These Terms do not choose a country, a city, an exclusive court or an arbitration scheme.** The governing law and the competent courts follow the rules on conflict of laws, procedure, consumer protection and other mandatory rules, taking the parties and the dispute into account. You may try to settle a dispute informally through the project contact, but this is voluntary and is not a waiting period or a barrier to a lawful complaint or claim. You keep the mandatory protections of the place where you usually live or of any other jurisdiction that applies. A forum clause, if one is ever adopted, will apply only to the future and with proper notice.

## 16. Interpretation and severability

If a provision cannot be enforced, only that part is set aside as far as the law allows and the rest stays in force. Not enforcing a right once is not necessarily a waiver of it. These Terms transfer no intellectual-property right of any contributor or third party. Apache-2.0 and the other component licenses govern the material they cover, and mandatory law prevails over any conflicting term. The English text is the canonical version. The Vietnamese and Brazilian Portuguese translations are meant to say the same thing; if they differ, the English text prevails as far as the law allows, and the difference should be corrected.

## 17. Contact and document history

Official repository: https://github.com/pendiego/V-Notch-Next
General contact: https://github.com/pendiego/V-Notch-Next/issues (public; do not share secrets).
Effective December 27, 2026. Earlier versions are in the repository history. This is a project publication, not a statement that a lawyer has approved it or that the behavior of a binary was audited.
