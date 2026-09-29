use nagatha_core::Event;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum IdleError {
    #[error("idle error: {0}")]
    Idle(String),
}

pub struct IdleSource {
    pub is_idle: bool,
    pub idle_secs: u64,
}

impl IdleSource {
    pub fn new() -> Result<Self, IdleError> {
        Ok(Self {
            is_idle: false,
            idle_secs: 0,
        })
    }

    pub fn tick(&mut self, now_secs: f64) -> Vec<Event> {
        let mut events = Vec::new();
        if self.is_idle {
            let secs = now_secs as u64;
            if secs != self.idle_secs {
                self.idle_secs = secs;
                events.push(Event::IdleFor { secs });
            }
        }
        events
    }

    pub fn set_idle(&mut self) -> Vec<Event> {
        if !self.is_idle {
            self.is_idle = true;
            self.idle_secs = 0;
            vec![Event::IdleFor { secs: 0 }]
        } else {
            Vec::new()
        }
    }

    pub fn set_active(&mut self) -> Vec<Event> {
        if self.is_idle {
            self.is_idle = false;
            self.idle_secs = 0;
            vec![Event::Resumed]
        } else {
            Vec::new()
        }
    }
}
