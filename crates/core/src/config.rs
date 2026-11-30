use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GeneralConfig {
    pub mercy: bool,
    pub pause_on_fullscreen: bool,
    pub skin: String,
    pub scale: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InitiationConfig {
    pub grace_min: u64,
    pub ask_daily_focus: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DistractionConfig {
    pub grace_secs: u64,
    pub daily_budget_min: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TimeConfig {
    pub checkin_every_min: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BodyConfig {
    pub water_every_min: u64,
    pub stretch_every_min: u64,
    pub hyperfocus_after_min: u64,
    pub meals: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PrivacyConfig {
    pub log_titles: bool,
    pub pause_apps: Vec<String>,
    pub private_title_patterns: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Config {
    pub general: GeneralConfig,
    pub escalation: crate::escalation::EscalationConfig,
    pub initiation: InitiationConfig,
    pub distraction: DistractionConfig,
    pub time: TimeConfig,
    pub body: BodyConfig,
    pub privacy: PrivacyConfig,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            general: GeneralConfig {
                mercy: false,
                pause_on_fullscreen: true,
                skin: "blob".to_string(),
                scale: 3,
            },
            escalation: crate::escalation::EscalationConfig::default(),
            initiation: InitiationConfig {
                grace_min: 2,
                ask_daily_focus: true,
            },
            distraction: DistractionConfig {
                grace_secs: 20,
                daily_budget_min: 45,
            },
            time: TimeConfig {
                checkin_every_min: 30,
            },
            body: BodyConfig {
                water_every_min: 60,
                stretch_every_min: 50,
                hyperfocus_after_min: 90,
                meals: vec!["12:30".to_string(), "19:00".to_string()],
            },
            privacy: PrivacyConfig {
                log_titles: false,
                pause_apps: vec![
                    "keepassxc".to_string(),
                    "1password".to_string(),
                    "bitwarden".to_string(),
                ],
                private_title_patterns: vec![
                    "Private Browsing".to_string(),
                    "Incognito".to_string(),
                    "InPrivate".to_string(),
                ],
            },
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    #[error("toml parse error: {0}")]
    Toml(#[from] toml::de::Error),
    #[error("config not found at {0}")]
    NotFound(std::path::PathBuf),
}

pub fn load_config(path: &std::path::Path) -> Result<Config, ConfigError> {
    if !path.exists() {
        return Ok(Config::default());
    }
    let content = std::fs::read_to_string(path)?;
    let cfg: Config = toml::from_str(&content)?;
    Ok(cfg)
}

pub fn default_config_path() -> std::path::PathBuf {
    dirs::config_dir()
        .unwrap_or_else(|| std::path::PathBuf::from("."))
        .join("nagatha")
        .join("config.toml")
}

#[cfg(test)]
mod shipped_config_tests {
    #[test]
    fn shipped_default_config_parses() {
        let path =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../config/default.toml");
        let text = std::fs::read_to_string(&path).unwrap();
        let cfg: super::Config = toml::from_str(&text).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(cfg.general.skin, "blob");
    }
}
