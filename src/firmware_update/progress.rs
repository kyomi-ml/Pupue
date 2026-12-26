//! Optional graphical observer for the existing verified firmware wizard.
//! All transitions across the write boundary are serialized by the same lock.
use super::{json, FirmwareUpdateError, Value};
use std::sync::Mutex;

#[derive(Default)]
struct State {
    stage: &'static str,
    message: String,
    backup: Option<String>,
    confirmed: bool,
    cancelled: bool,
    writing: bool,
    finished: bool,
}

#[derive(Default)]
pub(crate) struct Progress(Mutex<State>);

impl Progress {
    pub fn view(&self) -> Value {
        let s = self.0.lock().unwrap_or_else(|e| e.into_inner());
        json!({"stage":s.stage,"message":s.message,"backup":s.backup,
            "canCancel":!s.writing&&!s.finished&&!s.cancelled,
            "canConfirm":s.stage=="confirm"&&!s.cancelled&&!s.confirmed,
            "finished":s.finished,"cancelled":s.cancelled})
    }

    pub fn cancel(&self) -> bool {
        let mut s = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if s.writing || s.finished {
            return false;
        }
        s.cancelled = true;
        true
    }

    pub fn confirm(&self) -> bool {
        let mut s = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if s.stage != "confirm" || s.cancelled || s.confirmed {
            return false;
        }
        s.confirmed = true;
        true
    }

    pub(super) fn check(&self) -> Result<(), FirmwareUpdateError> {
        if self.0.lock().unwrap_or_else(|e| e.into_inner()).cancelled {
            Err(FirmwareUpdateError::new("Отменено до начала записи."))
        } else {
            Ok(())
        }
    }

    pub(super) fn transition(
        &self,
        stage: &'static str,
        message: &str,
    ) -> Result<(), FirmwareUpdateError> {
        let mut s = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if s.cancelled {
            return Err(FirmwareUpdateError::new("Отменено до начала записи."));
        }
        if stage == "writing" {
            if !s.confirmed || s.writing {
                return Err(FirmwareUpdateError::new("Нет подтверждения записи."));
            }
            s.writing = true;
        }
        if stage == "confirm" {
            s.backup = Some(message.to_owned())
        }
        s.stage = stage;
        s.message = message.to_owned();
        Ok(())
    }

    pub(super) fn confirmed(&self) -> bool {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).confirmed
    }

    pub(super) fn finish(&self, ok: bool, message: &str) {
        let mut s = self.0.lock().unwrap_or_else(|e| e.into_inner());
        s.stage = if s.cancelled {
            "cancelled"
        } else if ok {
            "complete"
        } else {
            "error"
        };
        s.finished = true;
        s.message = message.to_owned();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cancellation_and_write_are_mutually_exclusive() {
        let stopped = Progress::default();
        assert!(!stopped.confirm());
        stopped.transition("confirm", "Пустая плата").unwrap();
        assert!(stopped.confirm());
        assert!(!stopped.confirm());
        assert!(stopped.cancel());
        assert!(stopped.transition("writing", "").is_err());
        let writing = Progress::default();
        assert!(writing.transition("writing", "").is_err());
        writing.transition("confirm", "Копия проверена").unwrap();
        assert!(writing.confirm());
        writing.transition("writing", "").unwrap();
        assert!(!writing.cancel());
        assert!(writing.transition("writing", "").is_err());
        writing.finish(true, "v8");
        assert!(writing.view()["finished"].as_bool().unwrap());
        assert_eq!(writing.view()["backup"], "Копия проверена");
    }
}
