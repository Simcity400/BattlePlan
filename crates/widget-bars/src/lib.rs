mod facts;
mod family;
mod layout;
mod marks;

#[cfg(test)]
pub(crate) use widget_models::bars::bind;
pub(crate) use widget_models::bars::{model, ratio};

#[cfg(test)]
mod bind_tests;
#[cfg(test)]
mod tests;

pub use family::{Bars, tooltip};
pub use layout::{AxisPlace, BarTarget, BarsLayout, BarsState, Cols, Field, Geo, Mark, Placed, Side, Spoken};
pub use marks::axis_key;
pub use widget_models::bars::{AxisChoice, BarsBuilder, BarsDelta, BarsModel, BarsSpec, Bind, BindError, BuildError, Form, Head, Measure, PartSpec, Parts, Population, RatioTone, Readout, RowMut, Who, chosen_by, col, linked, project, project_population, top_by};
