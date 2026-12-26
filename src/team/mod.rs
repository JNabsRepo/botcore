//! Bot teams: the `team/1` project template, its compiler and its runtime.
//!
//! A team is a typed directed acyclic graph of capability nodes inside one
//! project. This module owns the document (strict JSON, canonical form and
//! semantic diff), the compiler (`bc.team-plan/1`), the scheduler, receipts,
//! durable effect intents, fork, replay, compare and rollback. The contract is
//! `team-node-v1.md` in the build's shared contracts folder.
//!
//! Nothing here reinterprets `watch/1`, `two-events/1` or `bc.module/1`.

pub mod api;
pub mod catalogue;
pub mod compile;
pub mod demo;
pub mod doc;
pub mod effects;
pub mod engine;
pub mod record;
pub mod revise;
pub(crate) mod worker;

pub use catalogue::{Builtin, BuiltinCatalogue, Candidate, Catalogue, NodeFn, Stack};
pub use compile::compile;
pub use doc::{TEMPLATE, canonical, semantic_diff};

mod common;
pub use common::*;
