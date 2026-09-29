use crate::event::Category;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum RuleError {
    #[error("invalid regex in rule: {0}")]
    InvalidRegex(String),
    #[error("missing field '{0}' in rule")]
    MissingField(&'static str),
}

#[derive(Debug, Clone, serde::Deserialize)]
pub struct Rule {
    pub app: Option<String>,
    pub title: Option<String>,
    pub category: Category,
    #[serde(default)]
    pub permanent: bool,
}

#[derive(Debug, Clone, serde::Deserialize, Default)]
pub struct RulesConfig {
    pub rules: Vec<Rule>,
}

impl RulesConfig {
    pub fn load(path: &std::path::Path) -> Result<Self, RuleError> {
        let content = std::fs::read_to_string(path).map_err(|_| RuleError::MissingField("file"))?;
        let config: RulesConfig =
            toml::from_str(&content).map_err(|e| RuleError::InvalidRegex(e.to_string()))?;
        for rule in &config.rules {
            if let Some(ref app) = rule.app {
                regex_lite::Regex::new(app).map_err(|e| RuleError::InvalidRegex(e.to_string()))?;
            }
            if let Some(ref title) = rule.title {
                regex_lite::Regex::new(title)
                    .map_err(|e| RuleError::InvalidRegex(e.to_string()))?;
            }
        }
        Ok(config)
    }

    pub fn default_path() -> std::path::PathBuf {
        dirs::config_dir()
            .unwrap_or_else(|| std::path::PathBuf::from("."))
            .join("nagatha")
            .join("rules.toml")
    }
}

pub fn match_rule(rules: &RulesConfig, app: &str, title: &str) -> Option<Category> {
    for rule in &rules.rules {
        if let Some(ref app_pat) = rule.app {
            let re = match regex_lite::Regex::new(app_pat) {
                Ok(r) => r,
                Err(_) => continue,
            };
            if !re.is_match(app) {
                continue;
            }
        }
        if let Some(ref title_pat) = rule.title {
            let re = match regex_lite::Regex::new(title_pat) {
                Ok(r) => r,
                Err(_) => continue,
            };
            if !re.is_match(title) {
                continue;
            }
        }
        if rule.app.is_none() && rule.title.is_none() {
            continue;
        }
        return Some(rule.category);
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_rules(toml: &str) -> RulesConfig {
        toml::from_str(toml).unwrap()
    }

    #[test]
    fn first_match_wins() {
        let rules = make_rules(
            r#"
[[rules]]
app = "firefox"
category = "distraction"

[[rules]]
app = "firefox"
title = "(?i)meeting"
category = "meeting"
"#,
        );
        assert_eq!(
            match_rule(&rules, "firefox", "reddit"),
            Some(Category::Distraction)
        );
    }

    #[test]
    fn app_regex_matches() {
        let rules = make_rules(
            r#"
[[rules]]
app = "firefox|chromium|chrome"
category = "distraction"
"#,
        );
        assert_eq!(
            match_rule(&rules, "chromium", "anything"),
            Some(Category::Distraction)
        );
        assert_eq!(match_rule(&rules, "kitty", "anything"), None);
    }

    #[test]
    fn title_regex_case_insensitive_via_flag() {
        let rules = make_rules(
            r#"
[[rules]]
app = "firefox"
title = "(?i)YouTube|Reddit"
category = "distraction"
"#,
        );
        assert_eq!(
            match_rule(&rules, "firefox", "YouTube - Subscribe"),
            Some(Category::Distraction)
        );
        assert_eq!(
            match_rule(&rules, "firefox", "youtube home"),
            Some(Category::Distraction)
        );
        assert_eq!(match_rule(&rules, "firefox", "GitHub"), None);
    }

    #[test]
    fn unmatched_returns_none() {
        let rules = make_rules(
            r#"
[[rules]]
app = "code"
category = "work"
"#,
        );
        assert_eq!(match_rule(&rules, "firefox", "anything"), None);
    }

    #[test]
    fn invalid_rule_regex_skipped() {
        let rules = make_rules(
            r#"
[[rules]]
app = "[invalid"
category = "work"
"#,
        );
        assert_eq!(match_rule(&rules, "code", "main.rs"), None);
    }
}
