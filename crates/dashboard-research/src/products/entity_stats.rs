use dashboard_base::{
    Source,
    products::{
        LoadContext,
        at_hour::{At, AtHour},
        game_text::EntityKind,
        politics_content::{PoliticsContent, politics_content},
    },
};
pub use dashboard_base::entity_stats::{EntityStat, EntityStats, entity_stats};
use replay_data::rows::TableId;
use replay_frame::frame::DecodedFrame;
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, io, sync::Arc};
#[cfg(any(test, feature = "export-types"))]
use ts_rs::TS;

#[cfg(test)]
mod tests;

pub struct EntityStatsAt;

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[cfg_attr(any(test, feature = "export-types"), derive(TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct EntityStatsParams {
    pub branch_id: String,
    pub kind: EntityKind,
    pub token: String,
}

pub struct Context {
    content: Result<Arc<PoliticsContent>, String>,
}

impl AtHour for EntityStatsAt {
    const KEY: &'static str = "content-entity-stats";
    const TITLE: &'static str = "Content entity stats";
    const CONTENT_DEPENDENT: bool = true;
    type Params = EntityStatsParams;
    const FIELDS: dashboard_base::products::Fields = dashboard_base::fields![branchId, kind, token];
    type Reply = EntityStats;
    type Context = Context;

    fn validate(params: &Self::Params) -> Result<(), &'static str> {
        params.branch_id.parse::<u64>().map_err(|_| "Invalid branch")?;
        if params.token.is_empty() {
            return Err("Entity stats need a content token");
        }
        Ok(())
    }

    #[cfg(any(test, feature = "export-types"))]
    fn types() -> Vec<String> {
        vec![EntityStatsParams::decl(), EntityStats::decl(), EntityStat::decl()]
    }


    fn tables(_params: &Self::Params) -> Vec<TableId> {
        Vec::new()
    }

    fn context(source: &Source, load: &LoadContext) -> io::Result<Self::Context> {
        let content = match load.content.as_ref() {
            Some(options) => politics_content(source, options).map_err(|error| format!("Recorded content is unavailable: {error}")),
            None => Err("Entity stats need the recorded content stack".to_owned()),
        };
        Ok(Context { content })
    }

    fn reply(_frame: &DecodedFrame, params: &Self::Params, at: &At<'_, Self::Context>) -> io::Result<Self::Reply> {
        match &at.context.content {
            Ok(content) => Ok(entity_stats(&content.catalogue, params.kind, &params.token)),
            Err(why) => Ok(EntityStats { kind: params.kind, token: params.token.clone(), stats: Vec::new(), refusals: BTreeMap::new(), unavailable: Some(why.clone()), warnings: Vec::new() }),
        }
    }
}
