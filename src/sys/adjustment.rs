use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant};

use super::worker::SystemCommand;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AdjustmentKind {
    Volume,
    Brightness,
}

#[derive(Clone, Copy, Debug)]
pub struct LevelRequest {
    pub sequence: u64,
    pub percent: u8,
    pub monitor: Option<(isize, bool)>,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct LevelResult {
    pub sequence: u64,
    pub applied: bool,
}

#[derive(Debug, Default)]
pub struct AdjustmentBatch {
    pub volume: Option<LevelRequest>,
    pub brightness: Option<LevelRequest>,
}

impl AdjustmentBatch {
    fn is_empty(&self) -> bool {
        self.volume.is_none() && self.brightness.is_none()
    }

    fn slot(&mut self, kind: AdjustmentKind) -> &mut Option<LevelRequest> {
        match kind {
            AdjustmentKind::Volume => &mut self.volume,
            AdjustmentKind::Brightness => &mut self.brightness,
        }
    }
}

/// The UI stages at most one value per control. A single worker message owns
/// the latest batch, so slow hardware cannot build a queue of intermediate values.
#[derive(Default)]
pub struct AdjustmentDispatch {
    staged: AdjustmentBatch,
    queued: Arc<Mutex<AdjustmentBatch>>,
    waiting: AdjustmentBatch,
    sequence: u64,
    last_flush: Option<Instant>,
}

impl AdjustmentDispatch {
    pub fn stage(&mut self, kind: AdjustmentKind, percent: u8, monitor: Option<(isize, bool)>) {
        self.sequence += 1;
        let request = LevelRequest {
            sequence: self.sequence,
            percent,
            monitor,
        };
        *self.staged.slot(kind) = Some(request);
        *self.waiting.slot(kind) = Some(request);
    }

    pub fn flush(&mut self, tx: &mpsc::Sender<SystemCommand>, now: Instant, force: bool) {
        if self.staged.is_empty()
            || (!force
                && self.last_flush.is_some_and(|last| {
                    now.saturating_duration_since(last) < Duration::from_millis(80)
                }))
        {
            return;
        }
        let Ok(mut queued) = self.queued.lock() else {
            return;
        };
        let wake = queued.is_empty();
        if let Some(value) = self.staged.volume.take() {
            queued.volume = Some(value);
        }
        if let Some(value) = self.staged.brightness.take() {
            queued.brightness = Some(value);
        }
        self.last_flush = Some(now);
        if wake
            && tx
                .send(SystemCommand::ApplyShortcutLevels(Arc::clone(&self.queued)))
                .is_err()
        {
            *queued = AdjustmentBatch::default();
            self.waiting = AdjustmentBatch::default();
        }
    }

    pub fn waiting(&mut self, kind: AdjustmentKind) -> &mut Option<LevelRequest> {
        self.waiting.slot(kind)
    }

    pub fn forget(&mut self, kind: AdjustmentKind) {
        *self.waiting.slot(kind) = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shortcut_updates_coalesce_and_keep_the_latest_value() {
        let (tx, rx) = mpsc::channel();
        let mut dispatch = AdjustmentDispatch::default();
        let now = Instant::now();
        dispatch.stage(AdjustmentKind::Volume, 20, None);
        dispatch.flush(&tx, now, false);
        dispatch.stage(AdjustmentKind::Volume, 35, None);
        dispatch.flush(&tx, now + Duration::from_millis(10), false);
        dispatch.stage(AdjustmentKind::Brightness, 45, Some((7, true)));
        dispatch.flush(&tx, now + Duration::from_millis(90), false);
        let SystemCommand::ApplyShortcutLevels(batch) = rx.try_recv().unwrap() else {
            panic!("wrong command");
        };
        assert!(rx.try_recv().is_err());
        let mut pending = batch.lock().unwrap();
        assert_eq!(pending.volume.take().unwrap().percent, 35);
        assert_eq!(pending.brightness.take().unwrap().percent, 45);
        drop(pending);
        dispatch.stage(AdjustmentKind::Volume, 70, None);
        dispatch.flush(&tx, now + Duration::from_millis(100), true);
        assert!(matches!(
            rx.try_recv(),
            Ok(SystemCommand::ApplyShortcutLevels(_))
        ));
    }
}
