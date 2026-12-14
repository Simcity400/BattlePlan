use sha2::{Digest, Sha256};

macro_rules! rows {
    ($($name:ident = $id:literal $label:literal $digest:literal,)*) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub enum FixedToken {
            $($name,)*
        }

        impl FixedToken {
            pub const ALL: &[Self] = &[$(Self::$name,)*];

            pub const fn id(self) -> u32 {
                match self {
                    $(Self::$name => $id,)*
                }
            }

            pub const fn label(self) -> &'static str {
                match self {
                    $(Self::$name => $label,)*
                }
            }

            pub const fn digest(self) -> [u8; 32] {
                match self {
                    $(Self::$name => const { digest($digest) },)*
                }
            }

            pub const fn mismatch(self) -> &'static str {
                match self {
                    $(Self::$name => concat!(
                        "fixed keyword withheld: ", $label,
                        " does not spell its reference word on this build"
                    ),)*
                }
            }

            pub const fn unproven(self) -> &'static str {
                match self {
                    $(Self::$name => concat!(
                        "fixed keyword withheld: ", $label,
                        " is unproven without its recorded spelling"
                    ),)*
                }
            }
        }
    };
}

const _: () = {
    let mut at = 1;
    while at < FixedToken::ALL.len() {
        assert!(FixedToken::ALL[at - 1].id() < FixedToken::ALL[at].id(), "rows are in number order");
        at += 1;
    }
};

impl FixedToken {
    pub fn spells(self, spelling: &[u8]) -> bool {
        let found: [u8; 32] = Sha256::new()
            .chain_update(self.id().to_le_bytes())
            .chain_update(spelling)
            .finalize()
            .into();
        found == self.digest()
    }

    pub fn verify(self, spelling: &[u8]) -> Result<(), &'static str> {
        if self.spells(spelling) { Ok(()) } else { Err(self.mismatch()) }
    }

    pub fn row(id: u32) -> Option<Self> {
        Self::ALL
            .binary_search_by_key(&id, |row| row.id())
            .ok()
            .map(|at| Self::ALL[at])
    }
}

const fn digest(hex: &str) -> [u8; 32] {
    const fn nibble(byte: u8) -> u8 {
        match byte {
            b'0'..=b'9' => byte - b'0',
            b'a'..=b'f' => byte - b'a' + 10,
            _ => panic!("a reference digest is lowercase hexadecimal"),
        }
    }
    let bytes = hex.as_bytes();
    assert!(bytes.len() == 64, "a reference digest has 64 digits");
    let mut out = [0; 32];
    let mut at = 0;
    while at < 32 {
        out[at] = nibble(bytes[2 * at]) << 4 | nibble(bytes[2 * at + 1]);
        at += 1;
    }
    out
}

