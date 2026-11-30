use std::{
    collections::BTreeMap,
    io,
    path::Path,
    sync::{Arc, Mutex},
    thread,
};

pub fn install_follow(send: impl Fn(u8, Vec<u8>, u64) + Send + 'static) -> io::Result<bool> {
    let budget = dashboard_follow::lead::budget();
    let push = Arc::new(dashboard_follow::push::Push::with_budget(Arc::clone(&budget)));
    let drained = Arc::clone(&push);
    thread::Builder::new().name("follow push".into()).spawn(move || {
        while let Some((kind, bytes, session)) = drained.take_sent() {
            send(kind, bytes, session);
        }
    })?;
    Ok(dashboard_follow::registry::install(Arc::new(FollowPlayheads {
        push,
        budget,
        hosts: Mutex::default(),
        building: Mutex::default(),
        private: false,
    })))
}

pub fn install_export_follow(send: impl Fn(u8, Vec<u8>, u64) + Send + 'static) -> io::Result<bool> {
    let budget = dashboard_follow::lead::export_budget();
    let push = Arc::new(dashboard_follow::push::Push::with_budget(Arc::clone(&budget)));
    let drained = Arc::clone(&push);
    thread::Builder::new().name("export follow push".into()).spawn(move || {
        while let Some((kind, bytes, session)) = drained.take_sent() {
            send(kind, bytes, session);
        }
    })?;
    Ok(dashboard_follow::registry::install_export(Arc::new(FollowPlayheads {
        push,
        budget,
        hosts: Mutex::default(),
        building: Mutex::default(),
        private: true,
    })))
}

type FollowHost = dashboard_follow::host::PlayheadHost<crate::playhead_host::Entry>;

type FollowKey = (String, u64, i32, Option<u32>);

struct FollowPlayheads {
    push: Arc<dashboard_follow::push::Push>,
    budget: Arc<playhead::ByteBudget>,
    hosts: Mutex<BTreeMap<FollowKey, std::sync::Weak<FollowHost>>>,
    building: Mutex<BTreeMap<FollowKey, std::sync::Weak<Mutex<()>>>>,
    private: bool,
}

impl FollowPlayheads {
    fn hosted(&self, key: &FollowKey) -> Option<Arc<FollowHost>> {
        let mut hosts = self.hosts.lock().unwrap_or_else(|error| error.into_inner());
        hosts.retain(|_, host| host.strong_count() > 0);
        hosts.get(key).and_then(std::sync::Weak::upgrade)
    }

    fn gate(&self, key: &FollowKey) -> Arc<Mutex<()>> {
        let mut building = self.building.lock().unwrap_or_else(|error| error.into_inner());
        building.retain(|_, gate| gate.strong_count() > 0);
        if let Some(gate) = building.get(key).and_then(std::sync::Weak::upgrade) {
            return gate;
        }
        let gate = Arc::new(Mutex::new(()));
        building.insert(key.clone(), Arc::downgrade(&gate));
        gate
    }
}

impl dashboard_follow::registry::Playheads for FollowPlayheads {
    fn credit(&self, session: u64, released: u64) {
        self.push.credit(session, released);
    }

    fn restart(&self) -> u64 {
        self.push.restart()
    }

