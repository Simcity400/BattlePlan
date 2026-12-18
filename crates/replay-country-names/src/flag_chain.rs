use replay_data::{country_flags::original_tag_of, rows::Recorded};

#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Chain {
    pub candidates: Vec<String>,
    pub refusal: Option<String>,
}

const ART_KEY: &str = "flag-chain/1/";

impl Chain {
    pub fn art_key(&self) -> Option<String> {
        if self.candidates.is_empty() || self.candidates.iter().any(|key| key.is_empty() || key.contains(';')) {
            return None;
        }
        Some(format!("{ART_KEY}{}", self.candidates.join(";")))
    }

    pub fn from_art_key(key: &str) -> Option<Self> {
        let candidates: Vec<String> = key.strip_prefix(ART_KEY)?.split(';').map(str::to_owned).collect();
        candidates.iter().all(|key| !key.is_empty()).then_some(Self { candidates, refusal: None })
    }
}

pub struct Operands<'a> {
    pub cosmetic: Result<&'a str, String>,
    pub original: Result<&'a str, String>,
    pub group: Result<Option<&'a str>, String>,
}

impl<'a> Operands<'a> {
    pub fn of(
        owner: u32,
        own: &'a [u8],
        appearance: Option<(&'a [u8], &'a Recorded<Option<i32>>, &'a Recorded<Option<Vec<u8>>>)>,
        ruling: Option<Option<u32>>,
        token: Option<&'a [u8]>,
    ) -> Self {
        let missing = || format!("country {owner} flag needs its country appearance row");
        Self {
            cosmetic: appearance.ok_or_else(missing).and_then(|(cosmetic, _, _)| {
                std::str::from_utf8(cosmetic)
                    .map_err(|_| "country cosmetic tag is not UTF-8".to_owned())
            }),
            original: appearance
                .ok_or_else(missing)
                .and_then(|(_, reference, original)| original_tag_of(reference, original, own)),
            group: group(owner, ruling, token),
        }
    }

    pub fn chain(self) -> Chain {
        let candidates = match (&self.cosmetic, &self.group) {
            (Ok(cosmetic), Ok(group)) => crate::country_names::flag_keys(
                self.original.as_ref().ok().copied(),
                cosmetic,
                *group,
            ),
            _ => Vec::new(),
        };
        let refusal = self
            .cosmetic
            .err()
            .or_else(|| self.group.err())
            .or_else(|| self.original.err());
        Chain {
            candidates,
            refusal,
        }
    }
}

fn group(
    owner: u32,
    ruling: Option<Option<u32>>,
    token: Option<&[u8]>,
) -> Result<Option<&str>, String> {
    let ruling = ruling.ok_or_else(|| format!("country {owner} flag needs its Politics row"))?;
    let ruling =
        ruling.ok_or_else(|| format!("country {owner} flag has a null ruling-party pointer"))?;
    let token = token.ok_or_else(|| {
        format!("country {owner} flag needs political parties ruling group {ruling}")
    })?;
    std::str::from_utf8(token)
        .map(Some)
        .map_err(|_| format!("country {owner} flag ruling group is not UTF-8"))
}