rows! {
    OperativeName = 0x001b "operative name"
        "3eee0a71e2f0b202b2c581670f022c81dee645e1e5e5732fb1e6183a8994ecc9",
    OperativeTarget = 0x006b "operative target"
        "8d6d420fe1606994377f06b78c9e003bbd84f76632c6fca346a8a1cf8f796246",
    MarketNormalPrice = 0x0077 "market normal price"
        "aa889d84c27a8709c95cb750d9135527006fac84b19d3434a9b929877d5536b6",
    NullDefinition = 0x0165 "null definition"
        "6b8e9067486e2e4beecb35e55d3ff8f345f1f0921df5ca65ab46cdcedc691860",
    Fixed15Formatter = 0x0167 "fixed15 formatter"
        "d1bf12dc8f436f6c07eff6ef09445e73e23e395ebc9868780915ccd3d2daff18",
    OperativeAssignment = 0x01b7 "operative assignment"
        "864b68b60da5e578437fdaf188fb56a58499e9d6a220ef2f18f6ee59717323f3",
    ConditionalEffect = 0x27c3 "conditional effect"
        "efd82583fcae598c0195cab8fed3b586dccdaa3f295df676f424ce2bcf09b9c9",
    NavalBlockadeRelation = 0x27f8 "naval blockade relation"
        "34d45f5d5746a762a888c3c85d971e167027ba22e3366bbfbc02540cee5bbe86",
    HasResourcesInCollectionTrigger = 0x27fa "resources-in-collection trigger"
        "ba488b9ec3b877d506d6b0a0387cac285c6ba7832e41476ad57d1e7c10802858",
    CanBuildRailwayTrigger = 0x2828 "railway-building trigger"
        "9664a16cc20fa89bc6c89cfc1a4472f72595fabc735b0fe24be53716c2dfa259",
    AirBaseAccessRelation = 0x283a "air base access relation"
        "870c7468cff3e0e0b0fe3e317ac575920771e15159e92558bf413d1b4b1705fc",
    OfferAirBaseAccessRelation = 0x2855 "offered air base access relation"
        "81a81f385f69ecc75e335dce091dba1330bd6404dc9f446f7a9a74ff726ec16a",
    GuaranteeRelation = 0x28da "guarantee relation"
        "9f8fc1ccdf18bd7fd0615c19bad6abfdbde6192aa57a18901e3fecef606a8a55",
    MilitaryAccessRelation = 0x2934 "military access relation"
        "b049307e45a44b9acf7f9f56da26945edae2876231e6e192c6b14048b40a0eaa",
    HasRailwayConnectionTrigger = 0x2938 "railway-connection trigger"
        "66c152484aaf3bde96f0d6197b0a3591e64bc6301e1a6e0e0f57e785dd17d51c",
    IdleResearch = 0x2a4e "idle research"
        "63a6ead5e4363ee34c75c59e8b974adf7ffa718744f7e51aa9fc646e3c12f38b",
    ImproveRelationsRelation = 0x2cd7 "improve relations relation"
        "d456ba4e8765c1bcc964971dabf6d61c4ad229c66e5f30e21477d6a40fea7638",
    NetworkRecordStates = 0x2e3b "network record state count"
        "4315fc088b4af34ccaac15777c48e776dfe919f368b96b7ef74aac71090246de",
    MaximumSpeed = 0x2eb2 "maximum speed"
        "4ae59fa1b06d96b3528c8abbbaefdbd0f29d54514db1becbe09630e4dcab1b13",
    StateInfrastructureBuilding = 0x2fab "state infrastructure building"
        "2dd3f08600ffb276a2f84fa6d1e00c16b8d5a0e28910fed38104fc7bbf8bc1e3",
    NonAggressionPactRelation = 0x2fbc "non-aggression pact relation"
        "a6c0347692fd194cac1402da8acb1a7b51b0bfab88c462d43bad815db8b96737",
    OfferMilitaryAccessRelation = 0x2fc8 "offered military access relation"
        "4bbf4b0c2ee67ddfb5dd49b022dc050b7108fc731864df5a8b7e507970ca854b",
    PatrolRadarCache = 0x2fcd "patrol radar cache"
        "dfbd7923c61820b3a61c906bab7d264e139236f859a19f4d36b4e5a3a9e2edb3",
    PoliticalPartyEffect = 0x3009 "political party effect"
        "a408b0f72f1cb3590bf6ab8f39e88812ef0d51b575900ba83e2d2f5a1ae25118",
    PatrolAirCache = 0x302f "patrol air cache"
        "9ce5b198a3886df980c892ade0d3ae697e9c2cad073e654a9eea2a50db94cca0",
    SubjectRelation = 0x30d1 "subject relation"
        "1b24722eb06bc52025de1702ba7b7ee48dd0ad7bcbc5e301f1fe1c01fe48881d",
    BoostPartyPopularityRelation = 0x30ed "boost party popularity relation"
        "ba5985ee39ead81da2d1f46129e10f785ffa275a36dbe4ac462ebb28da779ade",
    LendLeaseRelation = 0x314a "lend-lease relation"
        "8916596b788d67280185877c9257ced2c6723078dc79bdd18ad5952f834242aa",
    HasResourcesRightsTrigger = 0x3164 "resource-rights trigger"
        "17ecc3c41b87e2a08e8d0d8e19643eee3ecba49803f5ddaa8b76368aa3b989b9",
    CountInCollectionTrigger = 0x31c7 "count-in-collection trigger"
        "cee7d43ed6c63d1b563beba48cdbbeacea8168557e7e7f7f95d2577a4e2e6173",
    EmbargoRelation = 0x3274 "embargo relation"
        "123cfc777a02b68182935b7b798de6e5668310264922a2171fc8daed9da12bfa",
    HasAvailableIdeaWithTraitsTrigger = 0x3366 "available-idea-with-traits trigger"
        "d13b123a56a034244a0c85256714cf5f4722941be898ab257f72e45280aa3c39",
    OperativeCapturedAssignment = 0x336c "operative captured assignment literal"
        "6b099f53021c0ab02d8a6f74c8a35cfa2091b5fda85298a7996ae6342e1aabbf",
    EquipmentPurchaseRelation = 0x33e8 "equipment purchase relation"
        "d3024cfec4dabe4373f0bd3267e783e1016239be97d2a3bdd60ba294df5cd498",
    NukeSerialType = 0x34cd "nuke serial type"
        "cf4d13d92bcdcde8f845809da3e7de492e9175cd8f9d80e22166ffe8d14ae46e",
    MarketAccessRightsRelation = 0x3580 "market access rights relation"
        "7e8017526f13c859f9544554a1c396de9a5f73b5752ae6c2ce50fe94e07b56de",
    ElseEffect = 0x36d3 "else effect"
        "1911d009c18ceed05346e462d91db8bc4d6370380b83932264b6f5242ef8dd97",
    HasLicenseTrigger = 0x37b9 "licence trigger"
        "0be3380f68fb9e10cd5fab0231779471fea087d39fe645f5b820a26fa12e3a35",
    AnyProvinceBuildingLevelTrigger = 0x37dc "province-building-level trigger"
        "42a0b701cf29e2cfe13b68bf57f98722c15cac5d849515763f500c84f8724d0e",
    AmountTakenIdeasTrigger = 0x37f7 "taken-ideas trigger"
        "5662908460434518f0d69659d633c6644d244370c78d498d3d0ba0db3f03f876",
    WarRelation = 0x380a "war relation"
        "2a87209301a56edf36a37cdf15e561b9dad93cf6efab44860772d4e4cdb95c9f",
    AttacheRelation = 0x38d9 "attaché relation"
        "05357c3add310474d22ad09347bae9fad8c9e88bc50278769d424983ba1a4503",
    ElseIfEffect = 0x38ed "else-if effect"
        "96b5e3d17a5f260b51ca27c9615239b112b06fef2970252a8a9572b959364931",
    OperativeMissionAssignment = 0x394c "operative mission assignment literal"
        "eaab337254d7995fa72d2ad1a80552b251170a78ec7f25bf76b06e441aec3ffe",
    NumPlanesStationedInRegionsTrigger = 0x39ce "planes-in-regions trigger"
        "85171660b19d796fa53f4bffba62709f7d3c78162a407559ca896f9960ddf61d",
    ArmyManpowerInStateTrigger = 0x39e7 "army-manpower-in-state trigger"
        "68c5e5648dc21da62f6b1269cba1c2ef52e690031651fd10fd730bd3a41eaa4f",
    DivisionsInBorderStateTrigger = 0x3a2b "divisions-in-border-state trigger"
        "c95adfc85558c6876e54a4504e6141e60a0f5802b58c9f7076756f9c4a623b26",
    DockingRightsRelation = 0x3afa "docking rights relation"
        "899a0703e052e45d0027955628728e8bef0c0a546a9da0025cb3b9a814dffa56",
    OfferDockingRightsRelation = 0x3afb "offered docking rights relation"
        "0ed68c3188f046ee91fdc0b246e894621a04e1f3fb626c4043ebf9bd5332448e",
    PatrolTarget = 0x3bad "patrol target"
        "7e28778f7472f0c233f7a798204a1bcf32f022a78359f4744dc44039025ef00a",
    NavalMissionSpotting = 0x3bb0 "naval mission spotting"
        "45a2264a0e326d1f7b2abaae0719314cff001b7dfe47b82fc488b478e61b7559",
    PatrolSpottingChance = 0x3bc4 "patrol spotting chance"
        "1580413121a2cbd43a6ee2ead91f5247ea8bec3a8df416a73ca127b64134ef93",
    NonDamagedBuildingLevelTrigger = 0x3be4 "undamaged-building-level trigger"
        "913ae671ffe66830d2cd56f44a92605882ca440772c43d60c5e5f25ccd5fb36d",
    NavalStrengthComparisonTrigger = 0x3c75 "naval-strength-comparison trigger"
        "417be1d5d1d3d1178998b14243155ed35358489a42dce4b97f7cde847d9c8de0",
    RaidingRegion = 0x3c83 "raiding region"
        "314526effa4d49f880cf4b8d388a478ad7a28b1aaa494af5f5d9b87e3d49469b",
    IsPowerBalanceInRangeTrigger = 0x3cbd "power-balance-range trigger"
        "fc27dd951ae5e8e0777a47faebf74d108a4872447a265c54354c0bb4d52c11b3",
    HasPowerBalanceTrigger = 0x3cbe "power-balance trigger"
        "d05a3a448b5bf9b4ffb81e9ab87ce27e15805be84055a50cc17c51f78537d34c",
    PowerBalanceValueTrigger = 0x3cc0 "power-balance-value trigger"
        "a3be52c133a8c17f367b313e143d322843fb4fe9ad44fdec1b56dac9073b6ac9",
    PowerBalanceDailyChangeTrigger = 0x3cc1 "power-balance-daily-change trigger"
        "0c67e58e510f715f9be6f9dc516dd5f28fdf89dab23adadeb1ddde47d990771d",
    IsPowerBalanceSideActiveTrigger = 0x3cce "power-balance-side trigger"
        "bb36cb828b6840c8f9f4f28f4b457639cdac961ca22a2ae8d14ab0a6dd6e8f06",
    HasPowerBalanceModifierTrigger = 0x3ccf "power-balance-modifier trigger"
        "e54f5ed5853228bc64e39d27f9f485ff1152e8028a7caefd8794c2914b04b6eb",
    OperativeNationalities = 0x3d12 "operative nationalities"
        "c3372fbd9f11d1fd51d52346b4fa9790bc8d65632d973a8f151aba694966e6b9",
    OperativeBuildNetwork = 0x3d1a "operative build network"
        "cdebdcb6064cc7507a933f3392c0b0c7f14936d1ed60730c0bc00ade5a2cbecc",
    OperativeCounterIntelligence = 0x3d1b "operative counter-intelligence"
        "a1015d4515fcdbfdee41b5548453bf82bc0a195b5a7c1efc7a3a683c2b6187a7",
    NetworkRecordGainFactor = 0x3d2b "network record gain factor"
        "06ab3c9b18a6e43da80e27fc06402fbff03c01a4730fd9290eb448b7cc4c6d34",
    PowerBalanceWeeklyChangeTrigger = 0x3e53 "power-balance-weekly-change trigger"
        "0f56226a767d0e3bf3eaa0b222565316590e94d41e1e1681699a35a0e0d039b7",
    CareerProfileCheckRatioTrigger = 0x3e81 "career-profile-ratio trigger"
        "e961a55c1eacc50d5cfaef0306ccbd1cd19c32d192e3d185d4e5901b79670aa1",
    CareerProfileCheckPlaythroughRatioTrigger = 0x3f14 "career-profile-playthrough-ratio trigger"
        "681f4ad7bf6117a7f57c264e30092adf6e4a2164c073cd93dbdf1c3fb2a493a9",
    DependentOptionTooltip = 0x3ff4 "dependent option tooltip"
        "ebb19205a52fd527813ce11585904f8809f5ce000885c7a1cc23ee3069f7eaba",
    CollectionContainsTrigger = 0x40df "collection-contains trigger"
        "55d71c780fa36313f4d01114eafcf99fc0bc036bd94e6b627f30a130ef316f9e",
    AnyStateOfTrigger = 0x4363 "any-state-of trigger"
        "5efe8ada04c93aabb53a55dd94c0b91af025d3ad1b31bb42c32146bc31a4a850",
    AnyCollectionElementTrigger = 0x474b "any-collection-element trigger"
        "bd1dd1d57134bb26938b942823b463a687d2c894945fb1efe42fc115e755ba7d",
    AllCollectionElementsTrigger = 0x474c "all-collection-elements trigger"
        "0bddb7dfc03b8653f4c8cb1dc528dc340b9db52dd044cd862aee54d41c171337",
    AllCountryOfTrigger = 0x47b9 "all-country-of trigger"
        "2a16770634829ccaab27f3f2b99b346dbaae0faebb6e5a05ff32f21c2a12d614",
    AnyCountryOfTrigger = 0x4967 "any-country-of trigger"
        "b27b58206f06d4660ca52a2b550bbc1a900c2989a66d1b178493d4b47ddeafc3",
    AnyCountryWithOriginalTagOfTrigger = 0x49da "any-country-with-original-tag-of trigger"
        "ac7009c96442909ce95808a517cc0a6c8f2ffd51a7072a9b4f047cd92b563f41",
    AnyOtherCountryOfTrigger = 0x49db "any-other-country-of trigger"
        "45a1889eddd2c755ca68d0d7e2996db90cb452e5a7681697fda0976324ea8d9b",
    AnyOtherCountryWithOriginalTagOfTrigger = 0x49dc "any-other-country-with-original-tag-of trigger"
        "f880d709102315517244ac916838703923dd03bc99b246ef2383c57859252847",
    OperativeOperationAssignment = 0x4a50 "operative operation assignment literal"
        "ea80f6217db3baff3ef9325a636e89dcdd8b04c96a1bfdef84581a330f850e54",
    OperativeIdleAssignment = 0x4a51 "operative idle assignment literal"
        "13703ab8f4707dcd2125380fab24db320e92b0cff263c8d59084e68684674d6b",
    OperativeTrainingAssignment = 0x4a52 "operative training assignment literal"
        "7b152b7100319b1e92502b8a85574f12d9134ba13f20396b759ad33b0b3f3456",
    OperativeHidingAssignment = 0x4a53 "operative hiding assignment literal"
        "7ef786873ac67e82285208b8b60afa1bb196907914618a3df902ff6a907e0d25",
    OperativeBoostIdeology = 0x4b1c "operative boost ideology"
        "e89683a5bd5a5e3e9981a48801426c3b80a41d2e60315e8a0e2610b9df5800ab",
    OperativeControlTrade = 0x4b1d "operative control trade"
        "73875d886b3a0ca924c06370e416832aa9f7a3d5b01bb021c4d93398a9952eb5",
    OperativeDiplomaticPressure = 0x4b1e "operative diplomatic pressure"
        "da5d65676129bb9b0c8b4b347a2be5f1645807af1dd41e355d46b1df6cd5660f",
    OperativePropaganda = 0x4b1f "operative propaganda"
        "90fdfd25b83a2be7c872b6bc8cbdb321e3b4c0d7769e8b0a88478e9a994b756b",
    OperativeQuietNetwork = 0x4b20 "operative quiet network"
        "3e8656606e6986d297328f59f35a1a393a124f925eef5fb3919511316197f79d",
    OperativeRootOutResistance = 0x4b21 "operative root out resistance"
        "7b25148c8d91d1b34657fb5b214082a969b3659c3dfd483ad79766a8ce812e04",
    OperativeRecruitmentPool = 0x4b44 "operative recruitment pool"
        "a46faaba69f6f49a00deac7344cf569958fc0ff7477c709278feeeae8388f263",
    OperativeRecruitable = 0x4b45 "operative recruitable list"
        "04dc86ac11a84ad3eae68ecd1508e7edf83384430a526a5fdd48490addd49c3c",
    OperativeRecruitableWithoutSpyMaster = 0x4b54 "operative recruitable list without spy master"
        "885517dd3399dbb882f3a7a0637256f78fe2dcd177b23a72eb47320269e348ee",
    NetworkRecordDetectionFactor = 0x4b56 "network record detection factor"
        "dc033fc75cf8ab4a9ef11e83e86d6b9745a47ba36920edb64481de5715bc1159",
    NetworkRecordDetection = 0x4b58 "network record detection"
        "e0390e209e9dbb8fae46697ad6e4aff68f4116a7051a63a4f8208b18c41ce951",
    LicenceProductionAccessRelation = 0x4b83 "licence production access relation"
        "cc06d2a50689af46e16094838f8f1f4ebb60de115600b6f3a46579004a04ecb3",
    MarketLowPrice = 0x4ba5 "market low price"
        "5b2038d78b4e33687c4d4390eec6d318c62f46b318b5e774fe8fa963e11b5d70",
    MarketHighPrice = 0x4ba7 "market high price"
        "479d14effc2aa0ababbd9a7bef7c4e384c3c507602fafed9abccdfd6cbb015e0",
    NuclearBomb = 0x4bf0 "nuclear bomb"
        "a344766c5c5af760cf43505eeb1b87d694001ffc05a50134b0be2e897fd4be96",
    ThermonuclearBomb = 0x4bf1 "thermonuclear bomb"
        "410570ee0e68abca9e47a1b29df0a95ad9bec279380cf28b9552b6300a501ad1",
    NetworkRecordWorth = 0x4bfe "network record worth"
        "30df195177efe0eddade2d02a59624f3c8eb4bc092519a8c3d102cf86d32b960",
    Unselected = 0x4c17 "unselected sentinel"
        "2784a1c30be9bb788e195baf2a4205c546f673af0d44c45d477a1f0911a01453",
    CollectionSizeTrigger = 0x4c9d "collection-size trigger"
        "a1389d967a6362d38cde26c0c1d13ed15f758ffa92c910f9272220f55383bc52",
    HasAllowedIdeaWithTraitsTrigger = 0x4cbb "allowed-idea-with-traits trigger"
        "e5213b8b91d3a1dc23300d45962d8d477d8f1ec8ed8862a9535b8c6ad72503e4",
    RailwayBuildingTemplate = 0x4cc1 "railway building template"
        "d36e13bb9cbd0f95f8b1b04a428c3cc355eb19bd10fff219163460785e7b8323",
    NumDivisionsInStatesTrigger = 0x4d7e "divisions-in-states trigger"
        "f8736cc5229ba1dd22252c05bad2607b66db1065e75dcf290e9d015d4e034fb8",
    NumBattalionsInStatesTrigger = 0x4d7f "battalions-in-states trigger"
        "12020bfb5c139ba65e07e85cfc0c6ba87ca0891364ca67b3cdc75e896e423d43",
}