    fn open(&self, path: &Path, branch: u64, clock: i32, route: Option<u32>) -> Result<Arc<dyn dashboard_follow::registry::Hosted>, String> {
        let push = &self.push;
        if let Some(failed) = push.failed() {
            return Err(failed);
        }
        let recording = replay_recording::columnar_frames::Recording::open_path_as(path, replay_recording::columnar_frames::Open::Saved).map_err(|error| error.to_string())?;
        let capture = replay_data::scope::CaptureMode::from_byte(recording.root().identity.capture_mode).map_err(|error| error.to_string())?;
        let key = (crate::playhead_host::units::name(&recording), branch, clock, route);
        if let Some(host) = self.hosted(&key) {
            return Ok(host as Arc<dyn dashboard_follow::registry::Hosted>);
        }
        let gate = self.gate(&key);
        let _building = gate.lock().unwrap_or_else(|error| error.into_inner());
        if let Some(host) = self.hosted(&key) {
            return Ok(host as Arc<dyn dashboard_follow::registry::Hosted>);
        }
        let (units, _) = crate::playhead_host::units::at_path(path, Some(branch)).map_err(|error| error.to_string())?;
        let entry = if self.private {
            crate::playhead_host::open_private(units, crate::playhead_host::settings(), crate::playhead_host::Side::Follow)
        } else {
            crate::playhead_host::open_clocked(units, crate::playhead_host::settings(), clock, crate::playhead_host::Side::Follow)
        }
        .map_err(|error| error.to_string())?;
        entry.set_capture(capture);
        let follow = route.map_or_else(|| dashboard_follow::Follow::new(clock), |route| dashboard_follow::Follow::with_route(clock, route));
        let out = Arc::clone(push);
        let hook = follow.hook(Box::new(move |stats, message| {
            if let Some(message) = message { out.offer_from(stats.session, dashboard_follow::push::FOLLOW, message.bytes); }
        }));
        let held = dashboard_follow::host::held_tables(&**entry.pages(), entry.kinds().len());
        let host = dashboard_follow::host::PlayheadHost::new_with_budget(Arc::clone(&entry), crate::playhead_host::Entry::playhead, crate::playhead_host::Entry::follow_anchor, follow, held, Arc::clone(&self.budget)).map_err(|error| error.to_string())?;
        let hook = entry.hooks().add(hook);
        let rows = Arc::new(FollowRows { entry, branch, hook, views: std::sync::Mutex::new(std::sync::Weak::new()), on_publish: std::sync::Mutex::new(None) });
        host.show_panels(rows, Arc::clone(push));
        self.hosts.lock().unwrap_or_else(|error| error.into_inner()).insert(key, Arc::downgrade(&host));
        Ok(host as Arc<dyn dashboard_follow::registry::Hosted>)
    }
}

struct FollowRows {
    hook: u64,
    entry: Arc<crate::playhead_host::Entry>,
    branch: u64,
    views: std::sync::Mutex<std::sync::Weak<crate::playhead_host::views::apart::Following>>,
    on_publish: std::sync::Mutex<Option<dashboard_follow::panel::Wake>>,
}

impl Drop for FollowRows {
    fn drop(&mut self) {
        self.entry.hooks().remove(self.hook);
    }
}

impl dashboard_follow::panel::PanelRows for FollowRows {
    fn reader(&self, tables: &[replay_data::rows::TableId]) -> io::Result<Box<dyn dashboard_follow::panel::PanelReader>> {
        use crate::playhead_host::views::{Need, Pace, apart::Following};
        let (following, created) = {
            let mut held = self.views.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            match held.upgrade() {
                Some(following) => (following, false),
                None => {
                    let following = Arc::new(Following::open(&self.entry, self.branch)?);
                    *held = Arc::downgrade(&following);
                    (following, true)
                }
            }
        };
        if created
            && let Some(wake) = self.on_publish.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
        {
            following.views().set_on_publish(wake);
        }
        let reader = following.views().reader_at("follow panel", &tables.iter().copied().map(Need::every).collect::<Vec<Need>>(), Pace::Step);
        Ok(Box::new(FollowRowReader { reader, entry: Arc::clone(&self.entry), _following: following }))
    }

    fn on_publish(&self, wake: dashboard_follow::panel::Wake) {
        *self.on_publish.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(Arc::clone(&wake));
        let following = self.views.lock().unwrap_or_else(std::sync::PoisonError::into_inner).upgrade();
        if let Some(following) = following {
            following.views().set_on_publish(wake);
        }
    }
}

struct FollowRowReader {
    reader: crate::playhead_host::views::Reader,
    entry: Arc<crate::playhead_host::Entry>,
    _following: Arc<crate::playhead_host::views::apart::Following>,
}

impl dashboard_follow::panel::PanelReader for FollowRowReader {
    fn through_seek(&self, frame: &Arc<replay_frame::frame::DecodedFrame>) -> Option<(replay_data::Hour, u64)> {
        self.reader.through_seek(Arc::as_ptr(frame))
    }

    fn frame(&self) -> Option<Arc<replay_frame::frame::DecodedFrame>> {
        self.reader.frame()
    }

