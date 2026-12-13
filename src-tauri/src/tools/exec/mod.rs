//! What each `SysOp` does once it is allowed, by area.

pub mod databases;
pub mod folders;
pub mod fs;
pub mod http;
pub mod invites;
pub mod pptx;
pub mod run;
pub mod vfiles;

const MAX_READ_BYTES: u64 = 20 * 1024 * 1024;
