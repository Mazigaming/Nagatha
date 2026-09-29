use serde::{Deserialize, Serialize};
use std::io::Write;
use std::path::PathBuf;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum PersistenceError {
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    #[error("parse error: {0}")]
    Parse(#[from] serde_json::Error),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MinuteRecord {
    pub ts: f64,
    pub category: String,
    pub app: String,
    pub secs: u64,
}

pub struct MinuteLog {
    pub records: Vec<MinuteRecord>,
}

impl Default for MinuteLog {
    fn default() -> Self {
        Self::new()
    }
}

impl MinuteLog {
    pub fn new() -> Self {
        Self {
            records: Vec::new(),
        }
    }

    pub fn push(&mut self, record: MinuteRecord) {
        self.records.push(record);
    }

    pub fn load(path: &std::path::Path) -> Result<Self, PersistenceError> {
        if !path.exists() {
            return Ok(Self::new());
        }
        let content = std::fs::read_to_string(path)?;
        let records: Vec<MinuteRecord> = content
            .lines()
            .filter(|l| !l.is_empty())
            .filter_map(|l| serde_json::from_str(l).ok())
            .collect();
        Ok(Self { records })
    }

    pub fn save(&self, path: &std::path::Path) -> Result<(), PersistenceError> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let mut f = std::fs::File::create(path)?;
        for record in &self.records {
            serde_json::to_writer(&mut f, record)?;
            f.write_all(b"\n")?;
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct DayStats {
    pub work_secs: u64,
    pub neutral_secs: u64,
    pub distraction_secs: u64,
    pub meeting_secs: u64,
    pub private_secs: u64,
    pub nudges_sent: u32,
    pub nudges_resolved: u32,
    pub water_count: u32,
    pub stretch_count: u32,
    pub food_count: u32,
}

impl DayStats {
    pub fn total_active_secs(&self) -> u64 {
        self.work_secs + self.neutral_secs + self.distraction_secs + self.meeting_secs
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct DayRollup {
    pub stats: DayStats,
    pub date: String,
}

pub struct Persistence {
    pub data_dir: PathBuf,
}

impl Persistence {
    pub fn new(data_dir: PathBuf) -> Self {
        Self { data_dir }
    }

    pub fn minute_log_path(&self, year: i32, month: u8) -> PathBuf {
        self.data_dir
            .join(format!("log-{:04}-{:02}.jsonl", year, month))
    }

    pub fn day_path(&self, date: &str) -> PathBuf {
        self.data_dir.join("days").join(format!("{}.json", date))
    }

    pub fn default_dir() -> PathBuf {
        dirs::data_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join("nagatha")
    }
}
