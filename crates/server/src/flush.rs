//! The buffered events, written to Parquet.

use super::*;

pub(crate) fn flush(state: &AppState) -> Result<(), String> {
    write_out(state, openlens_storage::Writer::should_flush, |_| true).map(|_| ())
}

/// Flush everything still buffered (used on shutdown).
pub fn flush_now(state: &AppState) -> Result<usize, String> {
    write_out(state, |_| true, |_| true)
}

/// Flush before the files of `project` change. The events of another one that
/// cannot be written are no reason to stop (D-293).
pub(crate) fn flush_for(state: &AppState, project: &str) -> Result<(), String> {
    write_out(state, |_| true, |left| left.may_hold(project)).map(|_| ())
}

/// Write the buffered events to Parquet, if it is `due`: how many. An error
/// when some cannot be, and what is left `matters`.
fn write_out(
    state: &AppState,
    due: impl FnOnce(&openlens_storage::Writer) -> bool,
    matters: impl FnOnce(&openlens_storage::Pending) -> bool,
) -> Result<usize, String> {
    // Only the hand-over runs under the writer lock: captures keep
    // appending while the segments are written (#293).
    let _flushing = state.flushing.lock().map_err(|_| "flush lock poisoned")?;
    let taken = {
        let mut w = state.writer.lock().map_err(|_| "writer lock poisoned")?;
        if due(&w) {
            w.take().map_err(|e| e.to_string())?
        } else {
            None
        }
    };
    let Some(mut pending) = taken else {
        return Ok(0);
    };
    let started = std::time::Instant::now();
    let (written, done) = pending.write();
    let n = written.count();
    if n > 0 {
        let ms = started.elapsed().as_millis();
        state.metrics.flushed(n, ms);
        tracing::debug!(n, ms, "flushed events to parquet");
        landed(state, &written);
    }
    let Err(err) = done else {
        return Ok(n);
    };
    let stop = matters(&pending);
    let mut w = state.writer.lock().map_err(|_| "writer lock poisoned")?;
    w.restore(pending);
    if stop { Err(err.to_string()) } else { Ok(n) }
}

/// The events of `written` are in Parquet now, also when others could not be
/// written: what was computed without them is computed again.
fn landed(state: &AppState, written: &openlens_storage::Written) {
    capture::releases::note_landed(state, written.releases());
    for project in written.projects() {
        state.boards.bump(&project);
    }
    // Late events mark their closed days (#516).
    for (project, days) in written.days() {
        state.boards.closed().days_changed(&project, days);
    }
}
