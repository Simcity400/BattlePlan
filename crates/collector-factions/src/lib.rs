#![recursion_limit = "512"]

#[cfg(all(debug_assertions, windows, target_env = "msvc", target_arch = "x86_64"))]
#[doc(hidden)]
pub mod instances;
pub mod faction_accounts;
pub mod faction_advisors;
pub mod faction_companion_changes;
pub mod faction_companions;
pub mod faction_goal_changes;
pub mod faction_goals;
pub mod faction_pools;
