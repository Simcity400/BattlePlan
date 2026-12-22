#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reach {
    Command(&'static str, &'static str),
    Setting(&'static str),
    Click(&'static str),
    Inside(&'static str),
    In(&'static str),
}

pub type Table = (&'static str, &'static [(&'static str, Reach)]);

#[macro_export]
macro_rules! reach {
    ($table:ident: enum $($kind:ident)::+ { $($(#[$when:meta])* $variant:ident => $reach:expr,)* }) => {
        pub const $table: $crate::reach::Table = (stringify!($($kind)::+), &[$($(#[$when])* (stringify!($variant), $reach),)*]);
        $crate::reach!(_: enum $($kind)::+ { $($(#[$when])* $variant => $reach,)* });
    };
    (_: enum $($kind:ident)::+ { $($(#[$when:meta])* $variant:ident => $reach:expr,)* }) => {
        const _: &[$crate::reach::Reach] = &[$($(#[$when])* $reach,)*];
        const _: fn(&$($kind)::+) = |value| {
            use $($kind)::+ as Kind;
            match value {
                $($(#[$when])* Kind::$variant { .. } => {})*
            }
        };
    };
    ($table:ident: struct $($kind:ident)::+ { $($field:ident => $reach:expr,)* }) => {
        pub const $table: $crate::reach::Table = (stringify!($($kind)::+), &[$((stringify!($field), $reach),)*]);
        const _: fn(&$($kind)::+) = |value| {
            let $($kind)::+ { $($field: _,)* } = value;
        };
    };
}
