use jiff::Timestamp;

use super::{StopClock, StopModel, ThreadStop, TimerBasis};

impl StopModel {
    pub(super) fn start_requested_stop(
        &mut self,
        thread_id: String,
        run_id: String,
        stop_requested_at: Option<Timestamp>,
        now: StopClock,
    ) {
        self.sessions.remove(&thread_id);
        let Some(stop_at) = stop_requested_at else {
            return;
        };
        let refused = self.refused_stops.get(&thread_id).is_some_and(|refused| {
            refused.run_id == run_id && refused.stop_requested_at == Some(stop_at)
        });
        if !refused {
            self.refused_stops.remove(&thread_id);
            self.sessions
                .insert(thread_id, ThreadStop::requested(run_id, now, stop_at));
        }
    }

    pub(super) fn apply_stop_update(
        &mut self,
        thread_id: &str,
        run_id: String,
        stop_requested_at: Option<Timestamp>,
        now: StopClock,
    ) {
        let Some(stop_at) = stop_requested_at else {
            return;
        };
        let Some(session) = self.sessions.get(thread_id) else {
            return;
        };
        if session.seen_stop_requested_at == Some(stop_at) {
            return;
        }
        if session.expects_own_echo && matches!(session.basis, TimerBasis::Press { .. }) {
            if let Some(session) = self.sessions.get_mut(thread_id) {
                session.seen_stop_requested_at = Some(stop_at);
                session.expects_own_echo = false;
            }
            return;
        }
        self.sessions.insert(
            thread_id.to_string(),
            ThreadStop::requested(run_id, now, stop_at),
        );
    }
}
