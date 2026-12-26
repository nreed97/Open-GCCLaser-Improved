//! Job encoder and decoder for the GCC Mercury LaserPro I.
//!
//! Nothing in this crate talks to a port or a printer: it turns a [`Job`] into bytes and back.
//! The job format and how each rule is known are described in docs/DESIGN.md.

pub mod capture;
pub mod decode;
pub mod encoder;
pub mod limits;
pub mod preview;
pub mod stamp;

pub use encoder::{Depth, Encoded, Job, Path, Pen, Position, Row, encode};
pub use limits::LimitError;
