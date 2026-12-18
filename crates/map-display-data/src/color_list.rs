#[derive(Clone, Debug, PartialEq)]
pub struct ColorList(pub Vec<f32>);

const COLOR_LIST_EPSILON: f32 = 0.01;

impl ColorList {
    pub fn color(&self, value: f32) -> [f32; 4] {
        let list = &self.0;
        let n = list.len();
        if n < 10 || !n.is_multiple_of(5) {
            return [1.0; 4];
        }
        let mut t = 0.0_f32;
        let mut first = 0;
        let last = n - 5;
        let mut at = 5;
        while at <= last {
            if list[at] >= value || at == last {
                let gap = list[at] - list[at - 5];
                first = at - 5;
                if gap >= COLOR_LIST_EPSILON {
                    let fraction = (value - list[at - 5]) / gap;
                    if fraction >= 0.0 {
                        t = fraction.min(1.0);
                    }
                }
                break;
            }
            at += 5;
        }
        let from = &list[first + 1..first + 5];
        let to = &list[first + 6..first + 10];
        std::array::from_fn(|i| (to[i] - from[i]) * t + from[i])
    }
}