    fn stopped(&self) -> Option<(replay_data::Hour, String)> {
        let playhead = self.entry.playhead();
        let error = playhead.error()?;
        let head = playhead.head(std::time::Instant::now());
        Some((self.reader.frame().map_or(head, |frame| frame.hour.min(head)), error))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FAILURE: &str = "the follow test's recording could not be read";

    struct Breaking {
        inner: Arc<dyn playhead::pages::Pages>,
        runs: Vec<BreakingRun>,
    }

    struct BreakingRun {
        inner: Arc<dyn playhead::pages::Pages>,
        run: usize,
        broken: Arc<std::sync::atomic::AtomicBool>,
    }

    impl replay_columnar::unit::reader::Extents for BreakingRun {
        fn read_at(&self, offset: u64, length: usize, out: &mut Vec<u8>) -> io::Result<()> {
            if self.broken.load(std::sync::atomic::Ordering::Acquire) {
                return Err(io::Error::other(FAILURE));
            }
            self.inner.extents(self.run).read_at(offset, length, out)
        }
    }

    impl playhead::pages::Pages for Breaking {
        fn extents(&self, run: usize) -> &dyn replay_columnar::unit::reader::Extents {
            &self.runs[run]
        }

        fn runs(&self) -> &[playhead::pages::Run] {
            self.inner.runs()
        }

        fn table_entry(&self, run: usize, block: usize, table: usize) -> std::io::Result<playhead::pages::EntryRef> {
            self.inner.table_entry(run, block, table)
        }

        fn held_tables(&self, tables: usize) -> Vec<bool> {
            self.inner.held_tables(tables)
        }

        fn written_tables(&self, runs: &[usize], tables: usize) -> Vec<playhead::pages::TableWritten> {
            self.inner.written_tables(runs, tables)
        }

        fn table_has_activity(&self, table: usize) -> bool {
            self.inner.table_has_activity(table)
        }

        fn kinds(&self, table: usize) -> Option<&[replay_columnar::state::Kind]> {
            self.inner.kinds(table)
        }

        fn held(&self, table: usize) -> usize {
            self.inner.held(table)
        }

        fn format(&self) -> u16 {
            self.inner.format()
        }
    }

    #[test]
    fn a_follow_panel_reports_its_playheads_read_error_at_its_last_rows_and_its_last_reader_retires_the_store() {
        use crate::playhead_host::views::tests::{RECORDING, hourly_steps, record};
        use dashboard_follow::panel::PanelRows as _;
        let broken = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let mut units = record("follow panel stops", 2 * replay_columnar::unit::BLOCK);
        let runs = (0..units.pages.runs().len()).map(|run| BreakingRun { inner: Arc::clone(&units.pages), run, broken: Arc::clone(&broken) }).collect();
        units.pages = Arc::new(Breaking { inner: Arc::clone(&units.pages), runs });
        let entry = crate::playhead_host::open_clocked(units, hourly_steps(), 0, crate::playhead_host::Side::Follow).unwrap();
        entry.set_capture(replay_data::scope::CaptureMode::Full);
        entry.playhead().seek(1);
        let rows = FollowRows { hook: entry.hooks().add(Box::new(|_, _| {})), entry: Arc::clone(&entry), branch: RECORDING.branch, views: std::sync::Mutex::new(std::sync::Weak::new()), on_publish: std::sync::Mutex::new(None) };
        let panel = rows.reader(&[replay_data::rows::TableId::Countries]).unwrap();
        let following = rows.views.lock().unwrap().clone();
        assert!(following.upgrade().is_some(), "the panel's reader holds the store it reads");
        assert_eq!(panel.stopped(), None);
        entry.playhead().wait_for(|| panel.frame().is_some_and(|frame| frame.hour == 1)).unwrap();

        broken.store(true, std::sync::atomic::Ordering::Release);
        entry.playhead().seek(1_000);
        let error = entry.playhead().wait_for(|| false).expect_err("the playhead stops on the failed read");
        assert!(error.contains(FAILURE), "the playhead's error: {error}");
        let (hour, reason) = panel.stopped().expect("a stopped playhead stops the panel");
        assert_eq!(hour, 1, "the hour of the last rows the panel was given");
        assert_eq!(reason, error, "the playhead's own error, with nothing added that could read as the recording's");

        let declarations = entry.playhead().declarations();
        drop(panel);
        assert!(following.upgrade().is_none(), "the last panel reader's close stops the store");
        assert!(entry.playhead().declarations() > declarations, "the store's playhead reader is retired");
    }
}
