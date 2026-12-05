//! The supervisor of the littleguy MUD: it decides when minds think.
//!
//! The MUD server owns the world and its lifecycle; minds (littleguy
//! agents, harvest agents, plugin-agent NPCs, or scripts) own only
//! decisions, and they act only through the same command surface as a
//! human. The supervisor sits between: the attention router decides who
//! wakes, the budgets decide whether a model may be called, and the
//! Turing gate makes hidden agent PCs behave like people at keyboards.

pub mod admit;
pub mod ambient;
pub mod budget;
pub mod chatter;
pub mod gate;
pub mod harvest;
mod held;
pub mod ledger;
pub mod littleguy;
pub mod memories;
pub mod mind;
pub mod persist;
pub mod replay;
pub mod router;
pub mod runtime;
pub mod scene;
pub mod scripted;
pub mod steward;
pub mod story;
pub mod ticks;
pub mod turing;
pub mod wakes;
pub mod zerg;
