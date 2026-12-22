pub const FEATURES: &[&str] = &[
    #[cfg(feature = "multiplied")]
    "multiplied",
];

pub mod capture;
pub mod column_kind;
#[cfg(any(test, feature = "journal"))]
pub mod columnar_journal;
#[cfg(any(test, feature = "recording"))]
pub mod multiplied;
#[cfg(any(test, feature = "journal"))]
pub mod native_columns;
#[cfg(any(test, feature = "journal"))]
pub mod native_frame;
#[cfg(any(test, feature = "test-support"))]
pub mod synthetic;
pub mod schema;
