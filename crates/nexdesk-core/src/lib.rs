//! UI-agnostic building blocks for NexDesk.
//! Security-sensitive parsing, profile persistence, coordinate mapping and file staging live here.
pub mod audit;
pub mod books;
pub mod clients;
pub mod clipfiles;
pub mod credentials;
pub mod discover;
pub mod hooks;
pub mod knownhosts;
pub mod live;
pub mod logs;
pub mod paths;
pub mod policy;
pub mod profiles;
pub mod quick;
pub mod rdpfile;
pub mod resume;
pub mod scale;
pub mod screenlock;
pub mod settings;
pub mod sshtunnel;
pub mod totp;
pub mod vault;
pub mod vpn;
pub mod winsize;
