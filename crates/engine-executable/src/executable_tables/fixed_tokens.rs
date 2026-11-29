use sha2::{Digest, Sha256};

pub struct ReferenceToken {
    pub id: u32,
    pub label: &'static str,
    digest: &'static str,
}

impl ReferenceToken {
    pub(super) fn verify_spelling(&self, spelling: &[u8]) -> Result<(), &'static str> {
        let digest: [u8; 32] = Sha256::new()
            .chain_update(self.id.to_le_bytes())
            .chain_update(spelling)
            .finalize()
            .into();
        if super::parse_digest(self.digest) == Some(digest) {
            Ok(())
        } else {
            Err("executable token disagrees with its reference spelling")
        }
    }
}

pub fn require<'a>(
    ids: &[u32],
    spelling: impl Fn(u32) -> Option<&'a [u8]>,
) -> Result<(), String> {
    for &id in ids {
        let at = IDS.binary_search(&id).map_err(|_| format!("no reference token row for {id:#x}"))?;
        let row = &ROWS[at];
        let reason = match spelling(id) {
            Some(bytes) => row.verify_spelling(bytes).err(),
            None => Some("token missing from LexicalTokens"),
        };
        if let Some(reason) = reason {
            return Err(format!("{} ({id:#x}): {reason}", row.label));
        }
    }
    Ok(())
}

pub fn require_keyword_rows(ids: &[u32]) -> Result<(), String> {
    let keywords = super::keywords();
    for &id in ids {
        let at = IDS.binary_search(&id).map_err(|_| format!("no reference token row for {id:#x}"))?;
        let row = &ROWS[at];
        let result = match &keywords {
            Ok(keywords) => keywords.reference_token(at).map_err(str::to_owned),
            Err(error) => Err(error.to_string()),
        };
        result.map_err(|reason| format!("{} ({id:#x}): {reason}", row.label))?;
    }
    Ok(())
}

macro_rules! reference_rows {
    ($($name:ident $id:literal $label:literal $digest:literal),* $(,)?) => {
        $(pub const $name: u32 = $id;)*
        pub const IDS: &[u32] = &[$($name),*];
        pub const ROWS: &[ReferenceToken] = &[$(
            ReferenceToken { id: $name, label: $label, digest: $digest },
        )*];
    };
}

