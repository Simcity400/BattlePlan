pub const FEATURES: &[&str] = if engine_allocation::labels::ENABLED {
    &[
        #[cfg(feature = "keep-journal")]
        "keep-journal",
        "memory-labels",
        #[cfg(feature = "multiplied")]
        "multiplied",
    ]
} else {
    &[
        #[cfg(feature = "keep-journal")]
        "keep-journal",
        #[cfg(feature = "multiplied")]
        "multiplied",
    ]
};

#[cfg(feature = "journal")]
pub mod columnar_journal;
#[cfg(feature = "recording")]
pub mod multiplied;
#[cfg(feature = "journal")]
pub mod native_columns;
#[cfg(feature = "journal")]
pub mod native_frame;
#[cfg(feature = "test-support")]
pub mod synthetic;
