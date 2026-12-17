#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shape {
    Total,
    Log,
    Spans,
    Points,
    Counts,
    Series,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Carry {
    None,
    Local,
    Union,
    Concatenate,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Served {
    Hours,
    Windows,
}

#[derive(Clone, Copy, Debug)]
pub struct Form {
    pub shape: Shape,
    pub carry: Carry,
    pub served: Served,
    pub display: &'static [&'static str],
    pub walked: Option<&'static str>,
}

impl Form {
    pub const fn new(shape: Shape, carry: Carry, served: Served) -> Form {
        Form { shape, carry, served, display: &[], walked: None }
    }

    pub const fn display(self, display: &'static [&'static str]) -> Form {
        Form { display, ..self }
    }

    pub const fn walked(self, why: &'static str) -> Form {
        Form { walked: Some(why), ..self }
    }
}
