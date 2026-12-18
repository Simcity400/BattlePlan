pub mod buildings;
pub mod color_list;
pub mod copy_index;
pub mod dirty;
pub mod identities;
pub mod landscape;
pub mod province_field;
pub mod retained;
pub mod value_index;
use product_codec::{Product, product};
use sha2::{Digest, Sha256};
use std::{collections::BTreeMap, io, sync::Arc, time::Duration};

mod paged;

fn invalid(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}
pub use paged::{PAGE_ITEMS, Paged};

pub const SNOW_MUD_BLOCK: u32 = 4;

pub const CONTRACT: &str = "map-display/fog-weather/v1";

product! {
    #[derive(Clone, Debug, PartialEq, Eq)]
    pub struct Identity { pub digest: [u8; 32], pub bytes: u64 }
    #[derive(Clone, Debug, PartialEq, Eq)]
    pub enum Availability {
        0 => Known {},
        1 => KnownEmpty {},
        2 => Unknown { reason: String, evidence_hour: i32, scope: String, continuity: String },
        3 => NotRecorded { component: String, capture_contract: String },
        4 => Unavailable { reason: String, extent: String },
        5 => Refused { construct: String, reason: String, order: u64 }
    }
    #[derive(Clone, Debug, PartialEq, Eq)]
    pub struct Evidence {
        pub component: String, pub supplying_hour: Option<i32>, pub status: Availability
    }
    #[derive(Clone, Debug, Default, PartialEq, Eq)]
    pub struct Header { pub viewing: Option<String> }
    #[derive(Clone, Debug, Default, PartialEq)]
    pub struct Music { pub weights: Vec<Option<f64>>, pub refusals: Vec<String> }
    #[derive(Clone, Debug, PartialEq)]
    pub struct Battle {
        pub key: u64, pub provinces: Vec<u32>, pub center: [f32; 2], pub radius: f32,
        pub divisions: usize, pub sub_units: BTreeMap<String, usize>
    }
    #[derive(Clone, Debug, Default, PartialEq)]
    pub struct Battles { pub battles: Vec<Battle>, pub refusals: Vec<String> }
    #[derive(Clone, Debug, PartialEq)]
    pub struct Impact {
        pub id: u64, pub province: u32, pub effect: u8,
        pub position: [f32; 3], pub bounds: [f32; 4]
    }
    #[derive(Clone, Debug, PartialEq, Eq)]
    pub struct Popup {
        pub sequence: u64, pub family: u8, pub province: u32, pub style: u8, pub text: Vec<u8>
    }
    #[derive(Clone, Debug, PartialEq)]
    pub enum PopupResult { 0 => Value { popup: Option<Popup> }, 1 => Refused { reason: String } }
    #[derive(Clone, Debug, PartialEq)]
    pub enum ImpactResult { 0 => Value { impact: Impact }, 1 => Refused { reason: String } }
    #[derive(Clone, Debug, PartialEq)]
    pub struct MapEvent {
        pub sequence: u64, pub family: u8, pub popup: PopupResult,
        pub explosion: Option<ImpactResult>
    }
    #[derive(Clone, Debug, PartialEq)]
    pub struct Interval {
        pub branch: u64, pub epoch: u64, pub from_hour: i32, pub to_hour: i32,
        pub first: u64, pub next: u64, pub in_flight: bool, pub coverage: Vec<bool>,
        pub coverage_refusals: Vec<String>, pub events: Vec<MapEvent>
    }
    #[derive(Clone, Debug, PartialEq)]
    pub enum MapTextResult { 0 => Value { interval: Interval }, 1 => Unavailable { reason: String } }
    #[derive(Clone, Debug, PartialEq)]
    pub struct MapText { pub view: u32, pub interval: MapTextResult }
    #[derive(Clone, Debug, PartialEq)]
    pub struct Fog {
        pub intel: Arc<Intel>, pub limitations: Vec<String>, pub header: Header,
        pub map_text: MapText, pub music: Option<Music>, pub battles: Option<Battles>
    }
    #[derive(Clone, Debug, PartialEq, Eq)]
    pub enum LayerResult {
        0 => Value { payload: Vec<u8> },
        1 => Failed { kind: String, display: String }
    }
    #[derive(Clone, Debug, PartialEq)]
    pub struct Snapshot {
        pub branch: u64, pub hour: i32, pub selector: String, pub content: [u8; 32],
        pub evidence: Vec<Evidence>, pub result: LayerResult
    }
}

pub fn identity<T: Product>(value: &T) -> io::Result<Identity> {
    let bytes = product_codec::encode(value)?;
    Ok(Identity {
        digest: {
            let mut digest = Sha256::new();
            digest.update(product_codec::schema_digest::<T>());
            digest.update(&bytes);
            digest.finalize().into()
        },
        bytes: u64::try_from(bytes.len())
            .map_err(|_| product_codec::invalid("display length exceeds u64"))?,
    })
}

