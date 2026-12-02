use app_state::details::Fit;

use super::Spec;

pub const OTHERS: &str = "flow:others";

pub const SPEC: Spec = Spec { endpoint: OTHERS, size: (360.0, 420.0), fit: Fit::Anchored, pauses: false, facts: true };
