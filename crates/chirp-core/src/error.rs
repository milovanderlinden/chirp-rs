use thiserror::Error;

pub type Result<T> = std::result::Result<T, Error>;

#[derive(Debug, Error)]
pub enum Error {
    /// The radio never answered. Usually: wrong port, radio off, or cable not seated.
    #[error("no response from radio; check that it is switched on and the cable is fully seated")]
    NoResponse,
    /// The radio answered with something unexpected.
    #[error("radio error: {0}")]
    Radio(String),
    #[error("invalid data: {0}")]
    InvalidData(String),
    #[error("parse error: {0}")]
    Parse(String),
    #[error("memory {number} is invalid: {}", .problems.join("; "))]
    Validation { number: u32, problems: Vec<String> },
    #[error("memory location {0} is out of range")]
    OutOfRange(u32),
    #[error("cancelled")]
    Cancelled,
    #[error("unknown radio model: {0}")]
    UnknownModel(String),
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[error(transparent)]
    Csv(#[from] csv::Error),
}