#[derive(Clone, Debug)]
pub struct SnowMud {
    pub width: u32,
    pub height: u32,
    pub texels: Paged<u8>,
    pub unknown: Paged<u8>,
    pub province_snow: Paged<Option<i64>>,
    pub post_factors: Option<winter::SnowFactors>,
    pub build: Duration,
    pub summary: Summary,
    pub refresh: Option<Refresh>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Refresh {
    pub interval: i64,
    pub identity: u64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Summary {
    pub provinces: usize,
    pub complete: bool,
    pub with_snow: usize,
    pub shown_snow: usize,
    pub shown_mud: usize,
    pub missing_edges: usize,
}

product_codec::product! {
    impl Refresh { interval: i64, identity: u64 } default {}
    impl Summary {
        provinces: usize, with_snow: usize, shown_snow: usize,
        shown_mud: usize, missing_edges: usize, complete: bool,
    } default {}

}

impl Summary {
    pub fn line(&self) -> String {
        format!(
            "{} provinces{}, {} with snow, {} drawn snowed, {} drawn muddy{}",
            self.provinces,
            if self.complete { "" } else { " (incomplete)" },
            self.with_snow,
            self.shown_snow,
            self.shown_mud,
            if self.missing_edges == 0 {
                String::new()
            } else {
                format!(
                    ", {} retained snow/mud edge cells unavailable",
                    self.missing_edges
                )
            },
        )
    }
}

impl PartialEq for SnowMud {
    fn eq(&self, other: &Self) -> bool {
        self.width == other.width
            && self.height == other.height
            && self.texels == other.texels
            && self.unknown == other.unknown
            && self.province_snow == other.province_snow
            && self.summary == other.summary
            && self.refresh == other.refresh
            && match (&self.post_factors, &other.post_factors) {
                (None, None) => true,
                (Some(a), Some(b)) => a == b,
                _ => false,
            }
    }
}
impl Eq for SnowMud {}

impl Intel {
    pub fn new(texels: Vec<u8>, fog: bool) -> Self {
        let fogged_texels = texels.iter().filter(|&&byte| byte > 0).count();
        Self {
            texels: texels.into(),
            fog,
            fogged_texels,
        }
    }
    pub fn fogged_texels(&self) -> usize {
        self.fogged_texels
    }
}

pub mod winter {
    use super::*;
    #[derive(Clone, Debug, Default)]
    pub struct SnowFactors(pub(super) Paged<Option<f32>>);
    fn same(a: &Option<f32>, b: &Option<f32>) -> bool {
        a.map(f32::to_bits) == b.map(f32::to_bits)
    }
    impl SnowFactors {
        pub fn try_from_iter(
            len: usize,
            values: impl IntoIterator<Item = Option<f32>>,
        ) -> io::Result<Self> {
            Ok(Self(Paged::try_from_iter(len, values)?))
        }
        pub fn try_edited(
            &self,
            edits: impl IntoIterator<Item = io::Result<(usize, Option<f32>)>>,
        ) -> io::Result<Self> {
            Ok(Self(self.0.try_edited_results_by(edits, same)?))
        }
        pub fn ptr_eq(&self, other: &Self) -> bool {
            self.0.ptr_eq(&other.0)
        }
        pub fn changed_pages(&self, previous: &Self) -> Vec<usize> {
            self.0.changed_pages_by(&previous.0, same)
        }
        pub fn changed_page_indices<'a>(
            &'a self,
            previous: &'a Self,
        ) -> impl Iterator<Item = usize> + 'a {
            self.0.changed_page_indices_by(&previous.0, same)
        }
    }
    impl std::ops::Deref for SnowFactors {
        type Target = Paged<Option<f32>>;
        fn deref(&self) -> &Self::Target {
            &self.0
        }
    }
    impl std::ops::DerefMut for SnowFactors {
        fn deref_mut(&mut self) -> &mut Self::Target {
            &mut self.0
        }
    }
    impl PartialEq for SnowFactors {
        fn eq(&self, other: &Self) -> bool {
            self.0.eq_by(&other.0, same)
        }
    }
    impl Eq for SnowFactors {}
    impl From<Vec<Option<f32>>> for SnowFactors {
        fn from(values: Vec<Option<f32>>) -> Self {
            Self::try_from_iter(values.len(), values).expect("snow factor fixture admission")
        }
    }
    impl From<Arc<[Option<f32>]>> for SnowFactors {
        fn from(values: Arc<[Option<f32>]>) -> Self {
            Self::try_from_iter(values.len(), values.iter().copied())
                .expect("snow factor fixture admission")
        }
    }
    impl FromIterator<Option<f32>> for SnowFactors {
        fn from_iter<I: IntoIterator<Item = Option<f32>>>(values: I) -> Self {
            values.into_iter().collect::<Vec<_>>().into()
        }
    }
}
impl Product for winter::SnowFactors {
    const MIN_BYTES: usize = 8;
    fn encode(&self, out: &mut Vec<u8>) -> io::Result<()> {
        self.0.encode(out)
    }
    fn decode(input: &mut product_codec::Decoder<'_>) -> io::Result<Self> {
        Ok(Self(Paged::decode(input)?))
    }
    fn schema(schema: &mut product_codec::Schema) {
        Arc::<[Option<f32>]>::schema(schema);
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Intel {
    pub texels: Paged<u8>,
    pub fog: bool,
    pub fogged_texels: usize,
}

impl Product for Intel {
    const MIN_BYTES: usize = 17;
    fn encode(&self, out: &mut Vec<u8>) -> io::Result<()> {
        self.texels.encode(out)?;
        self.fog.encode(out)?;
        self.fogged_texels.encode(out)
    }
    fn decode(input: &mut product_codec::Decoder<'_>) -> io::Result<Self> {
        Ok(Self {
            texels: Paged::decode(input)?,
            fog: bool::decode(input)?,
            fogged_texels: usize::decode(input)?,
        })
    }
    fn schema(schema: &mut product_codec::Schema) {
        schema.field("struct");
        schema.field("Intel");
        schema.field("texels");
        schema.field("Vec<u8>");
        Vec::<u8>::schema(schema);
        schema.field("fog");
        schema.field("bool");
        bool::schema(schema);
        schema.field("fogged_texels");
        schema.field("usize");
        usize::schema(schema);
        schema.field("end");
    }
}
impl Product for SnowMud {
    const MIN_BYTES: usize = 75;
    fn encode(&self, out: &mut Vec<u8>) -> io::Result<()> {
        self.width.encode(out)?;
        self.height.encode(out)?;
        self.texels.encode(out)?;
        self.unknown.encode(out)?;
        self.province_snow.encode(out)?;
        self.post_factors.encode(out)?;
        self.refresh.encode(out)?;
        self.summary.encode(out)
    }
    fn decode(input: &mut product_codec::Decoder<'_>) -> io::Result<Self> {
        Ok(Self {
            width: u32::decode(input)?,
            height: u32::decode(input)?,
            texels: Paged::decode(input)?,
            unknown: Paged::decode(input)?,
            province_snow: Paged::decode(input)?,
            post_factors: Option::decode(input)?,
            refresh: Option::decode(input)?,
            summary: Summary::decode(input)?,
            build: Duration::ZERO,
        })
    }
    fn schema(schema: &mut product_codec::Schema) {
        schema.field("struct");
        schema.field("SnowMud");
        macro_rules! field {
            ($name:ident, $ty:ty) => {
                schema.field(stringify!($name));
                schema.field(stringify!($ty));
                <$ty>::schema(schema);
            };
        }
        field!(width, u32);
        field!(height, u32);
        field!(texels, Vec<u8>);
        field!(unknown, Vec<u8>);
        field!(province_snow, Vec<Option<i64>>);
        field!(post_factors, Option<winter::SnowFactors>);
        field!(refresh, Option<Refresh>);
        field!(summary, Summary);
        schema.field("end");
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct WeatherField {
    pub branch: u64,
    pub hour: i32,
    pub kinds: copy_index::CopyIndex<u32, usize>,
}
impl Product for WeatherField {
    const MIN_BYTES: usize = 20;
    fn encode(&self, out: &mut Vec<u8>) -> io::Result<()> {
        self.branch.encode(out)?;
        self.hour.encode(out)?;
        product_codec::put_count64(out, self.kinds.len())?;
        for (key, value) in self.kinds.iter() {
            key.encode(out)?;
            value.encode(out)?;
        }
        Ok(())
    }
    fn decode(input: &mut product_codec::Decoder<'_>) -> io::Result<Self> {
        let branch = u64::decode(input)?;
        let hour = i32::decode(input)?;
        let count = input.count64(u32::MIN_BYTES + usize::MIN_BYTES)?;
        let mut kinds = copy_index::CopyIndex::default();
        let mut prior = None;
        for _ in 0..count {
            let key = u32::decode(input)?;
            if prior.is_some_and(|previous| previous >= key) {
                return Err(invalid("product map keys are not strictly ordered"));
            }
            kinds = kinds.inserted(key, usize::decode(input)?)?;
            prior = Some(key);
        }
        Ok(Self {
            branch,
            hour,
            kinds,
        })
    }
    fn schema(schema: &mut product_codec::Schema) {
        schema.field("struct");
        schema.field("WeatherField");
        macro_rules! field {
            ($name:ident, $ty:ty) => {
                schema.field(stringify!($name));
                schema.field(stringify!($ty));
                <$ty>::schema(schema);
            };
        }
        field!(branch, u64);
        field!(hour, i32);
        field!(kinds, BTreeMap<u32, usize>);
        schema.field("end");
    }
}
