//! Core's exact JSON document reader, included by path like pkgcore.
//! It accepts unique keys, decimal-token integers, minus zero reads as zero.
//! This file is a directory module so the relative path below resolves on
//! every platform.
type R = Result<serde_json::Value, String>;
#[path = "../../../src/compat/decimal.rs"]
mod decimal;
pub use decimal::parse_exact;
