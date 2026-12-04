//! Serves Foundry Quota Atlas with live Azure quota data, cached in memory per region.

pub mod app;
pub mod arm;
pub mod cache;
pub mod config;
pub mod credential;
