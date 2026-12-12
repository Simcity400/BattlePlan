pub mod hosted;

#[cfg(test)]
extern crate self as dashboard_host;
#[cfg(test)]
mod widgets;
#[cfg(test)]
use widgets::install;

#[cfg(test)]
mod machine_tests;
#[cfg(test)]
mod review2_tests;
#[cfg(test)]
mod review3_tests;
#[cfg(test)]
mod review_tests;
#[cfg(test)]
mod stream_tests;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod windows_tests;
