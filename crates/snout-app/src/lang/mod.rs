//! Language features through language servers: Java through SnoutCode's engine (jdtls fed
//! by the Gradle model), TypeScript and JavaScript through vtsls, Scala through Metals. The hub runs the servers; the providers answer GPUI Kit's editor;
//! the panels list problems and references.

pub mod classes;
pub mod edits;
pub mod fixes;
pub mod hierarchy;
pub mod hub;
pub mod java;
pub mod js_debug;
pub mod node;
pub mod panels;
pub mod prettier;
pub mod problems;
pub mod providers;
pub mod remote_engine;
pub mod scala;
pub mod structure;
pub mod symbols;
pub mod text;
pub mod typescript;

pub use hub::{HubEvent, LangHub, hub};
