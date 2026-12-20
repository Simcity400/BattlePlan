pub use recording::Reader;
use recording::RunId;
use replay_recording::identity::{Identity, SessionStart};
use replay_data::scope::CaptureMode;
use replay_recording::control::ControlRecord;

pub const SESSION_FACTS: &str = "session facts";

pub trait Campaign: Send + Sync {
    fn reader(&self) -> &Reader;
    fn identity(&self) -> &Identity;
    fn sessions(&self) -> &[SessionStart];
    fn session_for(&self, run: RunId) -> Option<&SessionStart>;
    fn campaign_id(&self) -> &[u8];
    fn capture_mode(&self) -> CaptureMode;
    fn warnings(&self) -> &[String];
    fn partial(&self) -> Option<&ControlRecord>;
}
