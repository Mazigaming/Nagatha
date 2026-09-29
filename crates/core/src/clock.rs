use time::OffsetDateTime;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClockSource {
    System,
    Simulated,
}

pub trait Clock {
    fn now(&self) -> OffsetDateTime;
    fn source(&self) -> ClockSource;
}

#[derive(Debug, Clone, Copy)]
pub struct SystemClock;

impl Clock for SystemClock {
    fn now(&self) -> OffsetDateTime {
        OffsetDateTime::now_utc()
    }
    fn source(&self) -> ClockSource {
        ClockSource::System
    }
}

#[derive(Debug, Clone)]
pub struct SimulatedClock {
    pub now: OffsetDateTime,
    pub step_secs: u64,
}

impl SimulatedClock {
    pub fn new(start: OffsetDateTime, step_secs: u64) -> Self {
        Self {
            now: start,
            step_secs,
        }
    }

    pub fn advance(&mut self) {
        self.now += time::Duration::seconds(self.step_secs as i64);
    }
}

impl Clock for SimulatedClock {
    fn now(&self) -> OffsetDateTime {
        self.now
    }
    fn source(&self) -> ClockSource {
        ClockSource::Simulated
    }
}
