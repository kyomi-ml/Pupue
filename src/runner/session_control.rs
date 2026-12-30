//! An explicit recovery is distinct from resume-after-pause and cable loss.
//! Only the session owner touches HID. Never activate on a stale UI snapshot.
use super::{codec, hidlink, hotkeys, DisarmReason, Runner, RECONNECT_S};

const NOT_READY: &str = "Состояние сеанса изменилось. Проверьте подключение.";
const NO_STATUS: &str = "Нет свежего ответа платы. Повторите проверку.";
const RELEASE: &str = "Отпустите кнопку активации и повторите проверку.";
const NO_STOP: &str = "STOP не подтверждён. Проверьте подключение.";
const NO_MOUSE: &str = "Проверьте подключение мыши к плате.";

impl Runner<'_> {
    pub(super) fn observing(&self) -> bool {
        !self.session.dry_run && !self.session.paused && !self.session.armed && !self.startup_failed
    }

    pub(super) fn observation_code(&self) -> Option<&'static str> {
        if !self.observing() {
            return None;
        }
        let reason = &self.session.disarmed_reason;
        Some(if self.session.auto_resume_after_reconnect {
            "waiting"
        } else if reason == DisarmReason::HostLoopStall.label() {
            "stall"
        } else if reason == DisarmReason::BoardStatusTimeout.label() {
            "timeout"
        } else if reason == DisarmReason::MouseDisconnected.label()
            || reason == DisarmReason::UsbHostUnavailable.label()
        {
            "mouse"
        } else if reason == DisarmReason::DisplayLayoutChanged.label()
            || reason == DisarmReason::WindowsResumed.label()
        {
            "display"
        } else {
            "stopped"
        })
    }

    pub(super) fn can_resume_session(&self) -> bool {
        self.observing()
            && self.connected
            && self.session.running
            && !self.session.auto_resume_after_reconnect
            && !self.cfg.profile_restricted
            && self.stop_confirmed != Some(false)
            && !self.environment.resume_pending()
            && !self.capture_monitor.capture_error
            && self.capture_monitor.capture_retry_at.is_none()
            && !self.watchdog.tripped()
            && self.link.as_ref().is_some_and(|link| link.connected())
    }

    /// A timeout is never a request to resume. A person must request this
    /// check again after a failed attempt. Queued pause requests take priority.
    pub(super) fn resume_session(&mut self) -> Result<(), &'static str> {
        if !self.can_resume_session() {
            return Err(NOT_READY);
        }
        let link = self.link.clone().ok_or(NOT_READY)?;
        self.watchdog.beat();
        let checked = self.check_and_resume(&link);
        self.watchdog.beat();
        self.tracker_reset();
        self.reset_capture_pacing(self.now());
        if let Err(message) = checked {
            self.priority.restore();
            // The final verification could have failed after the policy was
            // sent. Stop even on an I/O failure and forget an uncertain link.
            if !hidlink::confirm_stop(&*link) {
                self.stop_confirmed = Some(false);
                self.force_close_link();
                self.next_reconnect = self.now() + RECONNECT_S;
                return Err(NO_STOP);
            }
            self.stop_confirmed = Some(true);
            self.restart_status_polling();
            return Err(message);
        }
        self.stop_confirmed = None;
        self.session.mark_armed();
        self.priority.raise_for_trigger();
        self.next_noise = self.now() + self.cfg.noise_gap_s();
        self.sync_tray_state();
        self.log("INFO", "Плата и мышь проверены. Сеанс возобновлён.");
        Ok(())
    }

    fn check_and_resume(&mut self, link: &hidlink::RawHidLink) -> Result<(), &'static str> {
        if !hidlink::confirm_stop(link) {
            return Err(NO_STOP);
        }
        // A stopped controller can still have the previous gate assignment.
        if !self.push_policy(false) {
            return Err(NO_STATUS);
        }
        for armed in [false, true] {
            let frame = link.read_stats(220).ok_or(NO_STATUS)?;
            if frame.trigger_on != armed || frame.color_present || frame.state != 0 || frame.dry_run
            {
                return Err(NO_STATUS);
            }
            if frame.usb_host_ready != Some(true)
                || frame.usb_host_running != Some(true)
                || frame.mouse_ready != Some(true)
            {
                return Err(NO_MOUSE);
            }
            if self.gate.board_gate {
                let bit = codec::gate_bit_for(&self.gate.gate_button, 4);
                if frame.gate_bit != Some(bit) || bit >= 16 {
                    return Err(NO_STATUS);
                }
                if frame.gate_held
                    || frame
                        .physical_buttons
                        .is_none_or(|mask| mask & (1u16 << bit) != 0)
                {
                    return Err(RELEASE);
                }
            } else if self.gate.pc_gate.is_some_and(hotkeys::is_down) {
                return Err(RELEASE);
            }
            self.poll_pending_pause();
            if !self.can_resume_session() {
                return Err(NOT_READY);
            }
            if !armed {
                if !self.push_policy(true) {
                    return Err(NO_STATUS);
                }
            } else {
                self.restart_status_polling();
                self.last_stats = Some(frame.to_json());
                self.actual_stats_at = Some(self.now());
            }
        }
        Ok(())
    }
}
