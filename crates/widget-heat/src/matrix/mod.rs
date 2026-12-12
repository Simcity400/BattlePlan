pub mod family;
pub mod layout;
pub mod marks;

pub use widget_models::heat::matrix_facts as facts;
pub use widget_models::heat::matrix_model as model;

#[cfg(test)]
mod tests;
