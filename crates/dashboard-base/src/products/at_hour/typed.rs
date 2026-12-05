use dashboard_follow::panel::{PanelData, TypedReply};
use serde::Serialize;
use serde_json::Value;
use std::{any::Any, sync::Arc};
pub struct TypedAt<R> {
    pub reply: Arc<R>,
    pub live: Option<Arc<Value>>,
    pub date: Option<(fn(&mut Value, i32), i32)>,
    pub version: u64,
}

impl<R> Clone for TypedAt<R> {
    fn clone(&self) -> Self {
        Self { reply: Arc::clone(&self.reply), live: self.live.clone(), date: self.date, version: self.version }
    }
}

#[derive(Serialize)]
struct WithLive<'a, R> {
    #[serde(flatten)]
    reply: &'a R,
    #[serde(skip_serializing_if = "Option::is_none")]
    live: Option<&'a Value>,
}

impl<R: Serialize + Send + Sync + 'static> TypedReply for TypedAt<R> {
    fn json(&self) -> PanelData {
        let mut value = serde_json::to_value(WithLive { reply: &*self.reply, live: self.live.as_deref() }).map_err(|error| error.to_string())?;
        if let Some((date, hour)) = self.date { date(&mut value, hour); }
        Ok(value)
    }
    fn version(&self) -> u64 { self.version }
    fn as_any(&self) -> &dyn Any { self }
    fn as_any_mut(&mut self) -> &mut dyn Any { self }
}
pub struct TypedRefusal {
    pub reason: String,
    pub version: u64,
}

impl TypedReply for TypedRefusal {
    fn json(&self) -> PanelData { Err(self.reason.clone()) }
    fn version(&self) -> u64 { self.version }
    fn as_any(&self) -> &dyn Any { self }
    fn as_any_mut(&mut self) -> &mut dyn Any { self }
}
