//! Local Discord notification filtering and classification.
//!
//! Uses only Windows notifications already read locally (`wpndatabase.db`).
//! Never reads user tokens, never logs in, and never connects to Discord servers.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    DirectMessage,
    ServerMessage,
    Call,
    Other,
}

/// Returns true when a Windows notification originates from Discord desktop
/// (stable, PTB, Canary) or a real `discord.com` web origin.
/// Rejects lookalike domains such as `notdiscord.com` or `discord.com.evil.test`.
pub fn is_discord(app: &str, aumid: &str, source: Option<&str>) -> bool {
    // When a web origin is present, validate it strictly so a spoofed app name cannot pass.
    if let Some(src) = source {
        return is_discord_host(src);
    }
    let app_l = app.trim().to_ascii_lowercase();
    let aumid_l = aumid.trim().to_ascii_lowercase();

    if !aumid_l.is_empty() {
        return matches!(
            aumid_l.as_str(),
            "discord"
                | "com.squirrel.discord.discord"
                | "com.squirrel.discordptb.discordptb"
                | "com.squirrel.discordcanary.discordcanary"
                | "com.discord.libdiscord"
        );
    }
    matches!(app_l.as_str(), "discord" | "discord ptb" | "discord canary")
}

fn is_discord_host(raw: &str) -> bool {
    let s = raw.trim().to_ascii_lowercase();
    let host = s
        .strip_prefix("https://")
        .or_else(|| s.strip_prefix("http://"))
        .unwrap_or(&s);
    let host = host.split(['/', '?', '#']).next().unwrap_or("");
    let host = host.split(':').next().unwrap_or("").trim_end_matches('.');
    matches!(host, "discord.com" | "www.discord.com" | "ptb.discord.com" | "canary.discord.com")
}

/// Best-effort local classification of a Discord notification from its text.
pub fn classify(title: &str, body: &str) -> Kind {
    let t = title.to_lowercase();
    let b = body.to_lowercase();
    if b.contains("incoming call") || b.contains("appel entrant") || b.contains("started a call") || b.contains("a démarré un appel") {
        return Kind::Call;
    }
    // Discord server notifications typically format title as "User (#channel, Server)" or "#channel (Server)".
    if t.contains(" (#") || (t.starts_with('#') && t.contains('(')) || (t.contains(", ") && t.contains('(')) {
        return Kind::ServerMessage;
    }
    if !title.trim().is_empty() && !body.trim().is_empty() {
        return Kind::DirectMessage;
    }
    Kind::Other
}

/// Filters a slice of notification metadata `(app, aumid, source)` and returns the count from Discord.
pub fn count<'a>(items: impl IntoIterator<Item = (&'a str, &'a str, Option<&'a str>)>) -> usize {
    items.into_iter().filter(|(app, aumid, src)| is_discord(app, aumid, *src)).count()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognizes_discord_desktop_and_web() {
        assert!(is_discord("Discord", "com.squirrel.Discord.Discord", None));
        assert!(is_discord("Discord PTB", "com.squirrel.DiscordPTB.DiscordPTB", None));
        assert!(is_discord("Discord Canary", "com.squirrel.DiscordCanary.DiscordCanary", None));
        assert!(is_discord("Google Chrome", "Chrome", Some("https://discord.com/channels/@me/123")));
        assert!(is_discord("Microsoft Edge", "MSEdge", Some("ptb.discord.com")));
        assert!(is_discord("Chrome", "Chrome", Some("canary.discord.com:443/app")));
    }

    #[test]
    fn rejects_lookalikes_and_other_apps() {
        assert!(!is_discord("Slack", "com.squirrel.slack.slack", None));
        assert!(!is_discord("Chrome", "Chrome", Some("https://notdiscord.com/chat")));
        assert!(!is_discord("Chrome", "Chrome", Some("https://discord.com.evil.test/login")));
        assert!(!is_discord("My Discord Clone", "com.example.discordclone", None));
        assert!(!is_discord("Discord", "com.squirrel.discordclone.evil", None));
        assert!(!is_discord("Discord", "Chrome", Some("https://evil.example/login")));
        assert!(is_discord("Chrome", "Chrome", Some("https://discord.com?ref=1")));
        assert!(is_discord("Chrome", "Chrome", Some("https://discord.com./app")));
    }

    #[test]
    fn classifies_dm_server_and_call() {
        assert_eq!(classify("Alex", "Salut, tu testes la 0.9 ?"), Kind::DirectMessage);
        assert_eq!(classify("Alex (#bang-bar, BANG CONNEXION)", "Bug trouvé"), Kind::ServerMessage);
        assert_eq!(classify("#general (BANG CONNEXION)", "Yo"), Kind::ServerMessage);
        assert_eq!(classify("Alex", "Appel entrant..."), Kind::Call);
        assert_eq!(classify("Alex", "A DÉMARRÉ UN APPEL"), Kind::Call);
        assert_eq!(classify("", ""), Kind::Other);
    }

    #[test]
    fn counts_only_discord_items() {
        let items = [
            ("Discord", "com.squirrel.Discord.Discord", None),
            ("Telegram", "Telegram.Desktop", None),
            ("Chrome", "Chrome", Some("https://discord.com/app")),
            ("Chrome", "Chrome", Some("https://fake-discord.com/app")),
        ];
        assert_eq!(count(items), 2);
    }
}
