//! Just enough of RFC 9309 to decide whether one page may be fetched, plus
//! Cloudflare's `Content-Signal` line (https://contentsignals.org/).

#[derive(Debug, Default)]
struct Group {
    agents: Vec<String>,
    /// (allow, pattern)
    rules: Vec<(bool, String)>,
}

#[derive(Debug, Default)]
pub struct Robots {
    groups: Vec<Group>,
    ai_input_denied: bool,
}

impl Robots {
    pub fn parse(text: &str) -> Self {
        let mut robots = Robots::default();
        let mut current: Option<Group> = None;
        let mut in_agent_lines = false;
        for raw in text.lines() {
            let line = raw.split('#').next().unwrap_or("").trim();
            let Some((key, value)) = line.split_once(':') else {
                continue;
            };
            let key = key.trim().to_ascii_lowercase();
            let value = value.trim();
            match key.as_str() {
                "user-agent" => {
                    if !in_agent_lines {
                        robots.groups.extend(current.take());
                        current = Some(Group::default());
                    }
                    if let Some(group) = current.as_mut() {
                        group.agents.push(value.to_ascii_lowercase());
                    }
                    in_agent_lines = true;
                }
                "allow" | "disallow" => {
                    in_agent_lines = false;
                    if let Some(group) = current.as_mut()
                        && !value.is_empty()
                    {
                        group.rules.push((key == "allow", value.to_owned()));
                    }
                }
                "content-signal" => {
                    in_agent_lines = false;
                    let denied = value.split(',').any(|pair| {
                        pair.split_once('=').is_some_and(|(k, v)| {
                            k.trim().eq_ignore_ascii_case("ai-input")
                                && v.trim().eq_ignore_ascii_case("no")
                        })
                    });
                    robots.ai_input_denied |= denied;
                }
                _ => in_agent_lines = false,
            }
        }
        robots.groups.extend(current);
        robots
    }

    /// Whether the site asked that its pages not be fed to AI models.
    pub fn ai_input_denied(&self) -> bool {
        self.ai_input_denied
    }

    /// `path` is the URL path with its query. Groups for `token` replace the
    /// `*` groups; the longest matching rule wins and `allow` wins a tie.
    pub fn allows(&self, token: &str, path: &str) -> bool {
        let token = token.to_ascii_lowercase();
        let named: Vec<&Group> = self
            .groups
            .iter()
            .filter(|g| g.agents.contains(&token))
            .collect();
        let groups = if named.is_empty() {
            self.groups
                .iter()
                .filter(|g| g.agents.iter().any(|a| a == "*"))
                .collect()
        } else {
            named
        };
        let mut best: Option<(usize, bool)> = None;
        for (allow, pattern) in groups.iter().flat_map(|g| &g.rules) {
            if !matches(pattern, path) {
                continue;
            }
            let better = match best {
                None => true,
                Some((len, best_allow)) => {
                    pattern.len() > len || (pattern.len() == len && *allow && !best_allow)
                }
            };
            if better {
                best = Some((pattern.len(), *allow));
            }
        }
        best.is_none_or(|(_, allow)| allow)
    }
}

/// Prefix match with `*` for any run of characters and a trailing `$` for the end.
fn matches(pattern: &str, path: &str) -> bool {
    let (pattern, anchored) = match pattern.strip_suffix('$') {
        Some(p) => (p, true),
        None => (pattern, false),
    };
    let mut parts = pattern.split('*');
    let Some(mut rest) = path.strip_prefix(parts.next().unwrap_or("")) else {
        return false;
    };
    let others: Vec<&str> = parts.collect();
    let Some((last, inner)) = others.split_last() else {
        return !anchored || rest.is_empty();
    };
    for part in inner {
        match rest.find(part) {
            Some(at) => rest = &rest[at + part.len()..],
            None => return false,
        }
    }
    if anchored {
        rest.ends_with(last)
    } else {
        rest.contains(last)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TOKEN: &str = "vag-fix-notes";

    #[test]
    fn longest_rule_wins_and_allow_wins_ties() {
        let robots = Robots::parse(
            "User-agent: *\nDisallow: /forum/\nAllow: /forum/threads/\nDisallow: /a\nAllow: /a\n",
        );
        assert!(robots.allows(TOKEN, "/"));
        assert!(!robots.allows(TOKEN, "/forum/members/1"));
        assert!(robots.allows(TOKEN, "/forum/threads/mib.1/"));
        assert!(robots.allows(TOKEN, "/a"));
    }

    #[test]
    fn a_named_group_replaces_the_star_group() {
        let text = "User-agent: *\nDisallow: /\n\nUser-agent: other\nUser-agent: VAG-FIX-notes\nAllow: /\n";
        assert!(Robots::parse(text).allows(TOKEN, "/exp/1/"));
        assert!(!Robots::parse("User-agent: *\nDisallow: /\n").allows(TOKEN, "/exp/1/"));
    }

    #[test]
    fn wildcards_and_end_anchors() {
        let robots = Robots::parse("User-agent: *\nDisallow: /*?sort=\nDisallow: /*.pdf$\n");
        assert!(!robots.allows(TOKEN, "/t/1?sort=date"));
        assert!(robots.allows(TOKEN, "/t/1"));
        assert!(!robots.allows(TOKEN, "/files/manual.pdf"));
        assert!(robots.allows(TOKEN, "/files/manual.pdf.html"));
    }

    #[test]
    fn empty_or_missing_rules_allow_everything() {
        assert!(Robots::parse("").allows(TOKEN, "/x"));
        assert!(Robots::parse("User-agent: *\nDisallow:\n").allows(TOKEN, "/x"));
        assert!(
            Robots::parse("User-agent: *\nAllow: /\n\nSitemap: https://x/s.xml")
                .allows(TOKEN, "/x")
        );
    }

    #[test]
    fn content_signal_ai_input() {
        let text = "User-Agent: *\nContent-Signal: search=yes, ai-train=no\nAllow: /\n";
        assert!(!Robots::parse(text).ai_input_denied());
        let text = "User-Agent: *\nContent-Signal: search=yes,ai-input=no, ai-train=no\nAllow: /\n";
        assert!(Robots::parse(text).ai_input_denied());
    }
}
