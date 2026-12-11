use crate::generated::{TypeRole, TypeScale};
use crate::scale::Scale;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum TypeFamily {
    #[default]
    Interface,
    Display,
    Tables,
    Diagnostics,
    Figures,
}

impl TypeFamily {
    pub const COUNT: usize = 5;
    pub const ALL: [TypeFamily; Self::COUNT] = [TypeFamily::Interface, TypeFamily::Display, TypeFamily::Tables, TypeFamily::Diagnostics, TypeFamily::Figures];

    pub const fn index(self) -> usize {
        self as usize
    }

    pub const fn of(role: TypeRole) -> TypeFamily {
        match role {
            TypeRole::Title => TypeFamily::Display,
            _ => TypeFamily::Interface,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TypeStyle {
    pub size: f32,
    pub line_height: f32,
    pub weight: u16,
    pub tracking: f32,
    pub tabular: bool,
    pub family: TypeFamily,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct TypeSpec {
    pub size: f32,
    pub line: f32,
    pub weight: u16,
    pub tracking: f32,
    pub tabular: bool,
}

impl TypeSpec {
    pub(crate) fn at(self, scale: Scale) -> TypeStyle {
        TypeStyle::new(self.size, self.line, self.weight, self.tracking, self.tabular, scale)
    }
}

impl TypeStyle {
    pub(crate) fn new(size: f32, line: f32, weight: u16, tracking_em: f32, tabular: bool, scale: Scale) -> Self {
        let size = scale.px(size);
        Self { size, line_height: scale.px(line), weight, tracking: tracking_em * size, tabular, family: TypeFamily::Interface }
    }

    pub fn in_family(self, family: TypeFamily) -> Self {
        Self { family, ..self }
    }

    fn scaled(self, by: f32) -> Self {
        if by == 1.0 {
            return self;
        }
        Self { size: self.size * by, line_height: self.line_height * by, tracking: self.tracking * by, ..self }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Typography {
    pub interface: f32,
    pub display: f32,
    pub diagnostics: f32,
    pub own: [bool; TypeFamily::COUNT],
}

impl Default for Typography {
    fn default() -> Self {
        Self { interface: 1.0, display: 1.0, diagnostics: 1.0, own: [false; TypeFamily::COUNT] }
    }
}

impl Typography {
    pub fn owns(&self, family: TypeFamily) -> bool {
        self.own[family.index()]
    }

    pub(crate) fn factor(&self, family: TypeFamily) -> f32 {
        match family {
            TypeFamily::Display => self.display,
            TypeFamily::Diagnostics => self.diagnostics,
            TypeFamily::Interface | TypeFamily::Tables | TypeFamily::Figures => self.interface,
        }
    }

    pub(crate) fn apply(&self, scale: &TypeScale) -> TypeScale {
        let mut out = *scale;
        for role in TypeRole::ALL {
            let spec = scale.get(role);
            let family = if spec.tabular && TypeFamily::of(role) == TypeFamily::Interface { TypeFamily::Figures } else { TypeFamily::of(role) };
            *out.slot(role) = spec.in_family(family).scaled(self.factor(family));
        }
        out
    }

    pub(crate) fn diagnostics(&self, scale: &TypeScale) -> TypeStyle {
        scale.data.in_family(TypeFamily::Diagnostics).scaled(self.diagnostics)
    }
}

impl TypeScale {
    pub(crate) fn capped(&self, base: &TypeScale, ceiling: f32) -> TypeScale {
        let mut out = *self;
        for role in TypeRole::ALL {
            let limit = base.get(role).size.max(ceiling);
            let style = out.slot(role);
            if style.size > limit {
                *style = style.scaled(limit / style.size);
            }
        }
        out
    }

    fn slot(&mut self, role: TypeRole) -> &mut TypeStyle {
        match role {
            TypeRole::FigureHero => &mut self.figure_hero,
            TypeRole::FigureTotal => &mut self.figure_total,
            TypeRole::FigureLarge => &mut self.figure_large,
            TypeRole::Title => &mut self.title,
            TypeRole::Ui => &mut self.ui,
            TypeRole::Body => &mut self.body,
            TypeRole::BodyStrong => &mut self.body_strong,
            TypeRole::Figure => &mut self.figure,
            TypeRole::FigureStrong => &mut self.figure_strong,
            TypeRole::Data => &mut self.data,
            TypeRole::DataStrong => &mut self.data_strong,
            TypeRole::Label => &mut self.label,
            TypeRole::LabelStrong => &mut self.label_strong,
            TypeRole::LabelFigure => &mut self.label_figure,
            TypeRole::Micro => &mut self.micro,
            TypeRole::Key => &mut self.key,
            TypeRole::Rank => &mut self.rank,
            TypeRole::ShellBrand => &mut self.shell_brand,
            TypeRole::ShellCampaign => &mut self.shell_campaign,
            TypeRole::ShellCaption => &mut self.shell_caption,
            TypeRole::ShellNav => &mut self.shell_nav,
            TypeRole::ShellNavCurrent => &mut self.shell_nav_current,
            TypeRole::ShellNavChild => &mut self.shell_nav_child,
            TypeRole::ShellNavChildCurrent => &mut self.shell_nav_child_current,
            TypeRole::ShellPill => &mut self.shell_pill,
            TypeRole::ShellChip => &mut self.shell_chip,
            TypeRole::ShellSpeed => &mut self.shell_speed,
            TypeRole::ShellTick => &mut self.shell_tick,
            TypeRole::ShellTickMajor => &mut self.shell_tick_major,
            TypeRole::ShellDay => &mut self.shell_day,
            TypeRole::ShellYear => &mut self.shell_year,
        }
    }
}
