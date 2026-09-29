use std::path::PathBuf;

use nagatha_core::{CtlCommand, Event};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum CtlError {
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    #[error("ctl error: {0}")]
    Ctl(String),
}

pub struct CtlServer {
    _socket_path: PathBuf,
}

impl CtlServer {
    pub fn new(socket_path: PathBuf) -> Self {
        Self {
            _socket_path: socket_path,
        }
    }

    pub fn start(&self) -> Result<(), CtlError> {
        Ok(())
    }

    pub fn send(&self, _cmd: CtlCommand) -> Result<(), CtlError> {
        Ok(())
    }
}

pub fn to_event(_cmd: CtlCommand) -> Event {
    Event::Ctl(_cmd)
}