reference_rows! {
    OPERATIVE_NAME 0x001b "operative name"
        "3eee0a71e2f0b202b2c581670f022c81dee645e1e5e5732fb1e6183a8994ecc9",
    OPERATIVE_TARGET 0x006b "operative target"
        "8d6d420fe1606994377f06b78c9e003bbd84f76632c6fca346a8a1cf8f796246",
    MARKET_NORMAL_PRICE 0x0077 "market normal price"
        "aa889d84c27a8709c95cb750d9135527006fac84b19d3434a9b929877d5536b6",
    NULL_DEFINITION 0x0165 "null definition"
        "6b8e9067486e2e4beecb35e55d3ff8f345f1f0921df5ca65ab46cdcedc691860",
    FIXED15 0x0167 "fixed15 formatter"
        "d1bf12dc8f436f6c07eff6ef09445e73e23e395ebc9868780915ccd3d2daff18",
    OPERATIVE_ASSIGNMENT 0x01b7 "operative assignment"
        "864b68b60da5e578437fdaf188fb56a58499e9d6a220ef2f18f6ee59717323f3",
    CONDITIONAL_EFFECT 0x27c3 "conditional effect"
        "efd82583fcae598c0195cab8fed3b586dccdaa3f295df676f424ce2bcf09b9c9",
    IDLE_RESEARCH 0x2a4e "idle research"
        "63a6ead5e4363ee34c75c59e8b974adf7ffa718744f7e51aa9fc646e3c12f38b",
    MAXIMUM_SPEED 0x2eb2 "maximum speed"
        "4ae59fa1b06d96b3528c8abbbaefdbd0f29d54514db1becbe09630e4dcab1b13",
    INFRASTRUCTURE 0x2fab "infrastructure"
        "2dd3f08600ffb276a2f84fa6d1e00c16b8d5a0e28910fed38104fc7bbf8bc1e3",
    PATROL_RADAR_CACHE 0x2fcd "patrol radar cache"
        "dfbd7923c61820b3a61c906bab7d264e139236f859a19f4d36b4e5a3a9e2edb3",
    POLITICAL_PARTY_EFFECT 0x3009 "political party effect"
        "a408b0f72f1cb3590bf6ab8f39e88812ef0d51b575900ba83e2d2f5a1ae25118",
    PATROL_AIR_CACHE 0x302f "patrol air cache"
        "9ce5b198a3886df980c892ade0d3ae697e9c2cad073e654a9eea2a50db94cca0",
    ELSE_EFFECT 0x36d3 "else effect"
        "1911d009c18ceed05346e462d91db8bc4d6370380b83932264b6f5242ef8dd97",
    ELSE_IF_EFFECT 0x38ed "else-if effect"
        "96b5e3d17a5f260b51ca27c9615239b112b06fef2970252a8a9572b959364931",
    PATROL_TARGET 0x3bad "patrol target"
        "7e28778f7472f0c233f7a798204a1bcf32f022a78359f4744dc44039025ef00a",
    MISSION_SPOTTING 0x3bb0 "naval mission spotting"
        "45a2264a0e326d1f7b2abaae0719314cff001b7dfe47b82fc488b478e61b7559",
    PATROL_CHANCE 0x3bc4 "patrol spotting chance"
        "1580413121a2cbd43a6ee2ead91f5247ea8bec3a8df416a73ca127b64134ef93",
    RAIDING_REGION 0x3c83 "raiding region"
        "314526effa4d49f880cf4b8d388a478ad7a28b1aaa494af5f5d9b87e3d49469b",
    OPERATIVE_NATIONALITIES 0x3d12 "operative nationalities"
        "c3372fbd9f11d1fd51d52346b4fa9790bc8d65632d973a8f151aba694966e6b9",
    OPERATIVE_BUILD_NETWORK 0x3d1a "operative build network"
        "cdebdcb6064cc7507a933f3392c0b0c7f14936d1ed60730c0bc00ade5a2cbecc",
    OPERATIVE_COUNTER_INTELLIGENCE 0x3d1b "operative counter-intelligence"
        "a1015d4515fcdbfdee41b5548453bf82bc0a195b5a7c1efc7a3a683c2b6187a7",
    DEPENDENT_OPTION_TOOLTIP 0x3ff4 "dependent option tooltip"
        "ebb19205a52fd527813ce11585904f8809f5ce000885c7a1cc23ee3069f7eaba",
    OPERATIVE_BOOST_IDEOLOGY 0x4b1c "operative boost ideology"
        "e89683a5bd5a5e3e9981a48801426c3b80a41d2e60315e8a0e2610b9df5800ab",
    OPERATIVE_CONTROL_TRADE 0x4b1d "operative control trade"
        "73875d886b3a0ca924c06370e416832aa9f7a3d5b01bb021c4d93398a9952eb5",
    OPERATIVE_DIPLOMATIC_PRESSURE 0x4b1e "operative diplomatic pressure"
        "da5d65676129bb9b0c8b4b347a2be5f1645807af1dd41e355d46b1df6cd5660f",
    OPERATIVE_PROPAGANDA 0x4b1f "operative propaganda"
        "90fdfd25b83a2be7c872b6bc8cbdb321e3b4c0d7769e8b0a88478e9a994b756b",
    OPERATIVE_QUIET_NETWORK 0x4b20 "operative quiet network"
        "3e8656606e6986d297328f59f35a1a393a124f925eef5fb3919511316197f79d",
    OPERATIVE_ROOT_OUT_RESISTANCE 0x4b21 "operative root out resistance"
        "7b25148c8d91d1b34657fb5b214082a969b3659c3dfd483ad79766a8ce812e04",
    OPERATIVE_RECRUITMENT_POOL 0x4b44 "operative recruitment pool"
        "a46faaba69f6f49a00deac7344cf569958fc0ff7477c709278feeeae8388f263",
    MARKET_LOW_PRICE 0x4ba5 "market low price"
        "5b2038d78b4e33687c4d4390eec6d318c62f46b318b5e774fe8fa963e11b5d70",
    MARKET_HIGH_PRICE 0x4ba7 "market high price"
        "479d14effc2aa0ababbd9a7bef7c4e384c3c507602fafed9abccdfd6cbb015e0",
    NUCLEAR_BOMB 0x4bf0 "nuclear bomb"
        "a344766c5c5af760cf43505eeb1b87d694001ffc05a50134b0be2e897fd4be96",
    THERMONUCLEAR_BOMB 0x4bf1 "thermonuclear bomb"
        "410570ee0e68abca9e47a1b29df0a95ad9bec279380cf28b9552b6300a501ad1",
    UNSELECTED 0x4c17 "unselected sentinel"
        "2784a1c30be9bb788e195baf2a4205c546f673af0d44c45d477a1f0911a01453",
    RAILWAY_TEMPLATE 0x4cc1 "railway building template"
        "d36e13bb9cbd0f95f8b1b04a428c3cc355eb19bd10fff219163460785e7b8323",
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fixed_token_rows_have_unique_ids_and_well_formed_reference_hashes() {
        assert!(IDS.is_sorted() && IDS.windows(2).all(|pair| pair[0] != pair[1]));
        for (&id, token) in IDS.iter().zip(ROWS) {
            assert_eq!(token.id, id);
            assert!(super::super::parse_digest(token.digest).is_some());
        }
    }
}
