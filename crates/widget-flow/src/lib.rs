mod facts;
mod family;
mod layout;
mod marks;
mod plan;
mod ribbon;

pub(crate) use widget_models::flow::model;

#[cfg(test)]
mod tests;

pub use facts::{Cols, EdgeFacts, Index, NodeFacts, Unaccounted, compose_edge, compose_node};
pub use family::{Flow, OTHERS, tooltip};
pub use layout::{FlowLayout, FlowState, FlowTarget, Mark, Placed, Stop};
pub use marks::{list_key, slide_key};
pub use plan::{End, Entry, Link, Plan};
pub use widget_models::flow::{BuildError, EdgeMut, FlowBuilder, FlowDelta, FlowModel, FlowSpec, Form, NodeMut, Of, Side, Tint, Who, col, edge_key};
