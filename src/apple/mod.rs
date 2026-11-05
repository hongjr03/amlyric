//! Apple account/session and catalog access by authoritative native song ID.
mod login;
pub(crate) mod session;
pub(crate) use login::run as login;
pub(crate) mod catalog;
